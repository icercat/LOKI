//! Ask Ollama for declared capabilities, without generating or loading a model.
use std::time::Duration;

use crate::openai::{authorized, checked_base_url, client_for};
use serde_json::{Value, json};

fn ollama_root(raw: &str) -> Option<String> {
    let base = checked_base_url(raw).ok()?;
    let url = reqwest::Url::parse(&base).ok()?;
    if url.port() != Some(11434) && url.host_str() != Some("ollama") {
        return None;
    }
    if url.query().is_some() || url.fragment().is_some() || url.path() != "/v1" {
        return None;
    }
    Some(base.strip_suffix("/v1")?.to_owned())
}

pub async fn capabilities(url: &str, key: Option<&str>, names: &[String]) -> Value {
    let Some(root) = ollama_root(url) else {
        return json!({});
    };
    let Ok(http) = client_for(url, Duration::from_secs(2))
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(3))
        .build()
    else {
        return json!({});
    };
    let get = |path: &str| authorized(http.get(format!("{root}/api/{path}")), key);
    let mut result = json!({});
    let inspect = async {
        let loaded = match get("ps").send().await {
            Ok(response) => response.json::<Value>().await.unwrap_or_default(),
            Err(_) => Value::Null,
        };
        let installed = match get("tags").send().await {
            Ok(response) => response.json::<Value>().await.unwrap_or_default(),
            Err(_) => Value::Null,
        };
        for name in names
            .iter()
            .filter(|name| !name.is_empty() && name.len() <= 256)
            .take(64)
        {
            let req = http
                .post(format!("{root}/api/show"))
                .json(&json!({"model":name}));
            let Ok(response) = authorized(req, key).send().await else {
                break;
            };
            if !response.status().is_success() {
                result[name] =
                    json!({"capabilities":[],"vram":null,"error":response.status().as_u16()});
                continue;
            }
            let Ok(info) = response.json::<Value>().await else {
                continue;
            };
            let Some(caps) = info["capabilities"].as_array() else {
                continue;
            };
            let vram = loaded["models"]
                .as_array()
                .and_then(|list| {
                    list.iter().find(|m| {
                        m["name"].as_str() == Some(name) || m["model"].as_str() == Some(name)
                    })
                })
                .and_then(|m| m["size_vram"].as_u64());
            let digest = installed["models"]
                .as_array()
                .and_then(|list| {
                    list.iter().find(|m| {
                        m["name"].as_str() == Some(name) || m["model"].as_str() == Some(name)
                    })
                })
                .and_then(|m| m["digest"].as_str());
            result[name] = json!({"capabilities":caps,"vram":vram,"digest":digest});
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(12), inspect).await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inspect_only_the_ollama_origin() {
        assert_eq!(
            ollama_root("http://127.0.0.1:11434/v1/").as_deref(),
            Some("http://127.0.0.1:11434")
        );
        for url in [
            "https://api.example.org/v1",
            "http://127.0.0.1:11434/v1?key=1",
            "http://user:secret@ollama/v1",
            "http://ollama/other/v1",
        ] {
            assert_eq!(ollama_root(url), None)
        }
    }
}
