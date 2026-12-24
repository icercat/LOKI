use std::{path::PathBuf, sync::Arc};

use async_trait::async_trait;
use loki_core::slots::{ModelError, Tool, ToolError, ToolOutput, ToolSpec};
use serde::Deserialize;
use serde_json::Value;

use super::{folders::Places, off_thread, read::load, written_path};
use crate::{Eyes, pictures::for_a_model};

const MAX_BYTES: u64 = 40 * 1024 * 1024;
/// Enough to read the text on a screenshot.
const LONGEST: u32 = 1_920;
const WHOLE: &str = "Describe this picture, and read out the text in it.";

pub(super) struct LookAtPicture {
    pub places: Arc<Places>,
    pub eyes: Arc<dyn Eyes>,
}

#[derive(Deserialize)]
struct Asked {
    #[serde(deserialize_with = "written_path")]
    path: PathBuf,
    #[serde(default)]
    question: String,
}

fn explain(error: ModelError) -> ToolError {
    ToolError(match error {
        ModelError::Rejected { status, .. } => format!(
            "the chat model cannot look at this picture (HTTP {status}). Most likely it is one \
             that only reads text; tell the user"
        ),
        other => format!("could not look at the picture: {other}"),
    })
}

#[async_trait]
impl Tool for LookAtPicture {
    fn spec(&self) -> Option<ToolSpec> {
        if self.places.folders.all().is_empty() && !self.places.has_inbox() {
            return None;
        }
        super::super::spec(
            "look_at_picture",
            "Looks at a picture file in an open folder, or one the user attached, and answers a \
             question about it.",
            &[
                ("path", "The full path."),
                ("question", "What to find out."),
            ],
        )
    }

    async fn call(&self, arguments: Value) -> Result<ToolOutput, ToolError> {
        let Asked { path, question } = super::super::parse(arguments)?;
        let places = Arc::clone(&self.places);
        let picture = off_thread(move || {
            let (_, bytes) = load(&places.resolve(&path)?, MAX_BYTES)?;
            Ok(bytes)
        })
        .await?;
        let question = match question.trim() {
            "" => WHOLE,
            question => question,
        };
        seen(&*self.eyes, picture, question).await
    }
}

/// What the model says about a picture, whatever kind of file it is.
pub(in super::super) async fn seen(
    eyes: &dyn Eyes,
    picture: Vec<u8>,
    question: &str,
) -> Result<ToolOutput, ToolError> {
    let jpeg = off_thread(move || {
        for_a_model(&picture, LONGEST).map_err(|error| ToolError(error.to_string()))
    })
    .await?;
    let answer = eyes.look(&jpeg, question).await.map_err(explain)?;
    match answer.is_empty() {
        true => Err(ToolError(
            "the model gave no answer about the picture".into(),
        )),
        false => Ok(answer.into()),
    }
}
