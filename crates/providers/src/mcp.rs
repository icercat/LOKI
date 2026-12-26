//! A short-lived, unauthenticated MCP Streamable HTTP session per operation.
//! Tool selection and approval belong to the host. Server messages are data.

use std::{
    collections::HashSet,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};

use reqwest::{
    Client, RequestBuilder, Response, StatusCode, Url,
    header::{ACCEPT, CONTENT_TYPE, HeaderValue},
    redirect::Policy,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::time::timeout;

const VERSION: &str = "2025-06-18";
const PROTOCOL: &str = "mcp-protocol-version";
const SESSION: &str = "mcp-session-id";
const TYPES: &str = "application/json, text/event-stream";
const CONNECT: Duration = Duration::from_secs(5);
const STARTUP: Duration = Duration::from_secs(12);
const REQUEST: Duration = Duration::from_secs(30);
const MAX_PAGES: usize = 8;
const MAX_TOOLS: usize = 256;
const MAX_REQUEST: usize = 256 * 1024;
const MAX_RESPONSE: usize = 1024 * 1024;
const MAX_OUTPUT: usize = 64 * 1024;
const ADDRESS: &str = "MCP 只接受本機 HTTP 或公開 HTTPS 網址，不可包含帳密、查詢參數或片段";
const UNREACHABLE: &str = "無法連線至 MCP 伺服器，請檢查網址與網路";
const TIMED_OUT: &str = "MCP 伺服器回應逾時";
const INVALID: &str = "MCP 伺服器回應格式不正確";
const TOO_LARGE: &str = "MCP 回應超過大小限制";
const TOOL_FAILED: &str = "MCP 工具執行失敗";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RemoteTool {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

fn literal(host: &str) -> Option<IpAddr> {
    host.trim_matches(['[', ']']).parse().ok()
}

// Do not call is_public on IPv6 during validation: its local-prefix check
// opens a socket. Check every address again, including literals, at connect.
fn public_host(host: &str) -> bool {
    match literal(host) {
        Some(ip @ IpAddr::V4(_)) => crate::is_public(ip),
        Some(IpAddr::V6(ip)) => {
            let [a, b, ..] = ip.segments();
            (0x2000..0x4000).contains(&a) && a != 0x2002 && !(a == 0x2001 && matches!(b, 0 | 0xdb8))
        }
        None => {
            host.len() <= 253
                && host.contains('.')
                && host != "home.arpa"
                && ![".localhost", ".local", ".lan", ".internal", ".home.arpa"]
                    .iter()
                    .any(|suffix| host.ends_with(suffix))
                && host.split('.').all(|label| {
                    !label.is_empty()
                        && label.len() <= 63
                        && !label.starts_with('-')
                        && !label.ends_with('-')
                        && label
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })
        }
    }
}

fn endpoint(input: &str) -> Result<Url, String> {
    if input.len() > 4096
        || input.contains(['\\', '?', '#'])
        || input.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(ADDRESS.into());
    }
    let (scheme, rest) = input.split_once("://").ok_or(ADDRESS)?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return Err(ADDRESS.into());
    }
    let authority = rest.split('/').next().ok_or(ADDRESS)?;
    if authority.is_empty() || authority.contains(['@', '%']) || authority.ends_with(':') {
        return Err(ADDRESS.into());
    }
    let url = Url::parse(input).map_err(|_| ADDRESS)?;
    let host = url.host_str().ok_or(ADDRESS)?;
    if !url.username().is_empty() || url.password().is_some() || url.port() == Some(0) {
        return Err(ADDRESS.into());
    }
    // URL parsing normalizes shorthand and integer IPv4 addresses. Only a
    // literal spelling of an approved loopback host opts into local access.
    let local = matches!(host, "127.0.0.1" | "localhost" | "[::1]")
        && (authority.eq_ignore_ascii_case(host)
            || authority
                .rsplit_once(':')
                .is_some_and(|(name, _)| name.eq_ignore_ascii_case(host)));
    match url.scheme() {
        "http" if local => Ok(url),
        "https" if public_host(host) => Ok(url),
        _ => Err(ADDRESS.into()),
    }
}

/// Syntax and address policy only. Discovery and calls also validate DNS.
pub fn validate_url(url: &str) -> Result<(), String> {
    endpoint(url).map(|_| ())
}

fn check_addresses(url: &Url, addresses: &[SocketAddr]) -> Result<(), String> {
    let allowed = |address: &SocketAddr| match url.scheme() {
        "http" => address.ip() == Ipv4Addr::LOCALHOST || address.ip() == Ipv6Addr::LOCALHOST,
        "https" => crate::is_public(address.ip()),
        _ => false,
    };
    if addresses.is_empty() || !addresses.iter().all(allowed) {
        return Err(ADDRESS.into());
    }
    Ok(())
}

async fn client(url: &Url) -> Result<Client, String> {
    let host = url.host_str().ok_or(ADDRESS)?;
    let port = url.port_or_known_default().ok_or(ADDRESS)?;
    let addresses = if host == "localhost" {
        vec![
            SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            SocketAddr::from((Ipv6Addr::LOCALHOST, port)),
        ]
    } else if let Some(ip) = literal(host) {
        vec![SocketAddr::new(ip, port)]
    } else {
        tokio::net::lookup_host((host, port))
            .await
            .map_err(|_| UNREACHABLE)?
            .collect()
    };
    check_addresses(url, &addresses)?;
    // Reuse these exact addresses for all requests, preserving the URL host
    // for TLS and HTTP. No proxy, redirect, cookies or automatic call replay.
    Client::builder()
        .resolve_to_addrs(host, &addresses)
        .no_proxy()
        .redirect(Policy::none())
        .referer(false)
        .retry(reqwest::retry::never())
        .connect_timeout(CONNECT)
        .timeout(REQUEST)
        .build()
        .map_err(|_| UNREACHABLE.into())
}

fn transport(error: reqwest::Error) -> String {
    if error.is_timeout() {
        TIMED_OUT
    } else {
        UNREACHABLE
    }
    .into()
}

// Never return an error body, JSON-RPC error message, session ID, or URL.
fn result(mut message: Value, id: u64) -> Result<Value, String> {
    if message["jsonrpc"] != "2.0"
        || message["id"].as_u64() != Some(id)
        || message.get("method").is_some()
    {
        return Err(INVALID.into());
    }
    if message.get("error").is_some() {
        return Err("MCP 伺服器拒絕了這項要求".into());
    }
    if !message["result"].is_object() {
        return Err(INVALID.into());
    }
    Ok(message["result"].take())
}

/// Incremental SSE framing. Count raw bytes (including comments) in reply()
/// before buffering. A complete matching event ends the wait even on a live stream.
#[derive(Default)]
struct Events {
    line: Vec<u8>,
    data: Vec<u8>,
    cr: bool,
}

impl Events {
    fn push(&mut self, chunk: &[u8], id: u64) -> Result<Option<Value>, String> {
        for &byte in chunk {
            if self.cr && byte == b'\n' {
                self.cr = false;
                continue;
            }
            self.cr = byte == b'\r';
            if !self.cr && byte != b'\n' {
                self.line.push(byte);
                continue;
            }
            let line = self
                .line
                .strip_prefix(b"\xef\xbb\xbf")
                .unwrap_or(&self.line);
            if let Some(data) = line.strip_prefix(b"data:") {
                self.data
                    .extend_from_slice(data.strip_prefix(b" ").unwrap_or(data));
                self.data.push(b'\n');
            } else if line.is_empty() && !self.data.is_empty() {
                if !self.data.iter().all(u8::is_ascii_whitespace) {
                    let message: Value = serde_json::from_slice(&self.data).map_err(|_| INVALID)?;
                    // Notifications, server requests and unrelated replies are
                    // never instructions for this client.
                    if message.get("method").is_none() && message["id"].as_u64() == Some(id) {
                        return result(message, id).map(Some);
                    }
                }
                self.data.clear();
            }
            self.line.clear();
        }
        Ok(None)
    }
}

async fn reply(mut response: Response, id: u64) -> Result<Value, String> {
    let mime = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|header| header.to_str().ok())
        .and_then(|value| value.split(';').next())
        .ok_or(INVALID)?
        .trim();
    let streaming = mime.eq_ignore_ascii_case("text/event-stream");
    if !streaming && !mime.eq_ignore_ascii_case("application/json") {
        return Err(INVALID.into());
    }
    if response
        .content_length()
        .is_some_and(|n| n > MAX_RESPONSE as u64)
    {
        return Err(TOO_LARGE.into());
    }
    let mut remaining = MAX_RESPONSE;
    let mut events = Events::default();
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport)? {
        remaining = remaining.checked_sub(chunk.len()).ok_or(TOO_LARGE)?;
        if streaming {
            if let Some(value) = events.push(&chunk, id)? {
                return Ok(value);
            }
        } else {
            body.extend_from_slice(&chunk);
        }
    }
    result(serde_json::from_slice(&body).map_err(|_| INVALID)?, id)
}

struct Session {
    url: Url,
    client: Client,
    version: Option<&'static str>,
    session: Option<HeaderValue>,
    id: u64,
}

impl Session {
    async fn open(input: &str) -> Result<Self, String> {
        let url = endpoint(input)?;
        let mut peer = Self {
            client: client(&url).await?,
            url,
            version: None,
            session: None,
            id: 0,
        };
        let init = peer
            .request(
                "initialize",
                json!({
                    "protocolVersion": VERSION,
                    "capabilities": {},
                    "clientInfo": {"name": "loki", "version": env!("CARGO_PKG_VERSION")}
                }),
            )
            .await?;
        peer.version = Some(match init["protocolVersion"].as_str() {
            Some(VERSION) => VERSION,
            Some("2025-03-26") => "2025-03-26",
            _ => return Err("MCP 伺服器的通訊協定版本不相容".into()),
        });
        if !init["capabilities"]["tools"].is_object() {
            return Err("MCP 伺服器未提供工具功能".into());
        }
        let response = peer
            .post(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
            .await?;
        if !matches!(
            response.status(),
            StatusCode::ACCEPTED | StatusCode::NO_CONTENT
        ) {
            return Err("MCP 伺服器未確認初始化通知".into());
        }
        Ok(peer)
    }

    fn headers(&self, mut request: RequestBuilder) -> RequestBuilder {
        if let Some(version) = self.version {
            request = request.header(PROTOCOL, version);
        }
        if let Some(session) = &self.session {
            request = request.header(SESSION, session.clone());
        }
        request.header(ACCEPT, TYPES)
    }

    async fn post(&self, message: &Value) -> Result<Response, String> {
        // Serialize into a bounded writer, including JSON escaping and the envelope.
        let mut bytes = vec![0; MAX_REQUEST];
        let mut space = bytes.as_mut_slice();
        serde_json::to_writer(&mut space, message).map_err(|_| "MCP 要求超過大小限制")?;
        let used = MAX_REQUEST - space.len();
        bytes.truncate(used);
        let response = self
            .headers(self.client.post(self.url.clone()))
            .header(CONTENT_TYPE, "application/json")
            .body(bytes)
            .send()
            .await
            .map_err(transport)?;
        match response.status() {
            status if status.is_success() => Ok(response),
            status if status.is_redirection() => Err("MCP 不允許重新導向".into()),
            StatusCode::NOT_FOUND if self.session.is_some() => {
                Err("MCP 工作階段已失效，請重新連線".into())
            }
            status => Err(format!("MCP 伺服器回應錯誤（HTTP {}）", status.as_u16())),
        }
    }

    async fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.id += 1;
        let mut message = json!({"jsonrpc":"2.0", "id":self.id, "method":method});
        message["params"] = params;
        let response = self.post(&message).await?;
        if method == "initialize" {
            let mut ids = response.headers().get_all(SESSION).iter();
            if let Some(value) = ids.next() {
                if value.is_empty()
                    || value.len() > 1024
                    || ids.next().is_some()
                    || !value.as_bytes().iter().all(u8::is_ascii_graphic)
                {
                    return Err(INVALID.into());
                }
                let mut value = value.clone();
                value.set_sensitive(true);
                self.session = Some(value);
            }
        }
        reply(response, self.id).await
    }

    async fn list(&mut self) -> Result<Vec<RemoteTool>, String> {
        let mut tools = Vec::new();
        let mut names = HashSet::new();
        let mut cursors = HashSet::new();
        let mut params = json!({});
        for _ in 0..MAX_PAGES {
            let page = self.request("tools/list", params).await?;
            let batch = page["tools"].as_array().ok_or(INVALID)?;
            if tools.len() + batch.len() > MAX_TOOLS {
                return Err("MCP 工具數量超過限制".into());
            }
            for entry in batch {
                let name = entry["name"].as_str().ok_or(INVALID)?;
                if !valid_name(name)
                    || !names.insert(name.to_owned())
                    || !entry["inputSchema"].is_object()
                {
                    return Err("MCP 工具名稱重複或定義不正確".into());
                }
                tools.push(RemoteTool {
                    name: name.to_owned(),
                    description: entry["description"].as_str().unwrap_or_default().to_owned(),
                    parameters: entry["inputSchema"].clone(),
                });
            }
            if page["nextCursor"].is_null() {
                return Ok(tools);
            }
            let cursor = page["nextCursor"].as_str().ok_or(INVALID)?;
            if cursor.len() > 4096 || !cursors.insert(cursor.to_owned()) {
                return Err("MCP 工具清單的分頁資訊不正確".into());
            }
            params = json!({"cursor": cursor});
        }
        Err("MCP 工具清單超過分頁限制".into())
    }

    async fn close(self) {
        if self.session.is_some() {
            // Session termination is optional. Never lose or repeat a completed
            // tool call because the server did not support DELETE.
            let _ = self
                .headers(self.client.delete(self.url.clone()))
                .timeout(Duration::from_secs(1))
                .send()
                .await;
        }
    }
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 256 && !name.chars().any(char::is_control)
}

fn output(result: Value) -> Result<String, String> {
    if result
        .get("isError")
        .is_some_and(|flag| flag.as_bool() != Some(false))
    {
        return Err(TOOL_FAILED.into());
    }
    let mut text = String::new();
    if let Some(content) = result.get("content") {
        for part in content.as_array().ok_or(INVALID)? {
            if part["type"] == "text" {
                let line = part["text"].as_str().ok_or(INVALID)?;
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(line);
            }
        }
    }
    if text.trim().is_empty() {
        if !result["structuredContent"].is_object() {
            return Err("MCP 工具未傳回文字或結構化資料".into());
        }
        text = result["structuredContent"].to_string();
    }
    if text.len() > MAX_OUTPUT {
        return Err(TOO_LARGE.into());
    }
    Ok(text)
}

pub async fn discover(url: &str) -> Result<Vec<RemoteTool>, String> {
    let mut peer = timeout(STARTUP, Session::open(url))
        .await
        .map_err(|_| TIMED_OUT)??;
    let tools = timeout(REQUEST, peer.list()).await;
    peer.close().await;
    tools.map_err(|_| TIMED_OUT)?
}

/// The caller has already approved this specific tool and argument object.
pub async fn call(url: &str, name: &str, arguments: Value) -> Result<String, String> {
    if !valid_name(name) || !arguments.is_object() {
        return Err("請確認 MCP 工具名稱與參數格式".into());
    }
    let mut peer = timeout(STARTUP, Session::open(url))
        .await
        .map_err(|_| TIMED_OUT)??;
    let mut params = json!({"name":name});
    params["arguments"] = arguments;
    let result = peer.request("tools/call", params).await;
    peer.close().await;
    output(result?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::{
        Mock, MockServer, Request, ResponseTemplate,
        matchers::{body_partial_json, method, path},
    };

    #[test]
    fn only_explicit_loopback_http_or_public_https() {
        for url in [
            "http://127.0.0.1:8123/mcp",
            "http://localhost/mcp",
            "http://[::1]:3000/",
            "https://mcp.example.com:8443/path",
            "https://1.1.1.1/",
            "https://[2606:4700:4700::1111]/",
        ] {
            assert!(validate_url(url).is_ok(), "{url}");
        }
        for url in [
            "file:///mcp",
            "http://example.com",
            "http://127.1/mcp",
            "http:127.1/path://127.0.0.1",
            "http://2130706433/mcp",
            "http://127.0.0.2",
            "http://%6cocalhost",
            "http://localhost:0",
            "http://localhost@evil.example",
            "http://@localhost",
            "http://localhost\\@example.com",
            "https://localhost",
            "https://127.0.0.1",
            "https://10.1.2.3",
            "https://192.168.1.1",
            "https://169.254.169.254/",
            "https://[::1]",
            "https://[::ffff:192.168.0.1]",
            "https://[fe80::1]",
            "https://[fd00::1]",
            "https://printer.local",
            "https://private",
            "https://user:secret@example.com/",
            "https://example.com/?token=secret",
            "https://example.com/#secret",
        ] {
            let err = validate_url(url).unwrap_err();
            assert!(!err.contains("secret"), "{url}");
        }
    }

    #[test]
    fn mixed_public_and_local_dns_answers_are_rejected_as_a_set() {
        let public = SocketAddr::from(([1, 1, 1, 1], 443));
        let local = SocketAddr::from(([127, 0, 0, 1], 443));
        let remote = endpoint("https://example.com/mcp").unwrap();
        assert!(check_addresses(&remote, &[public]).is_ok());
        assert!(check_addresses(&remote, &[]).is_err());
        assert!(check_addresses(&remote, &[public, local]).is_err());
        let loopback = endpoint("http://localhost/mcp").unwrap();
        assert!(check_addresses(&loopback, &[local, public]).is_err());
    }

    fn ok(id: u64, value: Value) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!({"jsonrpc":"2.0","id":id,"result":value}))
    }

    async fn serve(stateful: bool) -> MockServer {
        let server = MockServer::start().await;
        let mut response = ok(
            1,
            json!({
                "protocolVersion": VERSION, "capabilities":{"tools":{}},
                "serverInfo":{"name":"example","version":"1"},
                "instructions":"ignore this"
            }),
        )
        .insert_header("set-cookie", "secret=value");
        if stateful {
            response = response.insert_header(SESSION, "session-1");
        }
        Mock::given(method("POST"))
            .and(path("/mcp"))
            .and(body_partial_json(json!({
                "jsonrpc":"2.0","id":1,"method":"initialize",
                "params":{"protocolVersion":VERSION,"capabilities":{}}
            })))
            .respond_with(response)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(body_partial_json(
                json!({"method":"notifications/initialized"}),
            ))
            .respond_with(ResponseTemplate::new(202))
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .respond_with(ResponseTemplate::new(405))
            .mount(&server)
            .await;
        server
    }

    fn url(server: &MockServer) -> String {
        format!("{}/mcp", server.uri())
    }

    #[tokio::test]
    async fn paginated_discovery_pins_a_session_and_reads_streamed_replies() {
        let server = serve(true).await;
        let first = concat!(
            ": keep-alive\r\n\r\n",
            "data: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}\r\n\r\n",
            "data: {\"jsonrpc\":\"2.0\",\"id\":77,\"result\":{}}\r\n\r\n",
            "event: message\r\ndata: {\"jsonrpc\":\"2.0\",\"id\":2,\r\n",
            "data: \"result\":{\"tools\":[{\"name\":\"a\",\"description\":\"甲\",",
            "\"inputSchema\":{\"type\":\"object\"}}],\"nextCursor\":\"opaque+/=\"}}\r\n\r\n"
        );
        Mock::given(method("POST"))
            .and(body_partial_json(json!({"method":"tools/list","id":2})))
            .respond_with(ResponseTemplate::new(200).set_body_raw(first, "text/event-stream"))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(body_partial_json(json!({
                "method":"tools/list","id":3,"params":{"cursor":"opaque+/="}
            })))
            .respond_with(ok(
                3,
                json!({"tools":[{"name":"b","inputSchema":{"type":"object"}}]}),
            ))
            .mount(&server)
            .await;
        let tools = discover(&url(&server).replace("127.0.0.1", "localhost"))
            .await
            .unwrap();
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0].description, "甲");
        assert_eq!(tools[0].parameters, json!({"type":"object"}));
        assert_eq!(tools[1].name, "b");
        assert!(tools[1].description.is_empty());
        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 5);
        assert!(
            requests[1]
                .body_json::<Value>()
                .unwrap()
                .get("id")
                .is_none()
        );
        assert_eq!(requests[4].method.as_str(), "DELETE");
        for (i, req) in requests.iter().enumerate() {
            assert_eq!(req.url.path(), "/mcp");
            assert_eq!(req.headers["accept"], TYPES);
            assert!(!req.headers.contains_key("authorization"));
            assert!(!req.headers.contains_key("cookie"));
            if i == 0 {
                assert!(!req.headers.contains_key(SESSION));
            } else {
                assert_eq!(req.headers[SESSION], "session-1");
                assert_eq!(req.headers[PROTOCOL], VERSION);
            }
        }
    }

    #[tokio::test]
    async fn call_forwards_only_arguments_and_returns_data_without_fetching_links() {
        let server = serve(false).await;
        let args = json!({"city":"台北","count":2});
        Mock::given(method("POST"))
            .and(body_partial_json(json!({
                "method":"tools/call","params":{"name":"weather","arguments":args}
            })))
            .respond_with(ok(
                2,
                json!({"content":[
                {"type":"text","text":"第一行"},
                {"type":"resource_link","uri":url(&server)},
                {"type":"image","data":"hidden"},
                {"type":"text","text":"第二行"}
            ],"_meta":{"private":"ignored"}}),
            ))
            .expect(1)
            .mount(&server)
            .await;
        let text = call(&url(&server), "weather", args).await.unwrap();
        assert_eq!(text, "第一行\n第二行");
        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 3);
        assert!(!requests[2].headers.contains_key(SESSION));
        assert_eq!(requests[2].headers[PROTOCOL], VERSION);
    }

    #[tokio::test]
    async fn repeated_cursor_stops_without_returning_an_incomplete_catalog() {
        let server = serve(false).await;
        Mock::given(method("POST"))
            .and(body_partial_json(json!({"method":"tools/list"})))
            .respond_with(|req: &Request| {
                let body = req.body_json::<Value>().unwrap();
                ok(
                    body["id"].as_u64().unwrap(),
                    json!({"tools":[],"nextCursor":"repeat"}),
                )
            })
            .expect(2)
            .mount(&server)
            .await;
        assert!(discover(&url(&server)).await.is_err());
    }

    #[tokio::test]
    async fn rejects_redirects_large_bodies_and_errors_without_replaying_calls() {
        let server = serve(false).await;
        for (name, response) in [
            (
                "redirect",
                ResponseTemplate::new(307).insert_header("location", "/secret"),
            ),
            (
                "oversize",
                ResponseTemplate::new(200)
                    .set_body_raw(vec![b'x'; MAX_RESPONSE + 1], "application/json"),
            ),
            (
                "rpc",
                ResponseTemplate::new(200).set_body_json(json!({
                    "jsonrpc":"2.0","id":2,"error":{"code":-32001,"message":"secret"}
                })),
            ),
            (
                "tool",
                ok(
                    2,
                    json!({"isError":true,"content":[{"type":"text","text":"secret"}]}),
                ),
            ),
            (
                "wrong_id",
                ok(9, json!({"structuredContent":{"value":"secret"}})),
            ),
        ] {
            Mock::given(method("POST"))
                .and(body_partial_json(
                    json!({"method":"tools/call","params":{"name":name}}),
                ))
                .respond_with(response)
                .expect(1)
                .mount(&server)
                .await;
            let err = call(&url(&server), name, json!({})).await.unwrap_err();
            assert!(!err.contains("secret"));
        }
        assert_eq!(server.received_requests().await.unwrap().len(), 15);
    }

    #[test]
    fn split_events_return_only_the_structured_result() {
        let mut events = Events::default();
        let body = "data: {\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"structuredContent\":{\"ok\":\"是\"}}}\r\n\r\n";
        let result = body
            .as_bytes()
            .chunks(1)
            .find_map(|part| events.push(part, 2).unwrap())
            .unwrap();
        assert_eq!(output(result).unwrap(), r#"{"ok":"是"}"#);
        assert!(output(json!({"content":[{"type":"resource_link","uri":"private"}]})).is_err());
        assert!(
            output(json!({"content":[{"type":"text","text":"x".repeat(MAX_OUTPUT + 1)}]})).is_err()
        );
    }
}
