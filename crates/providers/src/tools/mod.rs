//! What Loki can do besides talking.

mod avatar;
mod clock;
mod command;
pub(crate) mod files;
mod memory;
pub(crate) mod web;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use loki_core::{
    Memories,
    slots::{Tool, ToolError, ToolSpec},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

pub use avatar::{AvatarStage, OnStage};
pub use command::{CommandsConfig, risk_of};
pub use web::is_public;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ToolsConfig {
    pub enabled: bool,
    /// Lets the model ask to read a web page. Every page needs a yes.
    pub web: bool,
    /// Folders the model may read without asking. None by default.
    pub folders: Vec<PathBuf>,
}

impl Default for ToolsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            web: true,
            folders: Vec::new(),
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
        tools.push(Arc::new(web::ReadWebPage::new()?));
    }
    if !config.folders.is_empty() {
        let folders = Arc::new(files::Folders::open(&config.folders)?);
        tools.push(Arc::new(files::ListFolder(Arc::clone(&folders))));
        tools.push(Arc::new(files::ReadFile(folders)));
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
