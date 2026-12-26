//! One read-only OneComme subscription. The parent owns retries and cancellation.

use super::{Platform, ViewerLine};
use futures::{SinkExt, StreamExt};
use serde_json::Value;
use std::{
    net::{Ipv4Addr, SocketAddrV4},
    time::Duration,
};
use tokio::{net::TcpStream, sync::mpsc::Sender, time::timeout};
use tokio_tungstenite::{
    WebSocketStream, client_async_with_config,
    tungstenite::{Message, protocol::WebSocketConfig},
};
use tracing::{Dispatch, instrument::WithSubscriber};

#[cfg(test)]
mod tests;
mod text;

const STARTUP: Duration = Duration::from_secs(5);
const MAX_MESSAGE: usize = 1024 * 1024;
const MAX_BATCH: usize = 64;
const MAX_ID_BYTES: usize = 256;
const MAX_UPDATE_BYTES: usize = 64 * 1024;

pub(super) enum Update {
    Online,
    Add(Vec<ViewerLine>),
    Delete(Vec<String>),
    Clear,
}

pub(super) async fn listen(sender: Sender<Update>) -> Result<(), ()> {
    // Tungstenite can trace entire frames through the desktop's log bridge.
    // Suppress that subscriber only while this connection is being polled.
    tokio::select! {
        () = sender.closed() => Ok(()),
        result = session(11180, &sender).with_subscriber(Dispatch::none()) => result,
    }
}

async fn session(port: u16, sender: &Sender<Update>) -> Result<(), ()> {
    let mut socket = timeout(STARTUP, connect(port)).await.map_err(|_| ())??;
    sender.send(Update::Online).await.map_err(|_| ())?;
    while let Some(event) = next_event(&mut socket).await? {
        if let Some(update) = live_update(event) {
            sender.send(update).await.map_err(|_| ())?;
        }
    }
    Ok(())
}

type Socket = WebSocketStream<TcpStream>;

async fn connect(port: u16) -> Result<Socket, ()> {
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
    let stream = TcpStream::connect(address).await.map_err(|_| ())?;
    let url = format!("ws://{address}/sub?p=comments,deleted,clear");
    let config = WebSocketConfig::default()
        .max_frame_size(Some(MAX_MESSAGE))
        .max_message_size(Some(MAX_MESSAGE))
        .write_buffer_size(0)
        .max_write_buffer_size(4096);
    let (mut socket, _) = client_async_with_config(url, stream, Some(config))
        .await
        .map_err(|_| ())?;

    // The same deadline covers TCP, upgrade and readiness, even across pings.
    while let Some(event) = next_event(&mut socket).await? {
        let data = &event["data"];
        if event["type"] == "connected"
            && data.is_object()
            && data.get("comments").is_none_or(Value::is_array)
        {
            return Ok(socket);
        }
    }
    Err(())
}

async fn next_event(socket: &mut Socket) -> Result<Option<Value>, ()> {
    while let Some(message) = socket.next().await {
        match message.map_err(|_| ())? {
            Message::Text(text) => {
                if let Ok(event) = serde_json::from_str(&text) {
                    return Ok(Some(event));
                }
            }
            // Reading a ping already queued its pong. Never write application data.
            Message::Ping(_) => socket.flush().await.map_err(|_| ())?,
            Message::Close(_) => {
                // Acknowledge, then give the server a bounded chance to close
                // TCP first. Dropping immediately can reset the socket on Windows.
                let _ = timeout(Duration::from_secs(1), async {
                    if socket.flush().await.is_ok() {
                        let _ = socket.next().await;
                    }
                })
                .await;
                break;
            }
            _ => {}
        }
    }
    Ok(None)
}

fn live_update(event: Value) -> Option<Update> {
    let data = &event["data"];
    match event["type"].as_str()? {
        // Reject ambiguous init flags as well as actual history snapshots.
        "comments" if allows_text(data) && data.get("options").is_none_or(allows_text) => {
            let mut remaining = MAX_UPDATE_BYTES;
            let mut lines = Vec::new();
            for line in batch(&data["comments"])?.iter().filter_map(viewer_line) {
                remaining = remaining.checked_sub(line.id.len() + line.text.len())?;
                lines.push(line);
            }
            (!lines.is_empty()).then_some(Update::Add(lines))
        }
        "deleted" => {
            // On a bulk moderation event prefer clearing to retaining a
            // removed comment. Keep the per-event work bounded.
            let Some(items) = batch(data) else {
                return Some(Update::Clear);
            };
            let ids: Vec<_> = items.iter().filter_map(comment_id).collect();
            (!ids.is_empty()).then_some(Update::Delete(ids))
        }
        "clear" => Some(Update::Clear),
        // In particular, never replay comments from a connected event.
        _ => None,
    }
}

fn batch(value: &Value) -> Option<&[Value]> {
    let items = value.as_array()?;
    (items.len() <= MAX_BATCH).then_some(items)
}

fn comment_id(data: &Value) -> Option<String> {
    let id = data["id"].as_str()?;
    if id.is_empty()
        || id.len() > MAX_ID_BYTES
        || id.chars().any(|c| c.is_whitespace() || text::control(c))
    {
        return None;
    }
    Some(id.to_owned())
}

fn viewer_line(entry: &Value) -> Option<ViewerLine> {
    let platform = match entry["service"].as_str()? {
        "twitch" => Platform::Twitch,
        "youtube" => Platform::Youtube,
        _ => return None,
    };
    let data = &entry["data"];
    // The tester can impersonate either service. Only the nested ID identifies
    // a comment and matches OneComme's deleted events.
    if entry["id"] == "COMMENT_TESTER"
        || data["userId"]
            .as_str()
            .is_some_and(|id| id.starts_with("onecomme.system"))
        || !allows_text(entry)
        || !allows_text(data)
    {
        return None;
    }
    Some(ViewerLine {
        platform,
        id: comment_id(data)?,
        text: text::plain(data["comment"].as_str()?)?,
    })
}

// Only inspect exclusion/visibility markers. In particular, a viewer being
// a moderator is unrelated to their message having been moderated.
fn allows_text(fields: &Value) -> bool {
    let Some(fields) = fields.as_object() else {
        return false;
    };
    fields.iter().all(|(key, value)| match key.as_str() {
        "init"
        | "isSystem"
        | "isSystemMessage"
        | "isSystemComment"
        | "system"
        | "isTest"
        | "test"
        | "isHidden"
        | "hidden"
        | "isBlocked"
        | "isModerated"
        | "moderated"
        | "autoModerated"
        | "isAutoModerated"
        | "approvedAfterAutoModeration"
        | "isDeleted"
        | "deleted"
        | "isPrivate"
        | "private"
        | "isWhisper"
        | "whisper"
        | "isReaction"
        | "hasGift"
        | "isChannelPoint"
        | "isSponsorshipGiftReceiver"
        | "isSponsorshipGiftSender" => value.as_bool() == Some(false),
        "commentVisible" | "visible" | "isVisible" | "public" | "isPublic" => {
            value.as_bool() == Some(true)
        }
        "visibility" => value == "public",
        "type" | "messageType" => matches!(
            value.as_str(),
            Some("text" | "comment" | "chat" | "textMessageEvent")
        ),
        "giftType" | "reward" | "membership" | "moderation" | "systemMessageType"
        | "systemType" => value.is_null(),
        "meta" => value["type"].is_null() && value["moderation"].is_null(),
        _ => true,
    })
}
