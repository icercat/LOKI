//! Asking a search service, and what can go wrong with that.

use std::time::Duration;

use futures::StreamExt;
use loki_core::slots::SearchError;
use reqwest::{
    Client, RequestBuilder, Response, StatusCode, header::HeaderValue, redirect::Policy,
};
use serde::de::DeserializeOwned;
use thiserror::Error;

use crate::{openai::is_this_computer, tools::web::USER_AGENT};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_BYTES: usize = 2 * 1024 * 1024;

/// Never in the service's own words: those can carry the question, or advice
/// that the model would take for the user's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum Trouble {
    #[error("the search service could not be reached")]
    Unreachable,
    #[error("the search service took too long to answer")]
    TimedOut,
    #[error("the search service rejected the API key")]
    KeyRefused,
    #[error(
        "the search service takes no more questions for now; tell the user, do not keep trying"
    )]
    Limited,
    #[error("the allowance of the search service is used up; tell the user")]
    Spent,
    #[error("the address of the search service leads elsewhere")]
    Moved,
    #[error("the search service does not offer its results as JSON")]
    NoJson,
    #[error("the search service gave an answer that cannot be read")]
    Unreadable,
    #[error("the search service could not answer this")]
    Failed,
    #[error("the search service answered HTTP {0}")]
    Status(u16),
}

impl From<Trouble> for SearchError {
    fn from(trouble: Trouble) -> Self {
        Self(trouble.to_string())
    }
}

/// Follows no redirect, or the question and the key could end up elsewhere.
pub fn client(address: &str) -> Result<Client, String> {
    let builder = Client::builder();
    // A proxy could not reach it, and would see the question.
    let builder = if is_this_computer(address) {
        builder.no_proxy()
    } else {
        builder
    };
    builder
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(TIMEOUT)
        .redirect(Policy::none())
        .referer(false)
        .user_agent(USER_AGENT)
        .build()
        .map_err(|error| error.to_string())
}

/// A key as a header that is left out of logs.
pub fn secret_header(key: &str) -> Result<HeaderValue, String> {
    let mut value = HeaderValue::from_str(key.trim())
        .map_err(|_| "api_key_env: the key has characters that no key has".to_owned())?;
    value.set_sensitive(true);
    Ok(value)
}

fn sending(error: &reqwest::Error) -> Trouble {
    if error.is_timeout() {
        Trouble::TimedOut
    } else {
        Trouble::Unreachable
    }
}

async fn body_of(response: Response) -> Result<Vec<u8>, Trouble> {
    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(piece) = stream.next().await {
        bytes.extend_from_slice(&piece.map_err(|error| sending(&error))?);
        if bytes.len() > MAX_BYTES {
            return Err(Trouble::Unreadable);
        }
    }
    Ok(bytes)
}

/// The answer, whether the service was content or not.
pub async fn send(request: RequestBuilder) -> Result<(StatusCode, Vec<u8>), Trouble> {
    let response = request.send().await.map_err(|error| sending(&error))?;
    Ok((response.status(), body_of(response).await?))
}

pub fn accepted(status: StatusCode) -> Result<(), Trouble> {
    match status.as_u16() {
        200..=299 => Ok(()),
        300..=399 => Err(Trouble::Moved),
        401 | 403 => Err(Trouble::KeyRefused),
        // The last two are Tavily's own, for a plan and for a budget.
        402 | 432 | 433 => Err(Trouble::Spent),
        429 => Err(Trouble::Limited),
        other => Err(Trouble::Status(other)),
    }
}

pub fn read<T: DeserializeOwned>(body: &[u8]) -> Result<T, Trouble> {
    serde_json::from_slice(body).map_err(|_| Trouble::Unreadable)
}
