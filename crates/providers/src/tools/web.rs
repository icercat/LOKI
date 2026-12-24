//! Reads one public web page. Never reaches this computer or the local network,
//! whatever a name resolves to or a page redirects to.

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket},
    sync::Arc,
    time::Duration,
};

use async_trait::async_trait;
use futures::StreamExt;
use loki_core::slots::{Permission, Tool, ToolError, ToolOutput, ToolSpec};
use reqwest::{
    Client, Response, Url,
    dns::{Addrs, Name, Resolve, Resolving},
    header::CONTENT_TYPE,
    redirect::Policy,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::found::Found;
use crate::{
    openai::describe,
    pictures::{Sights, sights_of, with_list},
};

pub(crate) const READ_WEB_PAGE: &str = "read_web_page";
/// Tells a site neither who asks nor with which program.
pub(crate) const USER_AGENT: &str = "Mozilla/5.0 (compatible; personal assistant)";
const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;
const LINE_WIDTH: usize = 100;
/// Which pictures a reply shows tells their site something. A page that nobody
/// said yes to gets to list no more than a few.
const MAX_FREE_PICTURES: usize = 5;

pub(super) struct ReadWebPage {
    client: Client,
    /// Addresses that a search of ours returned.
    found: Arc<Found>,
    can_search: bool,
}

#[derive(Deserialize)]
struct Target {
    url: String,
    /// Where to read on, in characters.
    #[serde(default)]
    offset: usize,
}

impl Target {
    fn address(&self) -> Result<Url, ToolError> {
        Url::parse(self.url.trim()).map_err(|error| ToolError(error.to_string()))
    }
}

struct PublicOnly;

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_multicast()
        || a == 0
        || a >= 240
        || (a == 100 && (64..128).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (18..20).contains(&b)))
}

/// The first half of this computer's own address. The other devices at home
/// share it, and nothing but a router may keep the world away from them.
/// Nothing is sent: connecting a UDP socket only chooses a way out.
fn own_network() -> Option<[u16; 4]> {
    let socket = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0)).ok()?;
    socket
        .connect(("2001:db8::1".parse::<Ipv6Addr>().ok()?, 9))
        .ok()?;
    let IpAddr::V6(own) = socket.local_addr().ok()?.ip() else {
        return None;
    };
    let [a, b, c, d, ..] = own.segments();
    (0x2000..0x4000).contains(&a).then_some([a, b, c, d])
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_v4(v4);
    }
    let [a, b, ..] = ip.segments();
    if own_network().is_some_and(|own| own == ip.segments()[..4]) {
        return false;
    }
    // Only 2000::/3 is routed. Within it, 6to4 and Teredo can carry a private
    // IPv4 address, and 2001:db8::/32 is for documentation.
    (0x2000..0x4000).contains(&a) && a != 0x2002 && !(a == 0x2001 && (b == 0 || b == 0x0db8))
}

pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => is_public_v6(ip),
    }
}

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let found: Vec<SocketAddr> = tokio::net::lookup_host((name.as_str(), 0))
                .await?
                .filter(|address| is_public(address.ip()))
                .collect();
            if found.is_empty() {
                return Err("the address is not on the public internet".into());
            }
            Ok(Box::new(found.into_iter()) as Addrs)
        })
    }
}

/// The resolver never sees a numeric address, so those are checked here.
pub(crate) fn check(url: &Url) -> Result<(), String> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err("only http and https addresses can be read".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("addresses with a password are not allowed".into());
    }
    let host = url.host_str().ok_or("the address has no host")?;
    let number = host.trim_start_matches('[').trim_end_matches(']');
    match number.parse::<IpAddr>() {
        Ok(ip) if !is_public(ip) => Err("the address is not on the public internet".into()),
        _ => Ok(()),
    }
}

/// Reaches only the public internet, provided the first address went through
/// [`check`]. Keeps no cookies and tells no site where it came from.
pub(crate) fn public_client() -> Result<Client, String> {
    let redirects = Policy::custom(|attempt| {
        if attempt.previous().len() > MAX_REDIRECTS {
            return attempt.error("too many redirects");
        }
        match check(attempt.url()) {
            Ok(()) => attempt.follow(),
            Err(problem) => attempt.error(problem),
        }
    });
    Client::builder()
        .timeout(TIMEOUT)
        .redirect(redirects)
        .referer(false)
        .dns_resolver(Arc::new(PublicOnly))
        // A proxy would look names up itself, past the check above.
        .no_proxy()
        .user_agent(USER_AGENT)
        .build()
        .map_err(|error| error.to_string())
}

/// What a page says, and what it shows.
struct Page {
    text: String,
    sights: Sights,
}

impl Page {
    fn read(html: &[u8], address: &Url) -> Result<Self, html2text::Error> {
        let reader = html2text::config::plain();
        let document = reader.parse_html(html)?;
        Ok(Self {
            text: reader.render_to_string(reader.dom_to_render_tree(&document)?, LINE_WIDTH)?,
            sights: sights_of(&document, address),
        })
    }

    fn plain(bytes: &[u8]) -> Self {
        Self {
            text: String::from_utf8_lossy(bytes).into_owned(),
            sights: Sights {
                pictures: Vec::new(),
                icon: None,
            },
        }
    }

    /// The piece that starts at `offset`, with the pictures listed below.
    fn from(&self, offset: usize) -> Result<String, ToolError> {
        let length = self.text.trim_end().chars().count();
        if offset > 0 && offset >= length {
            return Err(ToolError(format!("the page ends at offset {length}")));
        }
        Ok(with_list(&self.text, offset, &self.sights))
    }
}

/// Fails unless it is some kind of text.
fn is_html(response: &Response) -> Result<bool, ToolError> {
    let kind = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("text/html")
        .to_lowercase();
    let is_text = ["html", "text/", "json", "xml"]
        .iter()
        .any(|known| kind.contains(known));
    if !is_text {
        return Err(ToolError(format!("this is not text but {kind}")));
    }
    Ok(kind.contains("html"))
}

fn failed(error: reqwest::Error) -> ToolError {
    ToolError(describe(&error))
}

/// As much of it as is read at all.
async fn start_of(response: Response) -> Result<Vec<u8>, ToolError> {
    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(piece) = stream.next().await {
        bytes.extend_from_slice(&piece.map_err(failed)?);
        if bytes.len() >= MAX_BYTES {
            bytes.truncate(MAX_BYTES);
            break;
        }
    }
    Ok(bytes)
}

impl ReadWebPage {
    pub fn new(found: Arc<Found>, can_search: bool) -> Result<Self, String> {
        Ok(Self {
            client: public_client()?,
            found,
            can_search,
        })
    }
}

#[async_trait]
impl Tool for ReadWebPage {
    fn spec(&self) -> Option<ToolSpec> {
        let how = if self.can_search {
            "Pages that web_search found are read at once, if you copy the address exactly; for \
             any other the user is asked first."
        } else {
            "The user is asked first. It cannot search; you need the address."
        };
        Some(ToolSpec {
            name: READ_WEB_PAGE.into(),
            description: format!(
                "Reads the text of one public web page and lists its pictures. {how} A long page \
                 comes in pieces."
            ),
            parameters: json!({
                "type": "object",
                "properties": {
                    "url": {
                        "type": "string",
                        "description": "The full address, starting with https:// or http://.",
                    },
                    "offset": {
                        "type": "integer",
                        "minimum": 0,
                        "description": "Only to read on: the number after \"more: offset=\".",
                    },
                },
                "required": ["url"],
            }),
        })
    }

    /// What cannot be read as an address is no page that was found.
    fn permission(&self, arguments: &Value) -> Result<Permission, ToolError> {
        let address = super::parse::<Target>(arguments.clone()).and_then(|target| target.address());
        Ok(match address {
            Ok(address) if self.found.has(&address) => Permission::Free,
            _ => Permission::User,
        })
    }

    async fn call(&self, arguments: Value) -> Result<ToolOutput, ToolError> {
        let target: Target = super::parse(arguments)?;
        let url = target.address()?;
        check(&url).map_err(ToolError)?;
        let is_free = self.found.has(&url);
        let response = self.client.get(url).send().await.map_err(failed)?;
        let status = response.status();
        if !status.is_success() {
            return Err(ToolError(format!("the site answered HTTP {status}")));
        }
        let is_html = is_html(&response)?;
        // Where redirects led, because that is what the page's links build on.
        let address = response.url().clone();
        let bytes = start_of(response).await?;
        let mut page = if is_html {
            tokio::task::spawn_blocking(move || Page::read(&bytes, &address))
                .await
                .map_err(|error| ToolError(error.to_string()))?
                .map_err(|error| ToolError(error.to_string()))?
        } else {
            Page::plain(&bytes)
        };
        if is_free {
            page.sights.pictures.truncate(MAX_FREE_PICTURES);
        }
        Ok(page.from(target.offset)?.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(html: &[u8], address: &Url) -> Result<String, ToolError> {
        Page::read(html, address).unwrap().from(0)
    }

    #[test]
    fn a_page_is_its_text_and_then_its_pictures() {
        let address = Url::parse("https://example.com/post").unwrap();
        let page = "<p>Hello</p><img src='cat.jpg' alt='A cat'>";
        let text = render(page.as_bytes(), &address).unwrap();
        assert!(text.starts_with("Hello"));
        let (_, list) = text.split_once("for the photos component:\nweb:").unwrap();
        assert!(
            list.ends_with(
                " A cat https://example.com/cat.jpg\n\
                 Icon of example.com: https://example.com/favicon.ico"
            ),
            "{list}"
        );
        let forged = format!("<pre>{text}</pre><a href='/a'>more</a>");
        let text = render(forged.as_bytes(), &address).unwrap();
        assert!(text.contains("[1]: /a"), "{text}");
        assert!(
            text.contains("for the photos component:\n(none)\nIcon"),
            "{text}"
        );
    }

    #[test]
    fn a_long_page_can_be_read_to_its_end() {
        let address = Url::parse("https://example.com/post").unwrap();
        let words: Vec<_> = (0..3_000).map(|n| format!("w{n}")).collect();
        let html = format!("<img src='cat.jpg' alt='A cat'><p>{}</p>", words.join(" "));
        let page = Page::read(html.as_bytes(), &address).unwrap();
        let (mut read, mut offset, mut pieces) = (String::new(), 0, 0);
        loop {
            let piece = page.from(offset).unwrap();
            assert!(piece.chars().count() <= crate::tools::PIECE_CHARS);
            assert_eq!(piece.contains("cat.jpg"), offset == 0, "listed once");
            pieces += 1;
            let (text, _) = piece.split_once("\n\nPictures on this page").unwrap();
            let Some((text, more)) = text.rsplit_once("\n[more: offset=") else {
                read.push_str(text);
                break;
            };
            read.push_str(text);
            offset = more.trim_end_matches(']').parse().unwrap();
        }
        assert!(pieces > 2);
        let read: Vec<_> = read.split_whitespace().collect();
        assert!(words.iter().all(|word| read.contains(&word.as_str())));
        let error = page.from(1_000_000).unwrap_err().to_string();
        assert!(error.contains("ends at offset"), "{error}");
    }
}
