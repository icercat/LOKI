//! ChatGPT's own service for Codex, paid for by the user's ChatGPT plan instead
//! of an API key. It is not a documented interface and may change any day.
//! Loki borrows the login of the Codex program and says that it is Loki.

mod errand;
mod login;
mod wire;

use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex, PoisonError},
    time::Duration,
};

use async_trait::async_trait;
use futures::StreamExt;
use loki_core::slots::{
    Glimpse, HearError, ModelDescriptor, ModelError, ModelEvent, ModelHealth, ModelProvider,
    ModelRequest, ModelStream, Onlooker, Recording, TimeoutPhase, Transcriber, WireRequest,
};
use reqwest::{Client, RequestBuilder, Response, StatusCode, multipart::Form, redirect::Policy};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub use login::{CodexProgram, KeptLogin, Login, LoginError, LoginSource};

use crate::{
    events::decode,
    hearing::{Script, recording_part},
    onlook::{Ask, Eyes, picture_address, question, report, rules, without_thinking},
    openai::{checked, describe, sending_failed},
};

const BACKEND: &str = "https://chatgpt.com/backend-api";
const USER_AGENT: &str = concat!("loki/", env!("CARGO_PKG_VERSION"));
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const LIST_TIMEOUT: Duration = Duration::from_secs(15);
const FIRST_TOKEN: Duration = Duration::from_secs(180);
/// Longer than elsewhere: it thinks without a sign of life.
const IDLE: Duration = Duration::from_secs(120);
const GLANCE_TIMEOUT: Duration = Duration::from_secs(120);
const HEARING_TIMEOUT: Duration = Duration::from_secs(60);
/// Kept free when the prompt is built. The service takes no limit itself.
pub(crate) const OUTPUT_TOKENS: u32 = 8_192;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CodexConfig {
    pub model: String,
    /// What a conversation may take up. The models can take more, but every
    /// token counts against the plan.
    #[serde(default = "default_context")]
    pub context_tokens: u32,
    #[serde(default = "default_effort")]
    pub reasoning_effort: String,
    /// Where the Codex program is, when it is not found by itself.
    #[serde(default)]
    pub program: String,
}

pub(crate) fn default_context() -> u32 {
    65_536
}
fn default_effort() -> String {
    "low".into()
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CodexHearingConfig {
    pub program: String,
}

fn no_login(error: LoginError) -> ModelError {
    match error {
        LoginError::SignedOut => ModelError::Unauthorized,
        other => ModelError::Unreachable {
            detail: other.to_string(),
        },
    }
}

/// The service and the login for it.
pub struct Backend {
    client: Client,
    address: String,
    login: Arc<KeptLogin>,
}

/// One login for every use of the same program, or each would start it again.
fn shared_login(program: &str) -> Arc<KeptLogin> {
    static LOGINS: LazyLock<Mutex<HashMap<String, Arc<KeptLogin>>>> = LazyLock::new(Mutex::default);
    let mut logins = LOGINS.lock().unwrap_or_else(PoisonError::into_inner);
    let login = logins
        .entry(program.trim().to_owned())
        .or_insert_with_key(|path| {
            let source = CodexProgram { path: path.clone() };
            Arc::new(KeptLogin::new(Arc::new(source)))
        });
    Arc::clone(login)
}

impl Backend {
    pub fn new(program: &str) -> Result<Self, String> {
        Self::with(BACKEND, shared_login(program))
    }

    /// For tests. The address is no setting, or a login could be sent anywhere.
    pub fn at(address: &str, source: Arc<dyn LoginSource>) -> Result<Self, String> {
        Self::with(address, Arc::new(KeptLogin::new(source)))
    }

    fn with(address: &str, login: Arc<KeptLogin>) -> Result<Self, String> {
        let client = Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .redirect(Policy::none())
            .user_agent(USER_AGENT)
            .build()
            .map_err(|error| error.to_string())?;
        Ok(Self {
            client,
            address: address.to_owned(),
            login,
        })
    }

    async fn send_as(
        &self,
        login: &Login,
        request: RequestBuilder,
    ) -> Result<Response, ModelError> {
        let request = request
            .bearer_auth(&login.token)
            .header("originator", "loki");
        let request = match &login.account {
            Some(account) => request.header("ChatGPT-Account-ID", account),
            None => request,
        };
        request.send().await.map_err(|error| sending_failed(&error))
    }

    /// Sends it, and once more with a new token when the first one was refused.
    async fn send(
        &self,
        request: impl Fn(&Client) -> Result<RequestBuilder, ModelError>,
    ) -> Result<Response, ModelError> {
        let login = self.login.get().await.map_err(no_login)?;
        let mut response = self.send_as(&login, request(&self.client)?).await?;
        if response.status() == StatusCode::UNAUTHORIZED {
            let login = self.login.renewed(&login).await.map_err(no_login)?;
            response = self.send_as(&login, request(&self.client)?).await?;
        }
        if response.status() == StatusCode::TOO_MANY_REQUESTS {
            let body: Value = response.json().await.unwrap_or_default();
            return Err(ModelError::RateLimited {
                retry_after: body["error"]["resets_in_seconds"]
                    .as_u64()
                    .map(Duration::from_secs),
            });
        }
        // The login is fine, so signing in again would not help.
        if response.status() == StatusCode::FORBIDDEN {
            return Err(ModelError::Rejected {
                status: StatusCode::FORBIDDEN.as_u16(),
                body: response.text().await.unwrap_or_default(),
            });
        }
        checked(response).await
    }

    async fn stream(&self, body: &Value) -> Result<ModelStream, ModelError> {
        let endpoint = format!("{}/codex/responses", self.address);
        let sending = self.send(|client| {
            Ok(client
                .post(&endpoint)
                .header("Accept", "text/event-stream")
                .json(body))
        });
        let response = tokio::time::timeout(FIRST_TOKEN, sending)
            .await
            .map_err(|_| ModelError::TimedOut {
                phase: TimeoutPhase::FirstToken,
            })??;
        let answer = wire::Answer;
        Ok(decode(response.bytes_stream(), answer, FIRST_TOKEN, IDLE).boxed())
    }

    /// Asks the program anew: this is for a screen where the login may change.
    pub async fn state(&self) -> CodexState {
        self.login.forget().await;
        match self.login.get().await {
            Err(LoginError::NoProgram) => return CodexState::NoProgram,
            Err(LoginError::SignedOut) => return CodexState::SignedOut,
            Err(LoginError::Failed(detail)) => return CodexState::Failed { detail },
            Ok(_) => {}
        }
        match self.models().await {
            Ok(models) => CodexState::Ready { models },
            Err(ModelError::Unauthorized) => CodexState::SignedOut,
            Err(error) => CodexState::Failed {
                detail: error.to_string(),
            },
        }
    }

    /// The models that this plan offers, the best first.
    pub async fn models(&self) -> Result<Vec<String>, ModelError> {
        let login = self.login.get().await.map_err(no_login)?;
        let endpoint = format!("{}/codex/models", self.address);
        let response = self
            .send(|client| {
                Ok(client
                    .get(&endpoint)
                    .query(&[("client_version", &login.version)])
                    .timeout(LIST_TIMEOUT))
            })
            .await?;
        let list: wire::ModelList =
            response
                .json()
                .await
                .map_err(|error| ModelError::InvalidResponse {
                    detail: describe(&error),
                })?;
        Ok(list.offered())
    }
}

/// Whether Codex can be used, for a screen that sets it up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CodexState {
    Ready { models: Vec<String> },
    NoProgram,
    SignedOut,
    Failed { detail: String },
}

pub async fn codex_state(program: &str) -> CodexState {
    match Backend::new(program) {
        Ok(backend) => backend.state().await,
        Err(detail) => CodexState::Failed { detail },
    }
}

pub struct Codex {
    backend: Backend,
    config: CodexConfig,
}

impl Codex {
    pub fn new(config: CodexConfig, backend: Backend) -> Result<Self, String> {
        if config.model.trim().is_empty() {
            return Err("model: must not be empty".into());
        }
        if config.context_tokens <= OUTPUT_TOKENS {
            return Err(format!("context_tokens: must be more than {OUTPUT_TOKENS}"));
        }
        Ok(Self { backend, config })
    }
}

#[async_trait]
impl ModelProvider for Codex {
    fn descriptor(&self) -> ModelDescriptor {
        ModelDescriptor {
            kind: "codex".into(),
            model: self.config.model.clone(),
            context_tokens: self.config.context_tokens,
            max_output_tokens: OUTPUT_TOKENS,
        }
    }

    async fn health(&self) -> Result<ModelHealth, ModelError> {
        match self.backend.models().await {
            // A program without a version gets an empty list.
            Ok(models) => Ok(ModelHealth {
                model_available: (!models.is_empty()).then(|| models.contains(&self.config.model)),
            }),
            Err(ModelError::Rejected { .. } | ModelError::InvalidResponse { .. }) => {
                Ok(ModelHealth {
                    model_available: None,
                })
            }
            Err(error) => Err(error),
        }
    }

    fn wire_request(&self, request: &ModelRequest) -> WireRequest {
        WireRequest {
            endpoint: format!("{}/codex/responses", self.backend.address),
            body: wire::body(&self.config, request),
        }
    }

    async fn stream_chat(&self, request: ModelRequest) -> Result<ModelStream, ModelError> {
        self.backend
            .stream(&wire::body(&self.config, &request))
            .await
    }
}

/// Glances at the screen with the same login.
pub struct CodexOnlooker {
    codex: Codex,
    system: String,
}

impl CodexOnlooker {
    pub fn new(codex: Codex, personality: &str) -> Self {
        Self {
            codex,
            system: rules(personality),
        }
    }

    async fn ask(&self, system: &str, picture: &str, ask: &str) -> Result<String, ModelError> {
        let mut body = wire::empty_body(&self.codex.config, system);
        body["input"] = json!([{ "type": "message", "role": "user", "content": [
            { "type": "input_image", "image_url": picture },
            { "type": "input_text", "text": ask },
        ] }]);
        let asking = async {
            let mut answer = self.codex.backend.stream(&body).await?;
            let mut text = String::new();
            while let Some(event) = answer.next().await {
                if let ModelEvent::TextDelta(more) = event? {
                    text.push_str(&more);
                }
            }
            Ok(text)
        };
        tokio::time::timeout(GLANCE_TIMEOUT, asking)
            .await
            .map_err(|_| ModelError::TimedOut {
                phase: TimeoutPhase::FirstToken,
            })?
    }
}

#[async_trait]
impl Onlooker for CodexOnlooker {
    async fn describe_screen(
        &self,
        jpeg: &[u8],
    ) -> Result<loki_core::slots::ScreenReport, ModelError> {
        let answer = self.look(jpeg, crate::onlook::DIRECT).await?;
        Ok(crate::onlook::description(&answer))
    }

    async fn observe(
        &self,
        glimpse: &Glimpse,
    ) -> Result<loki_core::slots::ScreenReport, ModelError> {
        let (picture, ask) = question(glimpse);
        let text = self.ask(&self.system, &picture, &ask).await?;
        Ok(report(&text, glimpse))
    }
}

#[async_trait]
impl Eyes for CodexOnlooker {
    async fn look(&self, jpeg: &[u8], ask: &str) -> Result<String, ModelError> {
        let ask = Ask::about_a_picture(ask);
        let answer = self
            .ask(ask.system, &picture_address(jpeg), ask.text)
            .await?;
        Ok(without_thinking(&answer).to_owned())
    }
}

/// Writes down what was said, with the same login.
pub struct CodexTranscriber {
    backend: Backend,
    script: Script,
}

#[derive(Deserialize)]
struct Transcript {
    text: String,
}

impl CodexTranscriber {
    pub fn new(backend: Backend) -> Result<Self, String> {
        Ok(Self {
            backend,
            script: Script::new(true)?,
        })
    }
}

#[async_trait]
impl Transcriber for CodexTranscriber {
    async fn transcribe(&self, recording: Recording) -> Result<String, HearError> {
        let endpoint = format!("{}/transcribe", self.backend.address);
        let failed = |error: ModelError| HearError(error.to_string());
        let response = self
            .backend
            .send(|client| {
                let file = recording_part(&recording)
                    .map_err(|detail| ModelError::InvalidResponse { detail })?;
                Ok(client
                    .post(&endpoint)
                    .timeout(HEARING_TIMEOUT)
                    .multipart(Form::new().part("file", file)))
            })
            .await
            .map_err(failed)?;
        let heard: Transcript = response
            .json()
            .await
            .map_err(|_| HearError("the service sent no transcript".into()))?;
        Ok(self.script.write(&heard.text))
    }
}
