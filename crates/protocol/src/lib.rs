//! Messages exchanged between a Loki host and its apps. Types only, no logic.
//!
//! TypeScript bindings are generated from here by `cargo test -p loki-protocol`.

mod message;
mod view;

pub use message::{ClientEnvelope, ClientMessage, ServerEnvelope, ServerMessage};
pub use view::{
    Conversation, Device, ErrorKind, HostStatus, Memory, ModelState, RecalledMemory, Stage,
    StepDetail, ToolOutcome, ToolRequest, TraceStep, TurnError, TurnStatus, TurnView, Usage,
};

pub const PROTOCOL_VERSION: u32 = 1;
