//! Borrows the login of the Codex program. Codex is asked for a token every
//! time: it looks after the login and renews it, and Loki keeps nothing.

use std::{
    path::PathBuf,
    process::Stdio,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use process_wrap::tokio::{ChildWrapper, CommandWrap, KillOnDrop};
use serde_json::{Value, json};
use thiserror::Error;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{ChildStdin, ChildStdout, Command},
    sync::Mutex,
};

const PATIENCE: Duration = Duration::from_secs(20);
/// For a person to sign in, perhaps with a second device at hand.
const SIGN_IN_PATIENCE: Duration = Duration::from_secs(600);
/// The only place that a sign-in page may be at.
const SIGN_IN_PAGES: &str = "https://auth.openai.com/";
/// A token is not used in the last minutes of its life.
const MARGIN: Duration = Duration::from_secs(300);
/// Where the account stands in a token.
const CLAIMS: &str = "https://api.openai.com/auth";

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum LoginError {
    #[error("the codex program was not found")]
    NoProgram,
    #[error("codex is not signed in with ChatGPT")]
    SignedOut,
    #[error("codex gave no login: {0}")]
    Failed(String),
}

#[derive(Clone, PartialEq, Eq)]
pub struct Login {
    pub token: String,
    pub account: Option<String>,
    /// Seconds since 1970.
    expires: u64,
    /// The version of the program, which decides what models are offered.
    pub version: String,
}

impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Login").finish_non_exhaustive()
    }
}

impl Login {
    /// `None` when this is not a token of a ChatGPT login.
    pub fn new(token: String, version: String) -> Option<Self> {
        let claims = token.split('.').nth(1)?;
        let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims).ok()?).ok()?;
        let account = claims[CLAIMS]["chatgpt_account_id"].as_str();
        Some(Self {
            account: account.map(str::to_owned),
            expires: claims["exp"].as_u64()?,
            token,
            version,
        })
    }

    fn is_fresh(&self) -> bool {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        now + MARGIN < Duration::from_secs(self.expires)
    }
}

/// Where a login comes from.
#[async_trait]
pub trait LoginSource: Send + Sync {
    /// `renew` when the last token was refused.
    async fn login(&self, renew: bool) -> Result<Login, LoginError>;
}

/// Keeps a login in memory for as long as it is good.
pub struct KeptLogin {
    source: Arc<dyn LoginSource>,
    kept: Mutex<Option<Kept>>,
}

struct Kept {
    login: Login,
    /// As new as it gets. If the clock is wrong it looks old and still works.
    is_renewed: bool,
}

impl KeptLogin {
    pub fn new(source: Arc<dyn LoginSource>) -> Self {
        Self {
            source,
            kept: Mutex::default(),
        }
    }

    pub async fn get(&self) -> Result<Login, LoginError> {
        let mut kept = self.kept.lock().await;
        if let Some(kept) = kept.as_ref()
            && (kept.is_renewed || kept.login.is_fresh())
        {
            return Ok(kept.login.clone());
        }
        let mut login = self.source.login(false).await?;
        let is_renewed = !login.is_fresh();
        if is_renewed {
            login = self.source.login(true).await?;
        }
        Ok(kept.insert(Kept { login, is_renewed }).login.clone())
    }

    /// The user may have signed in as somebody else.
    pub async fn forget(&self) {
        *self.kept.lock().await = None;
    }

    /// After `refused` was turned down. Whoever comes second finds the new one.
    pub async fn renewed(&self, refused: &Login) -> Result<Login, LoginError> {
        let mut kept = self.kept.lock().await;
        if let Some(kept) = kept.as_ref().filter(|kept| kept.login != *refused) {
            return Ok(kept.login.clone());
        }
        *kept = None;
        let login = self.source.login(true).await?;
        let is_renewed = true;
        Ok(kept.insert(Kept { login, is_renewed }).login.clone())
    }
}

/// The program on this computer.
pub struct CodexProgram {
    /// Its path, or empty to look for it.
    pub path: String,
}

/// Apps that are not started from a terminal do not know these.
fn usual_folders() -> Vec<PathBuf> {
    let home = std::env::home_dir().unwrap_or_default();
    if cfg!(windows) {
        let known = |name: &str| std::env::var_os(name).map(PathBuf::from);
        return [
            known("APPDATA").map(|folder| folder.join("npm")),
            known("LOCALAPPDATA").map(|folder| folder.join("Programs/OpenAI/Codex/bin")),
            Some(home.join(".codex/bin")),
        ]
        .into_iter()
        .flatten()
        .collect();
    }
    ["/opt/homebrew/bin", "/usr/local/bin"]
        .map(PathBuf::from)
        .into_iter()
        .chain([".local/bin", ".codex/bin", ".npm-global/bin", ".bun/bin"].map(|at| home.join(at)))
        .collect()
}

/// The npm package has no `codex.exe`, only a script.
const NAMES: &[&str] = if cfg!(windows) {
    &["codex.exe", "codex.cmd"]
} else {
    &["codex"]
};

impl CodexProgram {
    pub fn find(&self) -> Option<PathBuf> {
        if !self.path.trim().is_empty() {
            return Some(PathBuf::from(self.path.trim())).filter(|path| path.is_file());
        }
        let known = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&known)
            .filter(|folder| folder.is_absolute())
            .chain(usual_folders())
            .flat_map(|folder| NAMES.iter().map(move |name| folder.join(name)))
            .find(|path| path.is_file())
    }

    /// Ready to run, without a window of its own. Ends with everything it
    /// started when it is dropped.
    pub fn command(&self) -> Result<CommandWrap, LoginError> {
        let path = self.find().ok_or(LoginError::NoProgram)?;
        let mut command = Command::new(&path);
        // Windows would run a "node" from the current folder before the real one.
        command.env("NoDefaultCurrentDirectoryInExePath", "1");
        // A script needs the program it is written for, which lies beside it.
        if let Some(folder) = path.parent() {
            command.current_dir(folder);
            let known = std::env::var_os("PATH").unwrap_or_default();
            let folders = std::env::split_paths(&known).chain([folder.to_owned()]);
            if let Ok(all) = std::env::join_paths(folders) {
                command.env("PATH", all);
            }
        }
        let mut wrap = CommandWrap::from(command);
        #[cfg(windows)]
        wrap.wrap(process_wrap::tokio::CreationFlags(0x0800_0000)) // CREATE_NO_WINDOW
            .wrap(process_wrap::tokio::JobObject);
        #[cfg(unix)]
        wrap.wrap(process_wrap::tokio::ProcessGroup::leader());
        wrap.wrap(KillOnDrop);
        Ok(wrap)
    }
}

impl CodexProgram {
    /// Has Codex sign in with ChatGPT. `open` shows the page to the user; the
    /// answer comes once they are through. Dropping the future gives up.
    pub async fn sign_in(&self, open: impl FnOnce(&str) + Send) -> Result<(), LoginError> {
        let signing_in = async {
            let mut line = Line::open(self)?;
            line.greet().await?;
            let started = line
                .ask(2, "account/login/start", json!({ "type": "chatgpt" }))
                .await?;
            let page = started["authUrl"]
                .as_str()
                .filter(|page| page.starts_with(SIGN_IN_PAGES))
                .ok_or_else(|| LoginError::Failed("it gave no page to sign in at".into()))?;
            open(page);
            let done = line
                .until(|message| message["method"] == "account/login/completed")
                .await?;
            if done["params"]["success"] == true {
                return Ok(());
            }
            let reason = done["params"]["error"].as_str().unwrap_or("not completed");
            Err(LoginError::Failed(reason.to_owned()))
        };
        tokio::time::timeout(SIGN_IN_PATIENCE, signing_in)
            .await
            .map_err(|_| LoginError::Failed("nobody signed in".into()))?
    }
}

/// One conversation with `codex app-server`, a line of JSON at a time.
struct Line {
    _child: Box<dyn ChildWrapper>,
    to: ChildStdin,
    from: tokio::io::Lines<BufReader<ChildStdout>>,
}

impl Line {
    fn open(program: &CodexProgram) -> Result<Self, LoginError> {
        let failed = |error: std::io::Error| LoginError::Failed(error.to_string());
        let mut command = program.command()?;
        command
            .command_mut()
            .arg("app-server")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command.spawn().map_err(failed)?;
        let closed = || LoginError::Failed("no way to talk to it".into());
        let to = child.stdin().take().ok_or_else(closed)?;
        let from = child.stdout().take().ok_or_else(closed)?;
        Ok(Self {
            _child: child,
            to,
            from: BufReader::new(from).lines(),
        })
    }

    async fn tell(&mut self, message: &Value) -> Result<(), LoginError> {
        self.to
            .write_all(format!("{message}\n").as_bytes())
            .await
            .map_err(|error| LoginError::Failed(error.to_string()))
    }

    async fn ask(&mut self, id: u32, method: &str, params: Value) -> Result<Value, LoginError> {
        self.tell(&json!({ "id": id, "method": method, "params": params }))
            .await?;
        let mut answer = self.until(|message| message["id"] == id).await?;
        match answer["error"]["message"].as_str() {
            Some(error) => Err(LoginError::Failed(error.to_owned())),
            None => Ok(answer["result"].take()),
        }
    }

    /// The next message of this kind. Others in between are of no interest.
    async fn until(&mut self, is_it: impl Fn(&Value) -> bool) -> Result<Value, LoginError> {
        while let Ok(Some(line)) = self.from.next_line().await {
            match serde_json::from_str::<Value>(&line) {
                Ok(message) if is_it(&message) => return Ok(message),
                _ => {}
            }
        }
        Err(LoginError::Failed("it closed without an answer".into()))
    }

    /// Says who is asking, and returns the version of the program.
    async fn greet(&mut self) -> Result<String, LoginError> {
        let client =
            json!({ "name": "loki", "title": "Loki", "version": env!("CARGO_PKG_VERSION") });
        let hello = self
            .ask(1, "initialize", json!({ "clientInfo": client }))
            .await?;
        self.tell(&json!({ "method": "initialized" })).await?;
        let version = hello["userAgent"].as_str().and_then(version_in);
        Ok(version.unwrap_or_default())
    }
}

/// `loki/0.174.0 (Mac OS …)` names the version of the program.
fn version_in(user_agent: &str) -> Option<String> {
    let version = user_agent
        .split_once('/')?
        .1
        .split([' ', '-', '('])
        .next()?;
    let is_version = version.split('.').count() == 3
        && version
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()));
    is_version.then(|| version.to_owned())
}

#[async_trait]
impl LoginSource for CodexProgram {
    async fn login(&self, renew: bool) -> Result<Login, LoginError> {
        let asking = async {
            let mut line = Line::open(self)?;
            let version = line.greet().await?;
            let question = json!({ "includeToken": true, "refreshToken": renew });
            let status = line.ask(2, "getAuthStatus", question).await?;
            let token = status["authToken"].as_str().ok_or(LoginError::SignedOut)?;
            // An API key is no token, and belongs to the paid service.
            Login::new(token.to_owned(), version).ok_or(LoginError::SignedOut)
        };
        tokio::time::timeout(PATIENCE, asking)
            .await
            .map_err(|_| LoginError::Failed("it did not answer in time".into()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_version_and_nothing_else() {
        assert_eq!(
            version_in("loki/0.174.0 (Mac OS 27.0.0; arm64) x (loki; 0.3.0)").as_deref(),
            Some("0.174.0")
        );
        for odd in ["", "loki", "loki/", "loki/1.2", "loki/a.b.c", "loki/1.2.&x"] {
            assert_eq!(version_in(odd), None, "{odd}");
        }
    }

    #[test]
    fn a_missing_program_is_told_apart() {
        let program = CodexProgram {
            path: "/nowhere/codex".into(),
        };
        assert_eq!(program.command().err(), Some(LoginError::NoProgram));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn asks_the_program_and_reads_past_its_notices() {
        use std::os::unix::fs::PermissionsExt;

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("codex");
        let claims = URL_SAFE_NO_PAD.encode(
            json!({ "exp": 4_000_000_000_u64, CLAIMS: { "chatgpt_account_id": "acc" } })
                .to_string(),
        );
        let script = format!(
            "#!/bin/sh\nread a\necho '{{\"method\":\"notice\"}}'\n\
             echo '{{\"id\":1,\"result\":{{\"userAgent\":\"loki/9.8.7 (x)\"}}}}'\nread b\nread c\n\
             echo '{{\"id\":2,\"result\":{{\"authMethod\":\"chatgpt\",\"authToken\":\"h.{claims}.s\"}}}}'\n"
        );
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let program = CodexProgram {
            path: path.display().to_string(),
        };
        let login = program.login(false).await.unwrap();
        assert_eq!(login.account.as_deref(), Some("acc"));
        assert_eq!(login.version, "9.8.7");
        assert!(login.is_fresh());
        assert!(!format!("{login:?}").contains(&claims));

        std::fs::write(
            &path,
            "#!/bin/sh\nread a\necho '{\"id\":1,\"result\":{}}'\nread b\nread c\n\
             echo '{\"id\":2,\"result\":{\"authMethod\":null,\"authToken\":null}}'\n",
        )
        .unwrap();
        assert_eq!(program.login(false).await, Err(LoginError::SignedOut));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn signs_in_only_at_the_page_of_openai() {
        use std::os::unix::fs::PermissionsExt;

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("codex");
        let program = CodexProgram {
            path: path.display().to_string(),
        };
        let mut shown = Vec::new();
        for (page, is_done) in [
            ("https://auth.openai.com/oauth/authorize?x=1", true),
            ("https://auth.openai.com/oauth/authorize?x=1", false),
            ("https://auth.openai.com.evil.example/", true),
        ] {
            std::fs::write(
                &path,
                format!(
                    "#!/bin/sh\nread a\necho '{{\"id\":1,\"result\":{{}}}}'\nread b\nread c\n\
                     echo '{{\"id\":2,\"result\":{{\"authUrl\":\"{page}\"}}}}'\n\
                     echo '{{\"method\":\"account/login/completed\",\"params\":{{\"success\":{is_done}}}}}'\n"
                ),
            )
            .unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            let mut seen = false;
            let answer = program.sign_in(|_| seen = true).await;
            shown.push((seen, answer.is_ok()));
        }
        assert_eq!(shown, [(true, true), (true, false), (false, false)]);
    }
}
