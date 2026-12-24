//! Has the Codex program do one thing by itself, in a folder set aside for it.

use std::{fs::File, path::Path, process::Stdio};

use process_wrap::tokio::ChildWrapper;
use tokio::io::AsyncWriteExt;

use super::login::{CodexProgram, LoginError};

/// What it writes goes into its folder and nowhere else, whatever the user's
/// own settings for Codex allow.
const ARGUMENTS: &[&str] = &[
    "exec",
    "--skip-git-repo-check",
    "--color=never",
    "--sandbox=workspace-write",
    "--config=sandbox_workspace_write.writable_roots=[]",
    "--config=sandbox_workspace_write.network_access=false",
    "--config=sandbox_workspace_write.exclude_slash_tmp=true",
    "--config=sandbox_workspace_write.exclude_tmpdir_env_var=true",
    // The task comes through stdin, so no shell ever sees it.
    "-",
];

/// Dropping a child ends only the program itself; its helpers go with this.
struct Running(Box<dyn ChildWrapper>);

impl Drop for Running {
    fn drop(&mut self) {
        // It fails when everything has ended already.
        let _ = self.0.start_kill();
    }
}

impl CodexProgram {
    /// Runs `task` in `folder` and tells whether Codex was content with it.
    /// What it reports goes into `log`. Dropping the future ends the program
    /// with everything it started.
    pub async fn run(&self, folder: &Path, task: &str, log: File) -> Result<bool, LoginError> {
        let failed = |error: std::io::Error| LoginError::Failed(error.to_string());
        let mut command = self.command()?;
        command
            .command_mut()
            .args(ARGUMENTS)
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(log);
        let mut child = Running(command.spawn().map_err(failed)?);
        if let Some(mut to) = child.0.stdin().take() {
            // If it ended without listening, how it ended says more.
            let _ = to.write_all(task.as_bytes()).await;
        }
        let status = child.0.wait().await.map_err(failed)?;
        Ok(status.success())
    }
}
