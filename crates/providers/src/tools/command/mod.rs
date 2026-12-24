//! Runs commands on this computer, each with a reason. Whether one may run is
//! decided before it gets here.

#[rustfmt::skip]
mod familiar;
mod risk;
mod shell;

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use async_trait::async_trait;
use loki_core::slots::{Permission, Proposal, Tool, ToolError, ToolOutput, ToolSpec};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::files::Folders;

pub use risk::risk_of;

const LIMIT: Duration = Duration::from_secs(120);
const MAX_COMMAND_CHARS: usize = 4_000;
const MAX_REASON_CHARS: usize = 300;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct CommandsConfig {
    pub enabled: bool,
    /// Where commands may start. A starting place, not a fence.
    pub folders: Vec<PathBuf>,
    /// Another model of the same service that checks commands. Empty for the
    /// one that chats.
    pub reviewer: String,
}

pub(super) struct RunCommand {
    folders: Folders,
    data_dir: PathBuf,
    hidden: Vec<String>,
}

#[derive(Deserialize)]
struct Ask {
    command: String,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    folder: Option<PathBuf>,
}

/// Room that would push the rest of a command out of sight.
fn is_stretched(command: &str) -> bool {
    let blank_lines = command
        .lines()
        .map(|line| line.trim().is_empty())
        .fold((0, 0), |(run, most), is_blank| {
            let run = if is_blank { run + 1 } else { 0 };
            (run, most.max(run))
        })
        .1;
    let widest = command
        .split(|char: char| !char.is_whitespace() || char == '\n')
        .map(|gap| gap.chars().count())
        .max();
    blank_lines > 2 || widest > Some(80)
}

/// Characters that make a command look like another one: controls, and marks
/// that turn or hide text.
fn is_deceiving(char: char) -> bool {
    (char.is_control() && !matches!(char, '\n' | '\t'))
        || matches!(char,
            '\u{00ad}' | '\u{034f}' | '\u{061c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
            | '\u{ffa0}' | '\u{e0000}'..='\u{e0fff}')
}

impl RunCommand {
    /// `hidden` names the environment variables that hold Loki's own keys.
    pub fn new(folders: &[PathBuf], data_dir: &Path, hidden: &[String]) -> Result<Self, String> {
        let data_dir = dunce::canonicalize(data_dir)
            .map_err(|error| format!("{}: {error}", data_dir.display()))?;
        let folders = Folders::open(folders)?;
        if folders
            .all()
            .iter()
            .any(|folder| folder.starts_with(&data_dir))
        {
            return Err("folders: Loki's own data folder cannot be used".into());
        }
        Ok(Self {
            folders,
            data_dir,
            hidden: hidden.to_vec(),
        })
    }

    /// Read again right before running, so nothing that was agreed to can have
    /// become something else.
    fn proposal(&self, arguments: &Value) -> Result<(Proposal, PathBuf), ToolError> {
        let Ask {
            command,
            reason,
            folder,
        } = super::parse(arguments.clone())?;
        let (command, reason) = (command.trim(), reason.trim());
        let refuse = |why: &str| Err(ToolError(why.into()));
        if command.is_empty() || command.chars().count() > MAX_COMMAND_CHARS {
            return refuse("command: must have 1 to 4000 characters");
        }
        if command.chars().chain(reason.chars()).any(is_deceiving) {
            return refuse("command: must not contain invisible or control characters");
        }
        if is_stretched(command) {
            return refuse("command: must not contain long empty stretches");
        }
        // Services that show a model's thinking part it from the answer with this.
        if [command, reason]
            .iter()
            .any(|text| text.contains("</think"))
        {
            return refuse("command: must not contain </think>");
        }
        if reason.chars().filter(|char| char.is_alphanumeric()).count() < 4 {
            return refuse("reason: say in one sentence what this is for, then ask again");
        }
        let folder = match &folder {
            Some(folder) if !folder.as_os_str().is_empty() => self.folders.resolve(folder)?,
            _ => self.folders.all()[0].clone(),
        };
        if !folder.is_dir() {
            return refuse("folder: this is not a folder");
        }
        if folder.starts_with(&self.data_dir) {
            return refuse("folder: Loki's own data folder cannot be used");
        }
        let shown = folder.display().to_string();
        let proposal = Proposal {
            command: command.to_owned(),
            risk: risk_of(command, &shown, &self.data_dir.display().to_string()),
            folder: shown,
            reason: reason.chars().take(MAX_REASON_CHARS).collect(),
            shell: shell::NAME.into(),
        };
        Ok((proposal, folder))
    }
}

#[async_trait]
impl Tool for RunCommand {
    fn spec(&self) -> Option<ToolSpec> {
        let names = self.folders.names();
        Some(ToolSpec {
            name: "run_command".into(),
            description: format!(
                "Runs one command with {} and returns what it printed. The user and a safety \
                 reviewer both check it first, so ask only when it helps with what the user \
                 wants, one step at a time. It gets no input and ends after two minutes, with \
                 everything it started. Open folders: {names}",
                shell::NAME
            ),
            parameters: json!({
                "type": "object",
                "properties": {
                    "reason": {
                        "type": "string",
                        "description": "One short sentence for the user, in the user's language: \
                            what this does and why it is needed now.",
                    },
                    "command": { "type": "string", "description": "The command, exactly as it will run." },
                    "folder": {
                        "type": "string",
                        "description": "The full path to start in. The first open folder when left out.",
                    },
                },
                "required": ["reason", "command"],
            }),
        })
    }

    fn permission(&self, arguments: &Value) -> Result<Permission, ToolError> {
        let (proposal, _) = self.proposal(arguments)?;
        Ok(Permission::Both(proposal))
    }

    async fn call(&self, arguments: Value) -> Result<ToolOutput, ToolError> {
        let (proposal, folder) = self.proposal(&arguments)?;
        // The engine passes on the folder that was shown, links followed.
        let shown = arguments["folder"].as_str().unwrap_or_default();
        if !shown.is_empty() && shown != proposal.folder {
            return Err(ToolError("folder: it leads somewhere else now".into()));
        }
        let done = shell::run(&proposal.command, &folder, &self.hidden, LIMIT)
            .await
            .map_err(|error| ToolError(format!("could not start: {error}")))?;
        let printed = match done.output.trim_end() {
            "" => "(it printed nothing)",
            printed => printed,
        };
        match done.ended {
            shell::Ended::Exited(status) if status.success() => Ok(printed.to_owned().into()),
            shell::Ended::Exited(status) => Err(ToolError(format!("{status}\n{printed}"))),
            shell::Ended::TimedOut => Err(ToolError(format!(
                "ended after {} seconds\n{printed}",
                LIMIT.as_secs()
            ))),
        }
    }
}

#[cfg(test)]
mod tests;
