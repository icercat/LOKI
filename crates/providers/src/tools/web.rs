//! Reads one public web page. Never reaches this computer or the local network,
//! whatever a name resolves to or a page redirects to.

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use async_trait::async_trait;
use futures::StreamExt;
use loki_core::slots::{Permission, Tool, ToolError, ToolOutput, ToolSpec};
use reqwest::{
    Client, Url,
    dns::{Addrs, Name, Resolve, Resolving},
    header::CONTENT_TYPE,
    redirect::Policy,
};
use serde::Deserialize;
use serde_json::Value;

use crate::{
    openai::describe,
    pictures::{Sights, sights_of, with_list},
};

pub(crate) const READ_WEB_PAGE: &str = "read_web_page";
const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;
const LINE_WIDTH: usize = 100;

pub(super) struct ReadWebPage {
    client: Client,
}

#[derive(Deserialize)]
struct Target {
    url: String,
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

fn is_public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_v4(v4);
    }
    let [a, b, ..] = ip.segments();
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
        .user_agent("Mozilla/5.0 (compatible; personal assistant)")
        .build()
        .map_err(|error| error.to_string())
}

/// The text of a page, with its pictures listed below.
fn render(html: &[u8], address: &Url) -> Result<String, html2text::Error> {
    let reader = html2text::config::plain();
    let document = reader.parse_html(html)?;
    let text = reader.render_to_string(reader.dom_to_render_tree(&document)?, LINE_WIDTH)?;
    Ok(with_list(text, &sights_of(&document, address)))
}

impl ReadWebPage {
    pub fn new() -> Result<Self, String> {
        public_client().map(|client| Self { client })
    }
}

#[async_trait]
impl Tool for ReadWebPage {
    fn spec(&self) -> Option<ToolSpec> {
        super::spec(
            READ_WEB_PAGE,
            "Reads the text of one public web page and lists its pictures. The user is asked first. \
             It cannot search; you need the address.",
            &[(
                "url",
                "The full address, starting with https:// or http://.",
            )],
        )
    }

    fn permission(&self, _: &Value) -> Result<Permission, ToolError> {
        Ok(Permission::User)
    }

    async fn call(&self, arguments: Value) -> Result<ToolOutput, ToolError> {
        let Target { url } = super::parse(arguments)?;
        let url = Url::parse(url.trim()).map_err(|error| ToolError(error.to_string()))?;
        check(&url).map_err(ToolError)?;
        let failed = |error: reqwest::Error| ToolError(describe(&error));
        let response = self.client.get(url).send().await.map_err(failed)?;
        let status = response.status();
        if !status.is_success() {
            return Err(ToolError(format!("the site answered HTTP {status}")));
        }
        let kind = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("text/html")
            .to_lowercase();
        // Where redirects led, because that is what the page's links build on.
        let address = response.url().clone();
        let is_html = kind.contains("html");
        if !is_html
            && !["text/", "json", "xml"]
                .iter()
                .any(|known| kind.contains(known))
        {
            return Err(ToolError(format!("this is not text but {kind}")));
        }

        let mut bytes = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(piece) = stream.next().await {
            bytes.extend_from_slice(&piece.map_err(failed)?);
            if bytes.len() >= MAX_BYTES {
                bytes.truncate(MAX_BYTES);
                break;
            }
        }
        if !is_html {
            let nothing = Sights {
                pictures: Vec::new(),
                icon: None,
            };
            return Ok(with_list(String::from_utf8_lossy(&bytes).into_owned(), &nothing).into());
        }
        let text = tokio::task::spawn_blocking(move || render(&bytes, &address))
            .await
            .map_err(|error| ToolError(error.to_string()))?
            .map_err(|error| ToolError(error.to_string()))?;
        Ok(text.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
