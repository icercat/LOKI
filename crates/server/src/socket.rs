//! One WebSocket connection: authenticate, then relay requests and events.

use std::{sync::Arc, time::Duration};

use axum::{
    extract::{
        State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{HeaderMap, StatusCode, header::ORIGIN},
    response::{IntoResponse, Response},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use futures::{StreamExt, stream::FuturesUnordered};
use loki_core::{
    DreamError, EngineError, Event, Origin, Reply, StoreError,
    slots::{ModelError, OmniInput, Recording},
    store::NewTurn,
};
use loki_protocol::{
    ClientEnvelope, ClientMessage, HostStatus, ModelState, PROTOCOL_VERSION, ServerEnvelope,
    ServerMessage, Vram,
};
use loki_providers::omni;
use tokio::{
    sync::{Semaphore, broadcast::error::RecvError, mpsc},
    time::{Instant, interval, timeout},
};

use crate::{
    host::HostState,
    inbox::{self, Part},
    picture::picture,
};

/// Room for a minute of talking, 16 kHz with 16 bits, or a part of a file, in
/// Base64.
const MAX_MESSAGE_BYTES: usize = 3 * 1024 * 1024;
// A full minute of PCM and a 2 MiB image can share one authenticated turn.
const MAX_OMNI_MESSAGE_BYTES: usize = 6 * 1024 * 1024;
const MAX_OMNI_ID_BYTES: usize = 256;
const MAX_SPEECH_CHARS: usize = 600;
// Leave room for Base64 and the envelope.
const MAX_SPEECH_BYTES: usize = omni::MAX_AUDIO_BYTES;
const SPEECH_TIMEOUT: Duration = Duration::from_secs(65);
const MAX_NAME_CHARS: usize = 40;
/// Parts of files that one connection may have in memory at the same time.
const MAX_PARTS: usize = 2;
/// How many changes that dreams made are listed: weeks of them.
const MAX_CHANGES: u32 = 300;
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
/// Also how long a revoked device can stay connected at most.
const CHECK_EVERY: Duration = Duration::from_secs(15);
const SILENCE_LIMIT: Duration = Duration::from_secs(50);

struct Peer {
    name: String,
    /// `None` for the owner app, which is not a registered device.
    device_id: Option<String>,
}

impl Peer {
    fn can_configure(&self, state: &HostState) -> bool {
        self.device_id.is_some() && self.device_id == state.settings_device
    }

    fn origin(&self) -> Origin {
        match self.device_id {
            None => Origin::Host,
            Some(_) => Origin::Device,
        }
    }
}

struct Closed;

/// Subscriptions and progress polls can continue indefinitely without a user.
fn passive(message: &ClientMessage) -> bool {
    match message {
        ClientMessage::StatusGet
        | ClientMessage::ActivityWatch { .. }
        | ClientMessage::ScreenOffer => true,
        ClientMessage::SettingsForm { action, .. } => action == "helper",
        _ => false,
    }
}

pub(crate) async fn upgrade(
    State(state): State<Arc<HostState>>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    // Browsers always send an origin, so a web page cannot reach the host.
    if let Some(origin) = headers.get(ORIGIN) {
        let allowed = origin
            .to_str()
            .is_ok_and(|origin| state.allowed_origins.iter().any(|known| known == origin));
        if !allowed {
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    upgrade
        .max_message_size(MAX_OMNI_MESSAGE_BYTES)
        .on_upgrade(move |socket| async move {
            let mut connection = Connection { socket, state };
            // Closing is the normal way for a connection to end.
            let _ = connection.serve().await;
        })
}

struct Connection {
    socket: WebSocket,
    state: Arc<HostState>,
}

impl Connection {
    async fn send(
        &mut self,
        request_id: Option<String>,
        message: ServerMessage,
    ) -> Result<(), Closed> {
        let envelope = ServerEnvelope {
            v: PROTOCOL_VERSION,
            request_id,
            message,
        };
        let json = serde_json::to_string(&envelope).map_err(|_| Closed)?;
        self.socket
            .send(Message::Text(json.into()))
            .await
            .map_err(|_| Closed)
    }

    async fn refuse(&mut self, code: &str, message: &str) -> Closed {
        let _ = self.send(None, error(code, message)).await;
        let _ = self.socket.send(Message::Close(None)).await;
        Closed
    }

    async fn serve(&mut self) -> Result<(), Closed> {
        let peer = self.greet().await?;
        if let Some(id) = &peer.device_id {
            *self.state.online().entry(id.clone()).or_default() += 1;
        }
        let result = self.relay(&peer).await;
        if let Some(id) = &peer.device_id {
            let mut online = self.state.online();
            if let Some(count) = online.get_mut(id) {
                *count -= 1;
                if *count == 0 {
                    online.remove(id);
                }
            }
        }
        result
    }

    async fn greet(&mut self) -> Result<Peer, Closed> {
        let state = Arc::clone(&self.state);
        let Ok(_place) = state.greeting.try_acquire() else {
            return Err(self.refuse("busy", "too many new connections").await);
        };
        let first = match timeout(HELLO_TIMEOUT, self.socket.recv()).await {
            Ok(Some(Ok(Message::Text(text)))) if text.len() <= MAX_MESSAGE_BYTES => text,
            _ => return Err(self.refuse("hello_expected", "send hello first").await),
        };
        let Ok(envelope) = serde_json::from_str::<ClientEnvelope>(&first) else {
            return Err(self.refuse("hello_expected", "send hello first").await);
        };
        if envelope.v != PROTOCOL_VERSION {
            let message = format!("this host speaks protocol version {PROTOCOL_VERSION}");
            return Err(self.refuse("version_mismatch", &message).await);
        }
        let ClientMessage::Hello { token, device_name } = envelope.message else {
            return Err(self.refuse("hello_expected", "send hello first").await);
        };
        if let Err(message) = state.admit(true) {
            self.send(envelope.request_id, error("busy", message))
                .await?;
            let _ = self.socket.send(Message::Close(None)).await;
            return Err(Closed);
        }

        let is_owner = self
            .state
            .owner_token
            .as_deref()
            .is_some_and(|owner| same(owner.as_bytes(), token.as_bytes()));
        let peer = if is_owner {
            Peer {
                name: clean_name(&device_name).unwrap_or_else(|| self.state.host_name.clone()),
                device_id: None,
            }
        } else {
            match self.state.engine.store().authenticate(&token).await {
                Ok(Some(device)) => Peer {
                    name: device.name,
                    device_id: Some(device.id),
                },
                Ok(None) => return Err(self.refuse("unauthorized", "unknown token").await),
                Err(problem) => {
                    tracing::error!(%problem, "could not check a token");
                    return Err(self.refuse("internal", "the host has a problem").await);
                }
            }
        };
        let welcome = ServerMessage::Welcome {
            host_name: self.state.host_name.clone(),
            device_name: peer.name.clone(),
            owner: peer.device_id.is_none(),
            can_configure: peer.can_configure(&self.state),
            device_id: peer.device_id.clone(),
        };
        self.send(envelope.request_id, welcome).await?;
        Ok(peer)
    }

    async fn relay(&mut self, peer: &Peer) -> Result<(), Closed> {
        let mut events = self.state.engine.subscribe();
        let (slow, mut slow_answers) = mpsc::unbounded_channel();
        // One bounded translation per connection. Closing the socket drops
        // the model future, and it cannot block delivery of normal chat.
        let mut translations = FuturesUnordered::new();
        let mut translating_id = None;
        let mut speeches = FuturesUnordered::new();
        let mut speaking_id = None;
        let mut omni_speeches = FuturesUnordered::new();
        let parts = Arc::new(Semaphore::new(MAX_PARTS));
        let stopping = self.state.stopping.clone();
        let mut check = interval(CHECK_EVERY);
        let mut heard_at = Instant::now();
        let mut opened: Option<String> = None;
        // Set for an avatar, which follows every conversation.
        let mut on_stage = None;
        let mut screen = None;

        loop {
            tokio::select! {
                () = stopping.cancelled() => {
                    let _ = self.socket.send(Message::Close(None)).await;
                    return Ok(());
                }
                // Nothing more is read until a part is saved. The answer to it
                // brings the loop back here.
                incoming = self.socket.recv(), if parts.available_permits() > 0 => {
                    heard_at = Instant::now();
                    match incoming {
                        Some(Ok(Message::Text(text))) => {
                            let Ok(envelope) = serde_json::from_str::<ClientEnvelope>(&text) else {
                                self.send(None, error("bad_message", "not a known message")).await?;
                                continue;
                            };
                            let id = envelope.request_id;
                            if text.len() > MAX_MESSAGE_BYTES
                                && !matches!(envelope.message, ClientMessage::OmniStart { .. })
                            {
                                self.send(id, error("bad_message", "message too large")).await?;
                                continue;
                            }
                            // Account for work before it can be queued, including
                            // requests that will outlive this connection.
                            let busy = match self.state.admit(passive(&envelope.message)) {
                                Ok(busy) => busy,
                                Err(message) => {
                                    self.send(id, error("busy", message)).await?;
                                    continue;
                                }
                            };
                            if let ClientMessage::SpeechTranslate { text } = envelope.message {
                                // A user can stop reading and immediately select
                                // another message. Drop the abandoned model call.
                                if !translations.is_empty() {
                                    translations.clear();
                                    self.send(translating_id.take(), error("speech_replaced", "new narration selected")).await?;
                                }
                                translating_id = id;
                                let model = Arc::clone(self.state.engine.model());
                                translations.push(async move {
                                    let answer = match loki_core::spoken_japanese(model.as_ref(), &text).await {
                                        Ok(text) => ServerMessage::SpeechTranslated { text },
                                        Err(_) => error("translation_failed", "Japanese narration unavailable"),
                                    };
                                    (answer, busy)
                                });
                                continue;
                            }
                            if matches!(
                                envelope.message,
                                ClientMessage::OmniAudio { .. } | ClientMessage::OmniJapanese { .. }
                            ) {
                                if !omni_speeches.is_empty() {
                                    self.send(id, error("busy", "Omni 正在處理上一段語音。")).await?;
                                    continue;
                                }
                                let state = Arc::clone(&self.state);
                                omni_speeches.push(async move {
                                    (id, omni_speech(&state, peer, envelope.message).await, busy)
                                });
                                continue;
                            }
                            if let ClientMessage::SpeechGet { text } = envelope.message {
                                if !speeches.is_empty() {
                                    speeches.clear();
                                    self.send(speaking_id.take(), error("speech_replaced", "new narration selected")).await?;
                                }
                                speaking_id = id;
                                let state = Arc::clone(&self.state);
                                speeches.push(async move { (speech(&state, &text).await, busy) });
                                continue;
                            }
                            if let ClientMessage::TranscriptGet { audio, media_type } = envelope.message {
                                let (state, slow) = (Arc::clone(&self.state), slow.clone());
                                tokio::spawn(async move {
                                    let _ = slow.send((id, transcript(&state, &audio, media_type).await, busy));
                                });
                                continue;
                            }
                            if let ClientMessage::PictureGet { turn_id, src, large } = envelope.message {
                                let (state, slow) = (Arc::clone(&self.state), slow.clone());
                                tokio::spawn(async move {
                                    let _ = slow.send((id, picture(&state, &turn_id, &src, large).await, busy));
                                });
                                continue;
                            }
                            if let ClientMessage::FileAdd { conversation_id, name, data, path } = envelope.message {
                                let (state, slow) = (Arc::clone(&self.state), slow.clone());
                                let part = Part { conversation_id, name, data, path };
                                let place = Arc::clone(&parts).try_acquire_owned();
                                tokio::spawn(async move {
                                    let answer = inbox::add(&state, part).await;
                                    drop(place);
                                    let _ = slow.send((id, answer, busy));
                                });
                                continue;
                            }
                            if let ClientMessage::SettingsForm { action, value } = envelope.message {
                                let own_form = (crate::knowledge::ACTIONS.contains(&action.as_str()) ||
                                    matches!(action.as_str(), "remark_memory" | "memory_import" | "tools_read" | "tools_save" | "tools_discover"))
                                    && peer.origin() == Origin::Host;
                                if !own_form && !peer.can_configure(&self.state) {
                                    self.send(id, error("forbidden", "settings access required")).await?;
                                    continue;
                                }
                                let (state, slow) = (Arc::clone(&self.state), slow.clone());
                                tokio::spawn(async move {
                                    let answer = tokio::select! {
                                        () = state.stopping.cancelled() => return,
                                        result = crate::remote::form(&state, &action, value) => match result {
                                            Ok(value) => ServerMessage::SettingsForm { value },
                                            Err(detail) => error("settings_failed", &detail),
                                        },
                                    };
                                    let _ = slow.send((id, answer, busy));
                                });
                                continue;
                            }
                            if envelope.message == ClientMessage::StatusGet {
                                // Asks the model service, so it must not hold up the rest.
                                let (state, slow) = (Arc::clone(&self.state), slow.clone());
                                tokio::spawn(async move {
                                    let _ = slow.send((id, status(&state).await, busy));
                                });
                                continue;
                            }
                            if let ClientMessage::ConversationOpen { id } = &envelope.message {
                                opened = Some(id.clone());
                            }
                            if let ClientMessage::ActivityWatch { actions } = &envelope.message {
                                on_stage = Some(self.state.stage.enter(actions.clone()));
                            }
                            if envelope.message == ClientMessage::ScreenOffer {
                                screen.get_or_insert_with(|| self.state.screens.offer());
                            }
                            let answer = handle(&self.state, peer, envelope.message)
                                .await
                                .unwrap_or_else(|problem| describe(&problem));
                            self.send(id, answer).await?;
                        }
                        Some(Ok(Message::Close(_)) | Err(_)) | None => return Ok(()),
                        Some(Ok(_)) => {}
                    }
                }
                Some((id, answer, _busy)) = slow_answers.recv() => self.send(id, answer).await?,
                Some((answer, _busy)) = translations.next(), if !translations.is_empty() => {
                    self.send(translating_id.take(), answer).await?;
                }
                Some((answer, _busy)) = speeches.next(), if !speeches.is_empty() => {
                    self.send(speaking_id.take(), answer).await?;
                }
                Some((id, answer, _busy)) = omni_speeches.next(), if !omni_speeches.is_empty() => {
                    self.send(id, answer).await?;
                }
                event = events.recv() => match event {
                    Ok(event) => {
                        if let Some(message) = relayed(event, opened.as_deref(), on_stage.is_some()) {
                            let Ok(_busy) = self.state.admit(false) else { continue };
                            self.send(None, message).await?;
                        }
                    }
                    Err(RecvError::Lagged(_)) => self.send(None, ServerMessage::Resync).await?,
                    Err(RecvError::Closed) => return Ok(()),
                },
                _ = check.tick() => {
                    if let Some(id) = &peer.device_id {
                        let active = self.state.engine.store().device_is_active(id).await;
                        if matches!(active, Ok(false)) {
                            return Err(self.refuse("unauthorized", "this device was removed").await);
                        }
                    }
                    if heard_at.elapsed() > SILENCE_LIMIT {
                        return Ok(());
                    }
                    self.socket.send(Message::Ping(Vec::new().into())).await.map_err(|_| Closed)?;
                }
            }
        }
    }
}

/// Compares without revealing how much matched.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |diff, (x, y)| diff | (x ^ y)) == 0
}

fn clean_name(name: &str) -> Option<String> {
    let name: String = name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME_CHARS)
        .collect();
    (!name.is_empty()).then_some(name)
}

pub(crate) fn error(code: &str, message: &str) -> ServerMessage {
    ServerMessage::Error {
        code: code.into(),
        message: message.into(),
    }
}

pub(crate) fn describe(problem: &EngineError) -> ServerMessage {
    let code = match problem {
        EngineError::EmptyMessage => "empty_message",
        EngineError::OmniUnavailable => "omni_unavailable",
        EngineError::OmniBusy => "busy",
        EngineError::Stopping => "busy",
        EngineError::Store(StoreError::NotFound) => "not_found",
        EngineError::Store(StoreError::NotRetryable) => "not_retryable",
        EngineError::Store(problem) => {
            tracing::error!(%problem, "request failed");
            return error("internal", "the host could not read or save its data");
        }
    };
    error(code, &problem.to_string())
}

/// Conversation details go only to connections that have it open, and what an
/// avatar needs to connections that have one.
fn relayed(event: Event, opened: Option<&str>, has_avatar: bool) -> Option<ServerMessage> {
    let is_open = |id: &str| opened == Some(id);
    Some(match event {
        Event::ConversationChanged(conversation) => {
            ServerMessage::ConversationChanged { conversation }
        }
        Event::ConversationRemoved(id) => ServerMessage::ConversationRemoved { id },
        Event::TrustChanged {
            conversation_id,
            left,
        } if is_open(&conversation_id) => ServerMessage::TrustChanged {
            conversation_id,
            trusted_ms: left.commands_ms,
            files_ms: left.files_ms,
        },
        Event::Dreamt(report) => ServerMessage::Dreamt { report },
        Event::AvatarPlay(action) if has_avatar => ServerMessage::AvatarPlay { action },
        Event::TurnStatus(turn) if has_avatar || is_open(&turn.conversation_id) => {
            ServerMessage::TurnStatus { turn }
        }
        Event::Delta {
            turn_id,
            conversation_id,
            offset,
            text,
        } if has_avatar || is_open(&conversation_id) => ServerMessage::TurnDelta {
            turn_id,
            conversation_id,
            offset,
            text,
        },
        Event::Step {
            conversation_id,
            step,
        } if is_open(&conversation_id) => ServerMessage::TurnStep {
            conversation_id,
            step,
        },
        // A pet subscribes across conversations. End its typing animation
        // promptly without forwarding the trace, command or returned content.
        Event::Step { step, .. }
            if has_avatar
                && matches!(&step.detail, loki_protocol::StepDetail::ToolFinished { .. }) =>
        {
            ServerMessage::AvatarToolFinished {
                turn_id: step.turn_id,
            }
        }
        _ => return None,
    })
}

async fn remote_settings(
    state: &HostState,
    peer: &Peer,
    section: String,
    change: Option<(String, String)>,
) -> ServerMessage {
    if !peer.can_configure(state) {
        return error("forbidden", "settings access required");
    }
    if change.is_some() && matches!(section.as_str(), "tools" | "commands") {
        return error("invalid_settings", "請使用檔案或執行指令表單設定伺服器路徑");
    }
    if !matches!(
        section.as_str(),
        "model"
            | "context"
            | "memory"
            | "dream"
            | "reply"
            | "hearing"
            | "search"
            | "tools"
            | "commands"
    ) {
        return error("unknown_section", "無法遠端調整這個區段");
    }
    let _lock = state.settings_lock.lock().await;
    let folder = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let read = || crate::get_setting(&folder, Some(&section));
        let Ok(mut current) = read() else {
            return error("read_failed", "無法讀取主機設定");
        };
        if let Some((previous, text)) = change {
            if current != previous {
                return error("conflict", "設定已被修改，請重新讀取後再編輯");
            }
            let Ok(document) = text.parse::<toml_edit::DocumentMut>() else {
                return error("invalid_settings", "請檢查 TOML 格式");
            };
            let table = document.into_table().into_inline_table().to_string();
            if crate::set_setting(&folder, &section, &table).is_err() {
                return error(
                    "invalid_settings",
                    "無法儲存，請檢查設定欄位、服務與金鑰名稱",
                );
            }
            let Ok(saved) = read() else {
                return error("read_failed", "無法讀取儲存後的設定");
            };
            current = saved;
        }
        ServerMessage::SettingsValue {
            section,
            text: current,
        }
    })
    .await
    .unwrap_or_else(|_| error("internal", "無法處理主機設定"))
}

async fn handle(
    state: &HostState,
    peer: &Peer,
    message: ClientMessage,
) -> Result<ServerMessage, EngineError> {
    let engine = &state.engine;
    if matches!(
        message,
        ClientMessage::TurnStart { .. }
            | ClientMessage::OmniStart { .. }
            | ClientMessage::TurnRetry { .. }
    ) {
        state.refresh_prompt();
    }
    let is_device_message = matches!(
        message,
        ClientMessage::DeviceAdd { .. }
            | ClientMessage::DeviceList
            | ClientMessage::DeviceRevoke { .. }
    );
    if is_device_message && peer.device_id.is_some() && !peer.can_configure(state) {
        return Ok(error(
            "forbidden",
            "only the host's own app manages devices",
        ));
    }
    Ok(match message {
        ClientMessage::Hello { .. } => error("bad_message", "already connected"),
        ClientMessage::SettingsGet { section } => remote_settings(state, peer, section, None).await,
        ClientMessage::SettingsSet {
            section,
            previous,
            text,
        } => remote_settings(state, peer, section, Some((previous, text))).await,
        ClientMessage::SettingsForm { .. } => error("forbidden", "settings access required"),
        ClientMessage::SettingsRestart => {
            if !peer.can_configure(state) {
                return Ok(error("forbidden", "settings access required"));
            }
            let Ok(_guard) = state.settings_lock.try_lock() else {
                return Ok(error("busy", "請等伺服器儲存完成再重啟"));
            };
            if state.owner_token.is_some() {
                let Some(signal) = state.embedded_restart.get() else {
                    return Ok(error("restart_failed", "請在內建主機重新啟動"));
                };
                signal.notify_one();
                return Ok(ServerMessage::Ok);
            }
            match crate::ask(&state.data_dir, crate::Action::Restart) {
                Ok(_) => ServerMessage::Ok,
                Err(_) => error("restart_failed", "無法要求主機重新啟動"),
            }
        }
        ClientMessage::ConversationList => ServerMessage::ConversationList {
            items: engine.store().conversations().await?,
        },
        ClientMessage::ConversationOpen { id } => {
            let now = engine.snapshot(&id).await?;
            ServerMessage::ConversationSnapshot {
                conversation: now.conversation,
                turns: now.turns,
                trusted_ms: now.trusted.commands_ms,
                files_ms: now.trusted.files_ms,
            }
        }
        ClientMessage::ConversationCreate => ServerMessage::ConversationChanged {
            conversation: engine.create_conversation().await?,
        },
        ClientMessage::ConversationRemark { turn_id, text } => {
            if peer.origin() != Origin::Host && !peer.can_configure(state) {
                return Ok(error("forbidden", "settings access required"));
            }
            let text = text.trim();
            if !turn_id.strip_prefix("remark-").is_some_and(|value| {
                value.len() == 32 && value.bytes().all(|n| n.is_ascii_hexdigit())
            }) || text.is_empty()
                || text.chars().count() > 240
            {
                return Ok(error("bad_message", "invalid screen remark"));
            }
            ServerMessage::TurnStatus {
                turn: engine.append_remark(&turn_id, &peer.name, text).await?,
            }
        }
        ClientMessage::ConversationDelete { id } => {
            inbox::delete_conversation(state, &id).await?;
            ServerMessage::Ok
        }
        ClientMessage::TurnStart {
            turn_id,
            conversation_id,
            text,
        } => ServerMessage::TurnStatus {
            turn: engine
                .start_turn(
                    &NewTurn {
                        turn_id: &turn_id,
                        conversation_id: &conversation_id,
                        text: text.trim(),
                        device: &peer.name,
                    },
                    peer.origin(),
                )
                .await?,
        },
        ClientMessage::OmniStart {
            turn_id,
            conversation_id,
            text,
            audio,
            image,
            speak,
        } => {
            if !valid_omni_id(&turn_id)
                || !valid_omni_id(&conversation_id)
                || text.len() > MAX_MESSAGE_BYTES
            {
                return Ok(error("bad_message", "Omni 訊息或識別碼格式錯誤。"));
            }
            let input = OmniInput {
                audio,
                image,
                speak,
            };
            if let Err(message) = omni::validate(&input) {
                return Ok(error("bad_message", message));
            }
            let new = NewTurn {
                turn_id: &turn_id,
                conversation_id: &conversation_id,
                text: text.trim(),
                device: &peer.name,
            };
            ServerMessage::TurnStatus {
                turn: engine
                    .start_omni_turn(&new, peer.device_id.as_deref(), input)
                    .await?,
            }
        }
        ClientMessage::TurnCancel { turn_id } => {
            engine.cancel_turn(&turn_id).await?;
            ServerMessage::Ok
        }
        ClientMessage::TurnRetry { turn_id, retry_of } => ServerMessage::TurnStatus {
            turn: engine
                .retry_turn(&turn_id, &retry_of, &peer.name, peer.origin())
                .await?,
        },
        ClientMessage::TurnTrace { turn_id } => ServerMessage::TurnTrace {
            steps: engine.store().trace(&turn_id).await?,
            turn_id,
        },
        ClientMessage::TurnApprove {
            turn_id,
            call_id,
            allow,
            lasting,
            picture,
        } => {
            if lasting && peer.origin() != Origin::Host {
                return Ok(error("forbidden", "only the host's own app may say that"));
            }
            if allow
                && peer.origin() != Origin::Host
                && !peer.can_configure(state)
                && engine.pending_extra_tool(&turn_id, &call_id).await
            {
                return Ok(error("forbidden", "外部工具須由主機或管理裝置確認"));
            }
            let Ok(picture) = picture.map(|picture| STANDARD.decode(picture)).transpose() else {
                return Ok(error("bad_message", "not a picture"));
            };
            let reply = Reply {
                allow,
                lasting,
                device: peer.name.clone(),
                picture,
            };
            engine.answer_tool(&turn_id, &call_id, reply).await;
            ServerMessage::Ok
        }
        ClientMessage::TrustEnd { conversation_id } => {
            engine.end_trust(&conversation_id).await;
            ServerMessage::Ok
        }
        ClientMessage::MemoryList => match engine.memories() {
            Some(memories) => {
                let (items, exchanges) = memories.list().await?;
                ServerMessage::MemoryList {
                    items,
                    exchanges: u32::try_from(exchanges).unwrap_or(u32::MAX),
                    source: memories.source(),
                    changes: engine.store().dream_changes(MAX_CHANGES).await?,
                    can_dream: engine.can_dream(),
                }
            }
            None => ServerMessage::MemoryList {
                items: Vec::new(),
                exchanges: 0,
                source: String::new(),
                changes: Vec::new(),
                can_dream: false,
            },
        },
        ClientMessage::MemoryRemove { id } => {
            if let Some(memories) = engine.memories() {
                memories.forget(&id).await?;
            }
            ServerMessage::Ok
        }
        ClientMessage::DreamStart
            if peer.origin() != Origin::Host && !peer.can_configure(state) =>
        {
            error("forbidden", "only the host's own app may ask for that")
        }
        ClientMessage::DreamStart if !engine.can_dream() => {
            error("no_dreams", "this host does not dream")
        }
        // Takes minutes, so the answer is an event that everybody gets.
        ClientMessage::DreamStart => {
            let engine = engine.clone();
            let busy = match state.admit(false) {
                Ok(busy) => busy,
                Err(message) => return Ok(error("busy", message)),
            };
            tokio::spawn(async move {
                let _busy = busy;
                match engine.dream().await {
                    // The one that is going on is news soon enough.
                    Ok(_) | Err(DreamError::Already) => {}
                    Err(problem) => {
                        tracing::warn!(%problem, "could not dream when asked to");
                        engine.dream_failed();
                    }
                }
            });
            ServerMessage::Ok
        }
        ClientMessage::DreamUndo { change_id } => {
            engine.undo_dream_change(&change_id).await?;
            ServerMessage::Ok
        }
        // The connection itself takes note of these.
        ClientMessage::ActivityWatch { .. } | ClientMessage::ScreenOffer => ServerMessage::Ok,
        // Answered separately because it waits for the model service.
        ClientMessage::StatusGet
        | ClientMessage::OmniAudio { .. }
        | ClientMessage::OmniJapanese { .. }
        | ClientMessage::SpeechGet { .. }
        | ClientMessage::SpeechTranslate { .. }
        | ClientMessage::PictureGet { .. }
        | ClientMessage::FileAdd { .. }
        | ClientMessage::TranscriptGet { .. } => ServerMessage::Ok,
        ClientMessage::DeviceAdd { name } => match clean_name(&name) {
            Some(name) => {
                let (device, token) = engine.store().add_device(&name).await?;
                ServerMessage::DeviceAdded { device, token }
            }
            None => error("bad_message", "the device needs a name"),
        },
        ClientMessage::DeviceList => {
            let mut items = engine.store().devices().await?;
            let online = state.online();
            for device in &mut items {
                device.online = online.contains_key(&device.id);
            }
            ServerMessage::DeviceList { items }
        }
        ClientMessage::DeviceRevoke { id } => {
            if peer.device_id.as_ref() == Some(&id) {
                return Ok(error("forbidden", "請在伺服器上撤銷管理裝置"));
            }
            engine.store().revoke_device(&id).await?;
            ServerMessage::Ok
        }
    })
}

fn valid_omni_id(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= MAX_OMNI_ID_BYTES && !id.chars().any(char::is_control)
}

async fn omni_speech(state: &HostState, peer: &Peer, message: ClientMessage) -> ServerMessage {
    let Ok(_permit) = state.speaking.try_acquire() else {
        return error("busy", "主機正在處理其他語音。");
    };
    let device = peer.device_id.as_deref();
    let result = match &message {
        ClientMessage::OmniAudio { turn_id } => {
            if !valid_omni_id(turn_id) || !state.engine.can_play_omni(turn_id, device).await {
                return error("forbidden", "只能取得這台裝置已完成的 Omni 回覆語音。");
            }
            omni::audio(turn_id).await
        }
        ClientMessage::OmniJapanese { text } => {
            if text.trim().is_empty() || text.chars().count() > MAX_SPEECH_CHARS {
                return error("bad_message", "expected a short sentence");
            }
            omni::japanese(text.trim()).await
        }
        _ => return error("bad_message", "expected an Omni speech request"),
    };
    match result {
        Ok(bytes) => {
            if let ClientMessage::OmniAudio { turn_id } = &message
                && !state.engine.can_play_omni(turn_id, device).await
            {
                return error("forbidden", "這筆回覆已無法取得。");
            }
            ServerMessage::Speech {
                audio: STANDARD.encode(bytes),
                media_type: "audio/wav".into(),
            }
        }
        Err(omni::AudioError::Expired) => error("omni_audio_missing", "回覆語音已過期或不存在。"),
        Err(omni::AudioError::Invalid) => {
            error("speech_failed", "主機回傳的 WAV 格式錯誤或超過 2 MiB。")
        }
        Err(omni::AudioError::Unavailable) => error("speech_failed", "本機語音服務無法使用。"),
    }
}

async fn speech(state: &HostState, text: &str) -> ServerMessage {
    let Some(speaker) = &state.speaker else {
        return error("no_voice", "this host has no voice");
    };
    if text.chars().count() > MAX_SPEECH_CHARS || text.trim().is_empty() {
        return error("bad_message", "expected a short sentence");
    }
    let Ok(_turn) = state.speaking.try_acquire() else {
        return error("busy", "still reading earlier sentences");
    };
    match timeout(SPEECH_TIMEOUT, speaker.speak(text.trim())).await {
        Ok(Ok(sound)) if (1..=MAX_SPEECH_BYTES).contains(&sound.audio.len()) => {
            ServerMessage::Speech {
                audio: STANDARD.encode(sound.audio),
                media_type: sound.media_type,
            }
        }
        // Provider errors may include request text or private service details.
        _ => error("speech_failed", "host speech unavailable"),
    }
}

async fn transcript(state: &HostState, audio: &str, media_type: String) -> ServerMessage {
    let Some(transcriber) = &state.transcriber else {
        return error("no_hearing", "this host cannot hear");
    };
    let Ok(_turn) = state.transcribing.try_acquire() else {
        return error("busy", "still writing down earlier recordings");
    };
    let audio = match STANDARD.decode(audio) {
        Ok(audio) if !audio.is_empty() => audio,
        _ => return error("bad_message", "not a recording"),
    };
    match transcriber
        .transcribe(Recording { audio, media_type })
        .await
    {
        Ok(text) => ServerMessage::Transcript { text },
        Err(problem) => {
            tracing::warn!(%problem, "could not hear");
            error("hearing_failed", "host dictation unavailable")
        }
    }
}

async fn status(state: &HostState) -> ServerMessage {
    let model = state.engine.model();
    let descriptor = model.descriptor();
    let model_state = match model.health().await {
        Ok(health) if health.model_available == Some(false) => ModelState::ModelMissing,
        Ok(_) => ModelState::Ready,
        Err(ModelError::Unauthorized) => ModelState::Unauthorized,
        Err(_) => ModelState::Unreachable,
    };
    // Asks the driver, which answers when it likes.
    let vram = tokio::task::spawn_blocking(loki_helpers::vram).await;
    ServerMessage::Status {
        status: HostStatus {
            host_name: state.host_name.clone(),
            version: env!("CARGO_PKG_VERSION").into(),
            model_slot: descriptor.kind,
            model: descriptor.model,
            model_state,
            context_tokens: descriptor.context_tokens,
            can_speak: state.speaker.is_some(),
            can_hear: state.transcriber.is_some(),
            vram: vram.ok().flatten().map(|vram| Vram {
                card: vram.card,
                used_mb: vram.used_mb,
                total_mb: vram.total_mb,
            }),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authenticated_omni_envelope_has_room_for_both_media() {
        let message = ClientMessage::OmniStart {
            turn_id: "t".into(),
            conversation_id: "c".into(),
            text: "🎙️ 語音訊息".into(),
            audio: Some(STANDARD.encode(vec![0; 44 + 60 * 16_000 * 2])),
            image: Some(STANDARD.encode(vec![0; 2 * 1024 * 1024])),
            speak: true,
        };
        assert!(!passive(&message));
        let envelope = ClientEnvelope {
            v: PROTOCOL_VERSION,
            request_id: Some("r".into()),
            message,
        };
        let len = serde_json::to_vec(&envelope).unwrap().len();
        assert!(len > MAX_MESSAGE_BYTES && len <= MAX_OMNI_MESSAGE_BYTES);
    }

    #[test]
    fn subscriptions_and_polls_do_not_count_as_user_requests() {
        let form = |action: &str| ClientMessage::SettingsForm {
            action: action.into(),
            value: serde_json::Value::Null,
        };
        assert!(passive(&ClientMessage::StatusGet));
        assert!(passive(&ClientMessage::ActivityWatch { actions: vec![] }));
        assert!(passive(&ClientMessage::ScreenOffer));
        assert!(passive(&form("helper")));
        for message in [
            ClientMessage::ConversationCreate,
            ClientMessage::DreamStart,
            ClientMessage::SpeechGet {
                text: "朗讀".into(),
            },
            ClientMessage::SpeechTranslate {
                text: "朗讀".into(),
            },
            ClientMessage::TranscriptGet {
                audio: String::new(),
                media_type: String::new(),
            },
            form("install"),
            form("look"),
            form("save"),
        ] {
            assert!(!passive(&message));
        }
    }
}
