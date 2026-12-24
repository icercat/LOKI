use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use async_trait::async_trait;
use loki_core::slots::{Permission, Tool, ToolError, ToolOutput, ToolSpec};
use serde::Deserialize;
use serde_json::Value;

use super::files::seen;
use crate::Eyes;

const WHOLE: &str = "This is the user's screen. Describe what is on it, and read out the text \
                     that matters.";

/// How many apps could show a screen right now.
#[derive(Default)]
pub struct Screens(AtomicUsize);

/// One of them. It counts until this is dropped.
pub struct Offered(Arc<Screens>);

impl Screens {
    pub fn offer(self: &Arc<Self>) -> Offered {
        self.0.fetch_add(1, Ordering::Relaxed);
        Offered(Arc::clone(self))
    }

    fn is_any(&self) -> bool {
        self.0.load(Ordering::Relaxed) > 0
    }
}

impl Drop for Offered {
    fn drop(&mut self) {
        self.0.0.fetch_sub(1, Ordering::Relaxed);
    }
}

pub(super) struct LookAtScreen {
    pub screens: Arc<Screens>,
    pub eyes: Arc<dyn Eyes>,
}

#[derive(Deserialize)]
struct Asked {
    #[serde(default)]
    question: String,
}

#[async_trait]
impl Tool for LookAtScreen {
    fn spec(&self) -> Option<ToolSpec> {
        if !self.screens.is_any() {
            return None;
        }
        super::spec(
            "look_at_screen",
            "Takes a screenshot of the user's screen and answers a question about it. Use it when \
             the user speaks of something they have in front of them, or asks you to look. They \
             see the picture first and say yes each time. Your own windows are not in it.",
            &[(
                "question",
                "What to find out, in the user's language. They read this before they say yes.",
            )],
        )
    }

    fn permission(&self, _: &Value) -> Result<Permission, ToolError> {
        Ok(Permission::Screen)
    }

    async fn call(&self, _: Value) -> Result<ToolOutput, ToolError> {
        Err(ToolError("there is no picture of the screen".into()))
    }

    async fn look(&self, arguments: Value, picture: Vec<u8>) -> Result<ToolOutput, ToolError> {
        let Asked { question } = super::parse(arguments)?;
        let question = match question.trim() {
            "" => WHOLE.to_owned(),
            question => format!("This is the user's screen. {question}"),
        };
        seen(&*self.eyes, picture, &question).await
    }
}
