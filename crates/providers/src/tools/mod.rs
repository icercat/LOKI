//! What Loki can do besides talking.

mod avatar;
mod clock;
mod command;
pub(crate) mod files;
mod found;
mod memory;
mod screen;
mod search;
mod signs;
pub(crate) mod web;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use loki_core::{
    Memories,
    slots::{MAX_RESULT_CHARS, Searcher, Tool, ToolError, ToolSpec},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::Eyes;

pub use avatar::{AvatarStage, OnStage};
pub use command::{CommandsConfig, risk_of};
pub use files::GONE;
pub use screen::{Offered, Screens};
pub use signs::is_deceiving;
pub use web::is_public;

/// What a tool gives back of something long at once, with what it says about
/// the rest. Less than the engine lets through, so that nothing is cut there.
pub(crate) const PIECE_CHARS: usize = 5_500;
const _: () = assert!(PIECE_CHARS < MAX_RESULT_CHARS);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ToolsConfig {
    pub enabled: bool,
    /// Lets the model search the web and read pages. A page that no search
    /// found needs a yes.
    pub web: bool,
    /// Folders the model may read without asking. None by default.
    pub folders: Vec<PathBuf>,
    /// Lets the model ask to change files in these folders.
    pub write: bool,
}

impl Default for ToolsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            web: true,
            folders: Vec::new(),
            write: false,
        }
    }
}

/// What tools work with besides their own table.
pub struct Workshop<'a> {
    pub memories: Option<&'a Arc<Memories>>,
    pub stage: &'a Arc<AvatarStage>,
    pub commands: &'a CommandsConfig,
    /// Loki's own, which no command may start in.
    pub data_dir: &'a Path,
    /// Where files that users hand over are kept, a folder per conversation.
    pub inbox: &'a Path,
    /// `None` when Loki should not search the web.
    pub searcher: Option<Arc<dyn Searcher>>,
    /// Looks at pictures. `None` without a real model.
    pub eyes: Option<Arc<dyn Eyes>>,
    /// Whether some app could show the user's screen.
    pub screens: &'a Arc<Screens>,
    /// Names of the environment variables that hold Loki's keys.
    pub key_names: &'a [String],
}

pub fn build_tools(
    config: &ToolsConfig,
    workshop: &Workshop,
) -> Result<Vec<Arc<dyn Tool>>, String> {
    let Workshop {
        memories,
        stage,
        commands,
        ..
    } = workshop;
    if !config.enabled {
        return Ok(Vec::new());
    }
    let mut tools: Vec<Arc<dyn Tool>> = vec![
        Arc::new(clock::CurrentTime),
        Arc::new(avatar::PlayAction(Arc::clone(stage))),
    ];
    if let Some(memories) = memories {
        tools.push(Arc::new(memory::Remember(Arc::clone(memories))));
        tools.push(Arc::new(memory::Recall(Arc::clone(memories))));
        tools.push(Arc::new(memory::Forget(Arc::clone(memories))));
    }
    if config.web {
        let found = Arc::<found::Found>::default();
        let searcher = workshop.searcher.clone();
        tools.push(Arc::new(web::ReadWebPage::new(
            Arc::clone(&found),
            searcher.is_some(),
        )?));
        if let Some(searcher) = searcher {
            tools.push(Arc::new(search::WebSearch { searcher, found }));
        }
    }
    tools.extend(files::build(config, workshop)?);
    if let Some(eyes) = &workshop.eyes {
        tools.push(Arc::new(screen::LookAtScreen {
            screens: Arc::clone(workshop.screens),
            eyes: Arc::clone(eyes),
        }));
    }
    // A folder on a disk that is away must not keep Loki from starting.
    let present: Vec<PathBuf> = commands
        .folders
        .iter()
        .filter(|folder| folder.is_dir())
        .cloned()
        .collect();
    if commands.enabled && !present.is_empty() {
        tools.push(Arc::new(command::RunCommand::new(
            &present,
            workshop.data_dir,
            workshop.key_names,
        )?));
    }
    Ok(tools)
}

/// A spec whose parameters are all required text.
fn spec(name: &str, description: &str, parameters: &[(&str, &str)]) -> Option<ToolSpec> {
    let properties: serde_json::Map<_, _> = parameters
        .iter()
        .map(|(name, about)| {
            let property = json!({ "type": "string", "description": about });
            ((*name).to_owned(), property)
        })
        .collect();
    let required: Vec<_> = parameters.iter().map(|(name, _)| *name).collect();
    Some(ToolSpec {
        name: name.into(),
        description: description.into(),
        parameters: json!({
            "type": "object",
            "properties": properties,
            "required": required,
        }),
    })
}

fn parse<T: DeserializeOwned>(arguments: Value) -> Result<T, ToolError> {
    serde_json::from_value(arguments).map_err(|error| ToolError(error.to_string()))
}
