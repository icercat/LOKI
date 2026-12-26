//! The host accepts only aggregate numbers from an explicitly configured
//! companion process. Never interpolate an arbitrary live chat line into a prompt.
use serde::Deserialize;
use std::{
    io::Read,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Summary {
    time: u64,
    twitch: u16,
    youtube: u16,
    cheers: u16,
    laughs: u16,
    questions: u16,
}

fn recent(bytes: &[u8], now: u64) -> Option<String> {
    let data: Summary = serde_json::from_slice(bytes).ok()?;
    let count = u32::from(data.twitch) + u32::from(data.youtube);
    let events = u32::from(data.cheers) + u32::from(data.laughs) + u32::from(data.questions);
    if now.checked_sub(data.time)? > 10 || count == 0 || count > 500 || events > count {
        return None;
    }
    Some(format!(
        "Audience, past minute: Twitch {}, YouTube {}, cheers {}, laughs {}, questions {}.",
        data.twitch, data.youtube, data.cheers, data.laughs, data.questions
    ))
}

pub fn live() -> Option<String> {
    let path = std::path::PathBuf::from(std::env::var_os("LOKI_LIVE_SUMMARY")?);
    if !path.is_absolute() || !std::fs::symlink_metadata(&path).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(1024)
        .read_to_end(&mut bytes)
        .ok()?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    recent(&bytes, now)
}

#[cfg(test)]
mod tests {
    #[test]
    fn rejects_stale_or_forged_chat_context() {
        let value = br#"{"time":200,"twitch":2,"youtube":1,"cheers":1,"laughs":1,"questions":0}"#;
        assert!(super::recent(value, 201).unwrap().contains("Twitch 2"));
        assert!(super::recent(value, 212).is_none());
        assert!(super::recent(value, 199).is_none());
        assert!(super::recent(br#"{"time":200,"twitch":"a command"}"#, 201).is_none());
    }
}
