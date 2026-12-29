//! Short, local Ollama leases. The caller owns refresh and polling. Dropping
//! this client must not evict a model that another conversation may be using.

use std::{
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};

use reqwest::{Client, RequestBuilder, StatusCode, redirect::Policy};
use serde_json::{Value, json};

use crate::openai::authorized;

const KEEP_ALIVE: &str = "120s";
const LIST_TIMEOUT: Duration = Duration::from_secs(5);
const LOAD_TIMEOUT: Duration = Duration::from_secs(90);
const MAX_LIST: usize = 2 * 1024 * 1024;
const ADDRESS: &str = "顯存測試僅支援本機 Ollama（連接埠 11434，路徑 /v1）";
const INVALID: &str = "本機 Ollama 回應格式不正確";
const UNAVAILABLE: &str = "無法連線至本機 Ollama";
const NOT_LOCAL: &str = "請選擇已安裝在本機的 Ollama 模型，不支援雲端模型";

#[derive(Clone)]
pub struct Ollama {
    http: Client,
    root: String,
    key: Option<String>,
}

// Match the configured OpenAI-compatible URL before any URL normalization.
// A local proxy, an arbitrary OpenAI port or a host named "ollama" is not enough.
fn origin(base_url: &str) -> Result<String, String> {
    if base_url.len() > 64 {
        return Err(ADDRESS.into());
    }
    let raw = base_url.strip_suffix('/').unwrap_or(base_url);
    let root = raw.strip_suffix("/v1").ok_or(ADDRESS)?;
    let (scheme, authority) = root.split_once("://").ok_or(ADDRESS)?;
    if !matches!(scheme, "http" | "https")
        || !matches!(
            authority,
            "127.0.0.1:11434" | "localhost:11434" | "[::1]:11434"
        )
    {
        return Err(ADDRESS.into());
    }
    Ok(root.to_owned())
}

fn part(value: &str) -> bool {
    (1..=80).contains(&value.len())
        && !value.starts_with(['.', '-'])
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

// Ollama defaults only the registry, namespace and tag. Never compare just
// the last path component: different publishers can use the same model name.
fn canonical(raw: &str) -> Option<String> {
    if raw.len() > 256 {
        return None;
    }
    let lower = raw.to_ascii_lowercase();
    let name = lower.strip_suffix(":local").unwrap_or(&lower);
    let mut parts = name.rsplit('/');
    let leaf = parts.next()?;
    let (model, tag) = leaf.split_once(':').unwrap_or((leaf, "latest"));
    let namespace = parts.next().unwrap_or("library");
    let registry = parts.next().unwrap_or("registry.ollama.ai");
    let host = if let Some((host, port)) = registry.split_once(':') {
        if !port.bytes().all(|b| b.is_ascii_digit()) || port.parse::<u16>().ok()? == 0 {
            return None;
        }
        host
    } else {
        registry
    };
    if parts.next().is_some()
        || !host.split('.').all(part)
        || !part(namespace)
        || namespace.contains('.')
        || !part(model)
        || !part(tag)
        || matches!(tag, "cloud" | "local")
        || tag.ends_with("-cloud")
        || model.ends_with("-cloud")
    {
        return None;
    }
    let full = format!("{registry}/{namespace}/{model}:{tag}");
    (full.len() + ":local".len() <= 256).then_some(full)
}

/// Compare a configured name with Ollama's short or fully qualified name.
pub fn matches_name(requested: &str, actual: &str) -> bool {
    canonical(requested).is_some_and(|name| canonical(actual).as_ref() == Some(&name))
}

fn local_name(row: &Value) -> Result<&str, String> {
    let name = row
        .get("name")
        .or_else(|| row.get("model"))
        .and_then(Value::as_str)
        .ok_or(INVALID)?;
    if canonical(name).is_none()
        || row
            .get("model")
            .is_some_and(|m| m.as_str().is_none_or(|s| !matches_name(name, s)))
        || ["remote_host", "remote_model"].iter().any(|field| {
            row.get(*field)
                .is_some_and(|v| !v.is_null() && v.as_str() != Some(""))
        })
    {
        return Err(NOT_LOCAL.into());
    }
    Ok(name)
}

fn network(error: reqwest::Error) -> String {
    if error.is_timeout() {
        "本機 Ollama 回應逾時"
    } else {
        UNAVAILABLE
    }
    .into()
}

async fn read(request: RequestBuilder, limit: usize) -> Result<Vec<u8>, String> {
    const TOO_LARGE: &str = "本機 Ollama 回應過大";
    let mut response = request.send().await.map_err(network)?;
    if response.status() != StatusCode::OK {
        return Err(format!(
            "本機 Ollama 請求失敗（HTTP {}）",
            response.status().as_u16()
        ));
    }
    if response.content_length().is_some_and(|n| n > limit as u64) {
        return Err(TOO_LARGE.into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network)? {
        if chunk.len() > limit - bytes.len() {
            return Err(TOO_LARGE.into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

async fn reply(request: RequestBuilder, limit: usize) -> Result<Value, String> {
    let bytes = read(request, limit).await?;
    let body: Value = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
    if !body.is_object() || body.get("error").is_some() {
        return Err(INVALID.into());
    }
    Ok(body)
}

impl Ollama {
    pub fn new(base_url: &str, key: Option<String>) -> Result<Self, String> {
        let root = origin(base_url)?;
        let key = key.filter(|s| !s.is_empty());
        if key
            .as_ref()
            .is_some_and(|s| s.len() > 4096 || !s.bytes().all(|b| b.is_ascii_graphic()))
        {
            return Err("Ollama 金鑰格式不正確".into());
        }
        let http = Client::builder()
            .resolve_to_addrs(
                "localhost",
                &[
                    SocketAddr::from((Ipv4Addr::LOCALHOST, 11434)),
                    SocketAddr::from((Ipv6Addr::LOCALHOST, 11434)),
                ],
            )
            .no_proxy()
            .redirect(Policy::none())
            .referer(false)
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(2))
            .timeout(LIST_TIMEOUT)
            .build()
            .map_err(network)?;
        Ok(Self { http, root, key })
    }

    async fn list(&self, endpoint: &str) -> Result<Vec<Value>, String> {
        // Check Ollama's own greeting without credentials, even after a restart.
        // A generic OpenAI service may also answer /api/version.
        let greeting = read(self.http.get(&self.root), 128).await?;
        if greeting.trim_ascii() != b"Ollama is running" {
            return Err("本機服務未回應 Ollama 識別訊息".into());
        }
        let request = self.http.get(format!("{}/api/{endpoint}", self.root));
        let mut body = reply(authorized(request, self.key.as_deref()), MAX_LIST).await?;
        match body["models"].take() {
            Value::Array(models) => Ok(models),
            _ => Err(INVALID.into()),
        }
    }

    /// Recheck the installed model on every refresh. No pulls, inference
    /// inputs, images, background tasks or forced unloads.
    pub async fn hold(&self, name: &str, embedding: bool) -> Result<(), String> {
        let requested = canonical(name).ok_or(NOT_LOCAL)?;
        {
            let models = self.list("tags").await?;
            let mut candidates = models.iter().filter(|row| {
                ["name", "model"].iter().any(|field| {
                    row[*field].as_str().and_then(canonical).as_ref() == Some(&requested)
                })
            });
            local_name(candidates.next().ok_or(NOT_LOCAL)?)?;
            if candidates.next().is_some() {
                return Err(NOT_LOCAL.into());
            }
        }
        // Explicit local source also covers a tag changing after the listing.
        // Never retry without it if the server does not understand the suffix.
        let model = format!("{requested}:local");
        let (endpoint, body) = if embedding {
            (
                "embed",
                json!({"model": model, "input": [], "keep_alive": KEEP_ALIVE}),
            )
        } else {
            (
                "generate",
                json!({"model": model, "prompt": "", "stream": false, "keep_alive": KEEP_ALIVE}),
            )
        };
        let request = self
            .http
            .post(format!("{}/api/{endpoint}", self.root))
            .timeout(LOAD_TIMEOUT)
            .json(&body);
        let result = reply(authorized(request, self.key.as_deref()), 16 * 1024).await?;
        let loaded = if embedding {
            result["embeddings"].as_array().is_some_and(Vec::is_empty)
        } else {
            result["done"].as_bool() == Some(true) && result["done_reason"] == "load"
        };
        if !loaded || !matches_name(name, local_name(&result)?) {
            return Err(INVALID.into());
        }
        Ok(())
    }

    /// Return the names reported by /api/ps and their GPU allocation in bytes.
    pub async fn loaded(&self) -> Result<Vec<(String, u64)>, String> {
        self.list("ps")
            .await?
            .iter()
            .map(|row| {
                let name = local_name(row)?;
                let bytes = row["size_vram"].as_u64().ok_or(INVALID)?;
                Ok((name.to_owned(), bytes))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{method, path},
    };

    const BASE: &str = "http://127.0.0.1:11434/v1";

    // Only tests can substitute a random port, never a production caller.
    fn client(server: &MockServer) -> Ollama {
        let mut api = Ollama::new(BASE, Some("mock-key".into())).unwrap();
        api.root = server.uri();
        api
    }

    async fn route(server: &MockServer, verb: &str, url: &str, response: ResponseTemplate) {
        Mock::given(method(verb))
            .and(path(url))
            .respond_with(response)
            .mount(server)
            .await;
    }

    async fn ollama() -> MockServer {
        let server = MockServer::start().await;
        route(
            &server,
            "GET",
            "/",
            ResponseTemplate::new(200).set_body_string("Ollama is running"),
        )
        .await;
        server
    }

    #[test]
    fn only_the_configured_loopback_ollama_origin() {
        for url in [BASE, "http://localhost:11434/v1/", "https://[::1]:11434/v1"] {
            assert!(Ollama::new(url, None).is_ok());
        }
        for url in [
            "http://localhost:8080/v1",
            "http://ollama:11434/v1",
            "http://192.168.1.2:11434/v1",
            "http://localhost.example.org:11434/v1",
            "http://127.1:11434/v1",
            "http://2130706433:11434/v1",
            "http://[::ffff:127.0.0.1]:11434/v1",
            "http://user@localhost:11434/v1",
            "http://localhost:11434/other/../v1",
            "http://localhost:11434/v1?key=private",
            "http://localhost:11434/v1#fragment",
            "http://localhost:11434/v1\n",
        ] {
            assert!(Ollama::new(url, None).is_err(), "{url}");
        }
        assert!(Ollama::new(BASE, Some("bad\r\nheader".into())).is_err());
    }

    #[test]
    fn only_defaults_are_interchangeable() {
        for (short, full) in [
            ("qwen3.8", "registry.ollama.ai/library/qwen3.8:latest"),
            ("library/llama3.2:latest", "llama3.2"),
            ("org/Model:7b", "registry.ollama.ai/org/model:7b"),
            (
                "host.example:5000/org/model",
                "host.example:5000/org/model:latest",
            ),
        ] {
            assert!(matches_name(short, full));
            assert!(matches_name(full, short));
        }
        for other in [
            "org/model",
            "model:7b",
            "model2",
            "other.example/library/model",
        ] {
            assert!(!matches_name("model", other));
        }
        assert!(!matches_name("org/model", "other/model"));
        assert!(!matches_name("", ""));
    }

    #[tokio::test]
    async fn only_empty_bounded_loads_and_no_unload() {
        let server = ollama().await;
        route(
            &server,
            "GET",
            "/api/tags",
            ResponseTemplate::new(200).set_body_json(json!({
                "models": [{"name":"vision:latest"}, {"model":"registry.ollama.ai/team/embed:7b"}]
            })),
        )
        .await;
        let vision = "registry.ollama.ai/library/vision:latest:local";
        let embed = "registry.ollama.ai/team/embed:7b:local";
        route(
            &server,
            "POST",
            "/api/generate",
            ResponseTemplate::new(200).set_body_json(json!({
                "model":vision, "done":true, "done_reason":"load"
            })),
        )
        .await;
        route(
            &server,
            "POST",
            "/api/embed",
            ResponseTemplate::new(200).set_body_json(json!({
                "model":embed, "embeddings":[]
            })),
        )
        .await;
        let api = client(&server);
        api.clone().hold("vision", false).await.unwrap();
        api.hold("team/embed:7b", true).await.unwrap();
        drop(api);
        let calls = server.received_requests().await.unwrap();
        assert_eq!(calls.len(), 6);
        for batch in calls.chunks_exact(3) {
            assert_eq!(batch[0].url.path(), "/");
            assert!(!batch[0].headers.contains_key("authorization"));
            assert_eq!(batch[1].url.path(), "/api/tags");
            assert!(batch[1].body.is_empty());
            assert_eq!(batch[1].headers["authorization"], "Bearer mock-key");
            assert_eq!(batch[2].headers["authorization"], "Bearer mock-key");
        }
        assert_eq!(
            calls[2].body_json::<Value>().unwrap(),
            json!({
                "model":vision, "keep_alive":"120s", "prompt":"", "stream":false
            })
        );
        assert_eq!(
            calls[5].body_json::<Value>().unwrap(),
            json!({
                "model":embed, "keep_alive":"120s", "input":[]
            })
        );
    }

    #[tokio::test]
    async fn invalid_names_never_reach_the_network() {
        let server = MockServer::start().await;
        let api = client(&server);
        for name in [
            "",
            " ",
            "../bad",
            "two words",
            "a\nb",
            "m?key=x",
            "m:cloud",
            "m:7B-CLOUD",
            "m:7b:cloud",
            "m-cloud:latest",
            "m:cloud:local",
            "a/b/c/d",
            &"a".repeat(257),
        ] {
            assert!(api.hold(name, false).await.is_err());
        }
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn no_load_or_pull_for_missing_remote_or_ambiguous_models() {
        let server = ollama().await;
        route(
            &server,
            "GET",
            "/api/tags",
            ResponseTemplate::new(200).set_body_json(json!({
                "models": [
                    {"name":"other/missing"},
                    {"name":"alias", "remote_host":"https://example.org"},
                    {"model":"remote:latest", "remote_model":"upstream"},
                    {"name":"mixed", "model":"mixed:cloud"},
                    {"name":"ambiguous"}, {"name":"library/ambiguous:latest"}
                ]
            })),
        )
        .await;
        let api = client(&server);
        for name in ["missing", "alias", "remote", "mixed", "ambiguous"] {
            assert!(api.hold(name, true).await.is_err());
        }
        let calls = server.received_requests().await.unwrap();
        assert_eq!(calls.len(), 10);
        assert!(calls.iter().all(|r| r.method.as_str() == "GET"));
    }

    #[tokio::test]
    async fn failed_or_unexpected_load_is_never_retried_as_inference() {
        for (embedding, endpoint, response) in [
            (false, "/api/generate", ResponseTemplate::new(404)),
            (
                false,
                "/api/generate",
                ResponseTemplate::new(200).set_body_json(json!({
                    "model":"m", "done":true, "done_reason":"stop"
                })),
            ),
            (
                true,
                "/api/embed",
                ResponseTemplate::new(200).set_body_json(json!({
                    "model":"m", "embeddings":[[1.0]]
                })),
            ),
        ] {
            let server = ollama().await;
            route(
                &server,
                "GET",
                "/api/tags",
                ResponseTemplate::new(200).set_body_json(json!({"models":[{"name":"m"}]})),
            )
            .await;
            route(&server, "POST", endpoint, response).await;
            assert!(client(&server).hold("m", embedding).await.is_err());
            let calls = server.received_requests().await.unwrap();
            assert_eq!(calls.len(), 3);
            assert_eq!(calls[2].url.path(), endpoint);
        }
    }

    #[tokio::test]
    async fn ps_reports_vram_bytes_including_cpu_only_models() {
        let server = ollama().await;
        route(
            &server,
            "GET",
            "/api/ps",
            ResponseTemplate::new(200).set_body_json(json!({
                "models":[
                    {"name":"large:latest", "size":9_000_000_000u64, "size_vram":5_333_539_264u64},
                    {"model":"cpu", "size_vram":0}
                ]
            })),
        )
        .await;
        let mut api = client(&server);
        api.key = None;
        assert_eq!(
            api.loaded().await.unwrap(),
            vec![
                ("large:latest".to_owned(), 5_333_539_264u64),
                ("cpu".to_owned(), 0)
            ]
        );
        let calls = server.received_requests().await.unwrap();
        assert_eq!(calls.len(), 2);
        assert!(
            calls
                .iter()
                .all(|r| !r.headers.contains_key("authorization"))
        );
    }

    #[tokio::test]
    async fn no_key_to_an_unknown_service_and_no_redirects_or_echoed_errors() {
        let unknown = MockServer::start().await;
        route(
            &unknown,
            "GET",
            "/",
            ResponseTemplate::new(200).set_body_string("other service"),
        )
        .await;
        assert!(client(&unknown).hold("model", false).await.is_err());
        let calls = unknown.received_requests().await.unwrap();
        assert_eq!(calls.len(), 1);
        assert!(!calls[0].headers.contains_key("authorization"));

        for response in [
            ResponseTemplate::new(307).insert_header("location", "/wrong"),
            ResponseTemplate::new(500).set_body_string("private"),
            ResponseTemplate::new(200).set_body_json(json!({"error":"private"})),
            ResponseTemplate::new(200).set_body_json(json!({"models":[{"name":"cpu","size":10}]})),
            ResponseTemplate::new(200).set_body_bytes(vec![b' '; MAX_LIST + 1]),
        ] {
            let server = ollama().await;
            route(&server, "GET", "/api/ps", response).await;
            let error = client(&server).loaded().await.unwrap_err();
            assert!(!error.contains("mock-key") && !error.contains("private"));
            assert_eq!(server.received_requests().await.unwrap().len(), 2);
        }
    }
}
