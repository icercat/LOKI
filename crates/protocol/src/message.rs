use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{
    Conversation, Device, DreamChange, DreamReport, HostStatus, Memory, TraceStep, TurnView,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ClientEnvelope {
    pub v: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub request_id: Option<String>,
    #[serde(flatten)]
    pub message: ClientMessage,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "type", content = "data")]
pub enum ClientMessage {
    /// Always the first message. The token travels here, never in the URL.
    #[serde(rename = "hello")]
    Hello { token: String, device_name: String },
    #[serde(rename = "conversation.list")]
    ConversationList,
    /// Returns a snapshot and subscribes this connection to live updates.
    #[serde(rename = "conversation.open")]
    ConversationOpen { id: String },
    #[serde(rename = "conversation.create")]
    ConversationCreate,
    /// An already spoken line, not a prompt. Its screenshot stays on the Client.
    #[serde(rename = "conversation.remark")]
    ConversationRemark { turn_id: String, text: String },
    #[serde(rename = "conversation.delete")]
    ConversationDelete { id: String },
    /// `turn_id` is chosen by the app, so sending twice is harmless.
    #[serde(rename = "turn.start")]
    TurnStart {
        turn_id: String,
        conversation_id: String,
        text: String,
    },
    #[serde(rename = "turn.cancel")]
    TurnCancel { turn_id: String },
    #[serde(rename = "turn.retry")]
    TurnRetry { turn_id: String, retry_of: String },
    #[serde(rename = "turn.trace")]
    TurnTrace { turn_id: String },
    /// Answers a tool request. Late answers do nothing.
    #[serde(rename = "turn.approve")]
    TurnApprove {
        turn_id: String,
        call_id: String,
        allow: bool,
        /// The yes also covers what follows for a while. Only the host's own app
        /// may say this, and only where the question offered it.
        #[serde(default)]
        lasting: bool,
        /// What the user agreed to show, when the question was about their
        /// screen: a JPEG in Base64. The host can only wait for it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        picture: Option<String>,
    },
    /// This connection can show the user's screen, when the user says yes. The
    /// model may ask to look as long as such a connection lasts.
    #[serde(rename = "screen.offer")]
    ScreenOffer,
    /// Takes back a yes that covers a while.
    #[serde(rename = "trust.end")]
    TrustEnd { conversation_id: String },
    #[serde(rename = "memory.list")]
    MemoryList,
    #[serde(rename = "memory.remove")]
    MemoryRemove { id: String },
    /// Goes through the latest conversations now instead of waiting for a quiet
    /// moment. Only for the host's own app.
    #[serde(rename = "dream.start")]
    DreamStart,
    /// Puts things back as they were before one change.
    #[serde(rename = "dream.undo")]
    DreamUndo { change_id: String },
    /// Sent by an avatar: follow every conversation, and offer the model these
    /// extra actions while this connection lasts.
    #[serde(rename = "activity.watch")]
    ActivityWatch { actions: Vec<String> },
    /// Reads a sentence or two aloud. Asked for piece by piece while a reply
    /// is still being written.
    #[serde(rename = "speech.get")]
    SpeechGet { text: String },
    /// Asks what was said in a short recording.
    #[serde(rename = "transcript.get")]
    TranscriptGet {
        /// Base64.
        audio: String,
        media_type: String,
    },
    /// Hands over a file for the model to read. The answer says where it lies;
    /// a message names it in a last line of its own, `@` and the path.
    #[serde(rename = "file.add")]
    FileAdd {
        conversation_id: String,
        name: String,
        /// Base64, at most 1 MB of the file at a time.
        data: String,
        /// Where the earlier parts went, to add another one to them.
        #[serde(default)]
        path: Option<String>,
    },
    /// Asks for a picture that a component in the reply of this turn names.
    #[serde(rename = "picture.get")]
    PictureGet {
        turn_id: String,
        /// `web:` and an id from a page that was read, or the path of a file.
        src: String,
        /// Up to 2000 pixels instead of 720 on the long side.
        #[serde(default)]
        large: bool,
    },
    #[serde(rename = "status.get")]
    StatusGet,
    #[serde(rename = "settings.get")]
    SettingsGet { section: String },
    #[serde(rename = "settings.set")]
    SettingsSet {
        section: String,
        previous: String,
        text: String,
    },
    #[serde(rename = "settings.restart")]
    SettingsRestart,
    #[serde(rename = "settings.form")]
    SettingsForm {
        action: String,
        #[ts(type = "unknown")]
        value: serde_json::Value,
    },
    #[serde(rename = "device.add")]
    DeviceAdd { name: String },
    #[serde(rename = "device.list")]
    DeviceList,
    #[serde(rename = "device.revoke")]
    DeviceRevoke { id: String },
    #[serde(rename = "speech.translate")]
    SpeechTranslate { text: String },
    #[serde(rename = "omni.start")]
    OmniStart {
        turn_id: String,
        conversation_id: String,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        audio: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        image: Option<String>,
        speak: bool,
    },
    #[serde(rename = "omni.audio")]
    OmniAudio { turn_id: String },
    #[serde(rename = "omni.japanese")]
    OmniJapanese { text: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ServerEnvelope {
    pub v: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub request_id: Option<String>,
    #[serde(flatten)]
    pub message: ServerMessage,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "type", content = "data")]
pub enum ServerMessage {
    #[serde(rename = "welcome")]
    Welcome {
        host_name: String,
        device_name: String,
        /// True for the app that runs this host; only it may manage devices.
        owner: bool,
        #[serde(default)]
        can_configure: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        device_id: Option<String>,
    },
    #[serde(rename = "settings.value")]
    SettingsValue { section: String, text: String },
    #[serde(rename = "settings.form")]
    SettingsForm {
        #[ts(type = "unknown")]
        value: serde_json::Value,
    },
    #[serde(rename = "conversation.list")]
    ConversationList { items: Vec<Conversation> },
    #[serde(rename = "conversation.snapshot")]
    ConversationSnapshot {
        conversation: Conversation,
        turns: Vec<TurnView>,
        /// How much longer commands run here without asking. Counted from now,
        /// because clocks on two computers need not agree.
        #[ts(type = "number | null")]
        trusted_ms: Option<i64>,
        /// The same for changes to files.
        #[serde(default)]
        #[ts(type = "number | null")]
        files_ms: Option<i64>,
    },
    #[serde(rename = "trust.changed")]
    TrustChanged {
        conversation_id: String,
        #[ts(type = "number | null")]
        trusted_ms: Option<i64>,
        #[serde(default)]
        #[ts(type = "number | null")]
        files_ms: Option<i64>,
    },
    #[serde(rename = "conversation.changed")]
    ConversationChanged { conversation: Conversation },
    #[serde(rename = "conversation.removed")]
    ConversationRemoved { id: String },
    #[serde(rename = "turn.status")]
    TurnStatus { turn: TurnView },
    /// `offset` counts UTF-16 units, matching `String.length` in the app.
    #[serde(rename = "turn.delta")]
    TurnDelta {
        turn_id: String,
        conversation_id: String,
        offset: u32,
        text: String,
    },
    #[serde(rename = "turn.step")]
    TurnStep {
        conversation_id: String,
        step: TraceStep,
    },
    #[serde(rename = "turn.trace")]
    TurnTrace {
        turn_id: String,
        steps: Vec<TraceStep>,
    },
    #[serde(rename = "memory.list")]
    MemoryList {
        items: Vec<Memory>,
        /// How many past exchanges can be recalled.
        exchanges: u32,
        source: String,
        /// What dreaming did, newest first, as far as it can still be undone.
        changes: Vec<DreamChange>,
        can_dream: bool,
    },
    /// Loki went through the latest conversations while nobody was talking.
    /// Without a report, one that was asked for came to nothing.
    #[serde(rename = "dreamt")]
    Dreamt { report: Option<DreamReport> },
    #[serde(rename = "speech")]
    Speech {
        /// Base64.
        audio: String,
        media_type: String,
    },
    /// Empty when nothing was said.
    #[serde(rename = "transcript")]
    Transcript { text: String },
    #[serde(rename = "file.added")]
    FileAdded { path: String },
    #[serde(rename = "picture")]
    Picture {
        media_type: String,
        /// Base64.
        data: String,
        width: u32,
        height: u32,
    },
    #[serde(rename = "avatar.play")]
    AvatarPlay { action: String },
    #[serde(rename = "status")]
    Status { status: HostStatus },
    #[serde(rename = "device.list")]
    DeviceList { items: Vec<Device> },
    /// The only time the token is ever shown.
    #[serde(rename = "device.added")]
    DeviceAdded { device: Device, token: String },
    #[serde(rename = "ok")]
    Ok,
    /// Updates were lost; the app must open its conversation again.
    #[serde(rename = "resync")]
    Resync,
    #[serde(rename = "error")]
    Error { code: String, message: String },
    #[serde(rename = "speech.translated")]
    SpeechTranslated { text: String },
    #[serde(rename = "avatar.tool_finished")]
    AvatarToolFinished { turn_id: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_message_uses_the_documented_shape() {
        let json = r#"{"v":1,"request_id":"r1","type":"turn.start",
            "data":{"turn_id":"t","conversation_id":"c","text":"hi"}}"#;
        let parsed: ClientEnvelope = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.request_id.as_deref(), Some("r1"));
        assert_eq!(
            parsed.message,
            ClientMessage::TurnStart {
                turn_id: "t".into(),
                conversation_id: "c".into(),
                text: "hi".into()
            }
        );
    }

    #[test]
    fn omni_messages_round_trip_without_inventing_media() {
        for json in [
            r#"{"type":"omni.start","data":{"turn_id":"t","conversation_id":"c","text":"🎙️ 語音訊息","audio":"YQ==","speak":true}}"#,
            r#"{"type":"omni.start","data":{"turn_id":"t","conversation_id":"c","text":"hi","image":"Yg==","speak":false}}"#,
            r#"{"type":"omni.audio","data":{"turn_id":"t"}}"#,
            r#"{"type":"omni.japanese","data":{"text":"こんにちは"}}"#,
        ] {
            let message: ClientMessage = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_string(&message).unwrap(), json);
        }
    }

    #[test]
    fn messages_without_data_round_trip() {
        let parsed: ClientEnvelope =
            serde_json::from_str(r#"{"v":1,"type":"status.get"}"#).unwrap();
        assert_eq!(parsed.message, ClientMessage::StatusGet);
        let out = serde_json::to_string(&ServerEnvelope {
            v: 1,
            request_id: None,
            message: ServerMessage::Ok,
        })
        .unwrap();
        assert_eq!(out, r#"{"v":1,"type":"ok"}"#);
    }
}
