//! Finds and sends a picture that a reply shows.

use base64::{Engine as _, engine::general_purpose::STANDARD};
use loki_core::{StoreError, store::Store};
use loki_protocol::{ServerMessage, TraceStep};
use loki_providers::is_missing_from;

use crate::{
    host::HostState,
    socket::{describe, error},
};

/// How far back a reply can show the pictures of a page again.
const MAX_TURNS_BACK: usize = 20;

/// The steps of the turn that read the page with this picture: the turn that
/// shows it, or an earlier one of the same conversation.
async fn steps_with(
    store: &dyn Store,
    turn_id: &str,
    src: &str,
) -> Result<Vec<TraceStep>, StoreError> {
    let steps = store.trace(turn_id).await?;
    if !is_missing_from(&steps, src) {
        return Ok(steps);
    }
    let shown_in = store.turn(turn_id).await?;
    let turns = store.turns(&shown_in.conversation_id).await?;
    let earlier = turns
        .iter()
        .rev()
        .filter(|turn| turn.position < shown_in.position);
    for turn in earlier.take(MAX_TURNS_BACK) {
        let found = store.trace(&turn.id).await?;
        if !is_missing_from(&found, src) {
            return Ok(found);
        }
    }
    Ok(steps)
}

/// Answers `picture.get`.
pub(crate) async fn picture(
    state: &HostState,
    turn_id: &str,
    src: &str,
    large: bool,
) -> ServerMessage {
    let Ok(place) = state.pictures.place() else {
        return error("busy", "too many pictures at once");
    };
    let steps = match steps_with(state.engine.store(), turn_id, src).await {
        Ok(steps) => steps,
        Err(problem) => return describe(&problem.into()),
    };
    match state.pictures.get(&place, src, large, &steps).await {
        Ok(picture) => ServerMessage::Picture {
            media_type: picture.media_type.into(),
            data: STANDARD.encode(&picture.data),
            width: picture.width,
            height: picture.height,
        },
        Err(problem) => {
            tracing::debug!(%problem, "could not show a picture");
            // The same for all, so that nobody learns which files there are.
            error("no_picture", "this picture cannot be shown")
        }
    }
}

#[cfg(test)]
mod tests {
    use loki_core::store::NewTurn;
    use loki_protocol::{StepDetail, ToolOutcome, ToolRequest};
    use loki_stores::Sqlite;

    use super::*;

    const LISTED: &str = "web:777460dbe029";
    const PAGE: &str = "Cats\n\nPictures on this page, for the photos component:\n\
        web:777460dbe029 A cat https://example.com/cat.jpg";

    async fn say(store: &dyn Store, conversation_id: &str, turn_id: &str) {
        let new = NewTurn {
            turn_id,
            conversation_id,
            text: turn_id,
            device: "test",
        };
        store.accept_turn(&new).await.unwrap();
    }

    async fn read_page(store: &dyn Store, turn_id: &str) {
        let turn = store.turn(turn_id).await.unwrap();
        let call = ToolRequest {
            call_id: "c".into(),
            name: "read_web_page".into(),
            arguments: serde_json::Value::Null,
        };
        let asked = StepDetail::ToolRequested {
            call,
            needs_approval: true,
            change: None,
        };
        let answered = StepDetail::ToolFinished {
            call_id: "c".into(),
            outcome: ToolOutcome::Done,
            output: PAGE.into(),
        };
        for step in [asked, answered] {
            store.add_step(&turn, step).await.unwrap();
        }
    }

    #[tokio::test]
    async fn a_later_reply_can_show_a_picture_again() {
        let store = &Sqlite::in_memory().unwrap() as &dyn Store;
        let here = store.create_conversation().await.unwrap().id;
        for turn in ["before", "reads", "after"] {
            say(store, &here, turn).await;
        }
        read_page(store, "reads").await;
        let elsewhere = store.create_conversation().await.unwrap().id;
        say(store, &elsewhere, "elsewhere").await;

        for (turn, is_found) in [
            ("reads", true),
            ("after", true),
            ("before", false),
            ("elsewhere", false),
        ] {
            let steps = steps_with(store, turn, LISTED).await.unwrap();
            assert_eq!(!is_missing_from(&steps, LISTED), is_found, "{turn}");
        }
    }
}
