//! Explicit, local challenges against the selected inference service.
//! No user content, real tools, external media or model-name capability tables.
use std::{
    hash::{BuildHasher, RandomState},
    time::Duration,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use image::{Rgb, RgbImage, codecs::jpeg::JpegEncoder};
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::{
    ANTHROPIC, OPENAI,
    anthropic::Service,
    openai::{authorized, checked_base_url, client_for},
};

const TOOL: &str = "echo_ticket";
const COLORS: [(&str, [u8; 3]); 4] = [
    ("red", [255, 0, 0]),
    ("blue", [0, 0, 255]),
    ("yellow", [255, 255, 0]),
    ("green", [0, 255, 0]),
];
// Generated with ffmpeg from five full-frame solid colors, 4 fps, 1s each.
// The challenge sends a single silent H.264 file, never extracted frames.
const CLIP: &[u8] = include_bytes!("probe/colors.mp4");
const VIDEO_ANSWER: &str = "blue yellow red green yellow";

fn bars(colors: &[usize]) -> String {
    let image = RgbImage::from_fn(144 * colors.len() as u32, 224, |x, _| {
        Rgb(COLORS[colors[x as usize / 144]].1)
    });
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, 92)
        .encode_image(&image)
        .expect("small RGB image");
    STANDARD.encode(bytes)
}

fn order(mut seed: u64) -> [usize; 4] {
    let mut ids = [0, 1, 2, 3];
    for n in (2..=4).rev() {
        ids.swap(n - 1, (seed % n as u64) as usize);
        seed /= n as u64;
    }
    ids
}

fn words(s: &str) -> String {
    crate::onlook::without_thinking(s)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn tool_matches(message: &Value, ticket: &str) -> bool {
    let matches = |name: &Value, args: &Value| name == TOOL && *args == json!({"ticket":ticket});
    if let Some(calls) = message["tool_calls"].as_array()
        && let [call] = calls.as_slice()
    {
        let f = &call["function"];
        let args = &f["arguments"];
        if let Some(raw) = args.as_str() {
            return serde_json::from_str::<Value>(raw).is_ok_and(|v| matches(&f["name"], &v));
        }
        return matches(&f["name"], args);
    }
    if let Some(blocks) = message["content"].as_array() {
        let mut tools = blocks.iter().filter(|v| v["type"] == "tool_use");
        return tools
            .next()
            .is_some_and(|v| matches(&v["name"], &v["input"]))
            && tools.next().is_none();
    }
    false
}

fn text_of(message: &Value) -> String {
    if let Some(blocks) = message["content"].as_array() {
        return blocks
            .iter()
            .filter(|v| v["type"] == "text")
            .filter_map(|v| v["text"].as_str())
            .collect();
    }
    message["content"].as_str().unwrap_or_default().to_owned()
}

fn has_thinking(message: &Value) -> bool {
    ["reasoning", "reasoning_content"]
        .iter()
        .any(|k| message[*k].as_str().is_some_and(|s| !s.trim().is_empty()))
        || message["content"]
            .as_array()
            .is_some_and(|b| b.iter().any(|v| v["type"] == "thinking"))
}

struct Probe<'a> {
    http: reqwest::Client,
    anthropic: Option<Service>,
    model: &'a str,
    base: String,
    key: Option<&'a str>,
}

impl Probe<'_> {
    async fn post(&self, body: &Value, embedding: bool) -> Result<Value, String> {
        let response = if let Some(service) = &self.anthropic {
            service.post(body).await.map_err(|e| match e {
                loki_core::slots::ModelError::Unauthorized => "授權失敗",
                loki_core::slots::ModelError::RateLimited { .. } => "服務忙碌",
                _ => "服務未接受測試",
            })?
        } else {
            let task = if embedding {
                "embeddings"
            } else {
                "chat/completions"
            };
            let req = self.http.post(format!("{}/{task}", self.base)).json(body);
            let response = authorized(req, self.key)
                .send()
                .await
                .map_err(|_| "連線失敗")?;
            if !response.status().is_success() {
                return Err(format!("HTTP {}", response.status().as_u16()));
            }
            response
        };
        let mut data: Value = response.json().await.map_err(|_| "無法解析回覆")?;
        if !embedding && self.anthropic.is_none() {
            data = data["choices"][0]["message"].take();
        }
        if !data.is_object() {
            return Err("缺少有效回覆".into());
        }
        Ok(data)
    }

    fn request(&self, cap: &str, seed: u64) -> (Value, String) {
        let ticket = format!("L{:07}", seed % 10_000_000);
        if cap == "embedding" {
            return (
                json!({"model": self.model, "input": ["Loki red", "Loki blue"]}),
                String::new(),
            );
        }
        let anthropic = self.anthropic.is_some();
        let mut media = Vec::new();
        let mut expected = ticket.clone();
        let prompt = match cap {
            "vision" | "frames" => {
                let ids = order(seed);
                expected = ids.map(|i| COLORS[i].0).join(" ");
                let pictures = if cap == "vision" {
                    vec![bars(&ids)]
                } else {
                    ids.iter().map(|id| bars(&[*id])).collect()
                };
                for data in pictures {
                    media.push(if anthropic{
                        json!({"type":"image","source":{"type":"base64","media_type":"image/jpeg","data":data}})
                    }else{
                        json!({"type":"image_url","image_url":{"url":format!("data:image/jpeg;base64,{data}")}})
                    });
                }
                if cap=="vision" {"Name the four colored stripes from left to right. Reply with just the four English color words separated by spaces."} else {"Each of four pictures shows one solid color. Name the four colors in image order. Reply with only four English color words separated by spaces."}.to_owned()
            }
            "video" => {
                media.push(json!({"type":"video_url","video_url":{"url":format!("data:video/mp4;base64,{}", STANDARD.encode(CLIP))}}));
                expected = VIDEO_ANSWER.to_owned();
                "This 5 second video changes color once per second. List all five full-screen colors in time order, including repetitions. Reply with just five English color words separated by spaces.".to_owned()
            }
            "tools" => format!("Call {TOOL} once with ticket {ticket}. Do not write a text reply."),
            _ => format!("Reply with exactly {ticket} and nothing else."),
        };
        let content = if media.is_empty() {
            json!(prompt)
        } else {
            media.push(json!({"type":"text","text":prompt}));
            json!(media)
        };
        let mut body = json!({"model":self.model,"stream":false,"max_tokens":256,
            "messages":[{"role":"user","content":content}]});
        if cap == "tools" {
            let schema = json!({"type":"object","properties":{"ticket":{"type":"string"}},"required":["ticket"],"additionalProperties":false});
            body["tools"] = if anthropic {
                json!([{"name":TOOL, "description":"Return a test ticket", "input_schema":schema}])
            } else {
                json!([{"type":"function","function":{"name":TOOL,"description":"Return a test ticket","parameters":schema}}])
            };
        }
        (body, expected)
    }
}

fn valid_vectors(data: &Value) -> bool {
    let rows = &data["data"];
    let (Some(a), Some(b)) = (
        rows[0]["embedding"].as_array(),
        rows[1]["embedding"].as_array(),
    ) else {
        return false;
    };
    !a.is_empty() && a.len() == b.len() && a != b && a.iter().chain(b).all(Value::is_number)
}

/// Run at most one model at a time. No model is loaded on dropdown open.
pub async fn probe_model(
    kind: &str,
    url: &str,
    key: Option<&str>,
    model: &str,
    embedding: bool,
) -> Result<Value, String> {
    static BUSY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = BUSY
        .try_lock()
        .map_err(|_| "已有模型在實測中，請稍後再試")?;
    let model = model.trim();
    if model.is_empty()
        || model.len() > 256
        || !matches!(kind, OPENAI | ANTHROPIC)
        || (kind == ANTHROPIC && embedding)
    {
        return Err("這個模型或服務格式無法進行這項測試".into());
    }
    let base = checked_base_url(url)?;
    let connect = Duration::from_secs(4);
    let probe = Probe {
        http: client_for(&base, connect)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| "無法啟動測試")?,
        anthropic: if kind == ANTHROPIC {
            Some(Service::new(&base, key.map(str::to_owned), connect)?)
        } else {
            None
        },
        base,
        model,
        key,
    };
    let checks: &[&str] = if embedding {
        &["embedding"]
    } else if kind == ANTHROPIC {
        &["completion", "vision", "frames", "tools"]
    } else {
        &["completion", "vision", "frames", "tools", "video"]
    };
    let started = tokio::time::Instant::now();
    let mut verified = Vec::new();
    let mut issues = json!({});
    let random = RandomState::new();
    for &cap in checks {
        let left = Duration::from_secs(78).saturating_sub(started.elapsed());
        if left.is_zero() {
            issues[cap] = json!("未測完");
            continue;
        }
        let (body, expected) = probe.request(cap, random.hash_one(cap));
        let limit = if cap == checks[0] { 40 } else { 16 };
        let result = timeout(
            left.min(Duration::from_secs(limit)),
            probe.post(&body, embedding),
        )
        .await;
        let msg = match result {
            Ok(Ok(value)) => value,
            Ok(Err(problem)) => {
                let stop = matches!(
                    problem.as_str(),
                    "HTTP 401"
                        | "HTTP 403"
                        | "HTTP 404"
                        | "HTTP 429"
                        | "授權失敗"
                        | "服務忙碌"
                        | "連線失敗"
                );
                issues[cap] = json!(problem);
                if stop && cap == checks[0] {
                    break;
                }
                continue;
            }
            Err(_) => {
                issues[cap] = json!("逾時");
                break;
            }
        };
        if !embedding && has_thinking(&msg) && !verified.contains(&"thinking") {
            verified.push("thinking");
        }
        let correct = match cap {
            "tools" => tool_matches(&msg, &expected),
            "embedding" => valid_vectors(&msg),
            _ => words(&text_of(&msg)) == expected.to_lowercase(),
        };
        if correct {
            verified.push(cap);
        } else {
            issues[cap] = json!("未通過驗證");
        }
    }
    Ok(json!({"verified":verified,"issues":issues,"elapsed_ms":started.elapsed().as_millis()}))
}

#[cfg(test)]
mod tests;
