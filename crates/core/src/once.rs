//! One question to a model, outside any conversation.

use std::time::Duration;

use futures::StreamExt;

use crate::slots::{
    ModelError, ModelEvent, ModelMessage, ModelProvider, ModelRequest, Role, TimeoutPhase,
};

/// The whole answer, without the thinking that some services leave in it.
/// Dropping the future cancels the request.
pub(crate) async fn ask(
    model: &dyn ModelProvider,
    system: &str,
    question: String,
    limit: Duration,
) -> Result<String, ModelError> {
    let request = ModelRequest {
        messages: vec![
            ModelMessage::new(Role::System, system),
            ModelMessage::new(Role::User, question),
        ],
        tools: Vec::new(),
    };
    let read = async {
        let mut stream = model.stream_chat(request).await?;
        let mut answer = String::new();
        while let Some(event) = stream.next().await {
            match event? {
                ModelEvent::TextDelta(text) => answer.push_str(&text),
                ModelEvent::Completed { .. } => return Ok(answer),
                ModelEvent::ReasoningDelta(_)
                | ModelEvent::ToolCall(_)
                | ModelEvent::Original(_) => {}
            }
        }
        Err(ModelError::Interrupted {
            detail: "the stream ended before the answer was complete".into(),
        })
    };
    let answer = tokio::time::timeout(limit, read)
        .await
        .map_err(|_| ModelError::TimedOut {
            phase: TimeoutPhase::Idle,
        })??;
    // Only the first one ends the thinking; a later one is part of the answer.
    let said = answer
        .split_once("</think>")
        .map_or(answer.as_str(), |(_, said)| said);
    Ok(said.trim().to_owned())
}
