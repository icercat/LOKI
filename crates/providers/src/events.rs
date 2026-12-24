//! Reads a reply that arrives as server-sent events, whatever its dialect.

use std::{collections::VecDeque, time::Duration};

use eventsource_stream::Eventsource;
use futures::{Stream, StreamExt, stream};
use loki_core::slots::{ModelError, ModelEvent, TimeoutPhase};

/// What has been read and not yet been taken.
#[derive(Default)]
pub(crate) struct Out {
    ready: VecDeque<Result<ModelEvent, ModelError>>,
    /// Whether the model has begun to answer.
    pub started: bool,
    done: bool,
}

impl Out {
    pub fn push(&mut self, event: ModelEvent) {
        self.done = matches!(event, ModelEvent::Completed { .. });
        self.ready.push_back(Ok(event));
    }

    pub fn fail(&mut self, error: ModelError) {
        self.ready.push_back(Err(error));
        self.done = true;
    }

    pub fn cut_short(&mut self) {
        self.fail(ModelError::Interrupted {
            detail: "the stream ended before the reply was complete".into(),
        });
    }
}

pub(crate) trait Dialect: Send + 'static {
    fn accept(&mut self, data: &str, out: &mut Out);
    /// Nothing more will come. Has to push the end or fail.
    fn end(&mut self, out: &mut Out);
}

pub(crate) fn decode<B, E>(
    bytes: impl Stream<Item = Result<B, E>> + Send + 'static,
    dialect: impl Dialect,
    first_token: Duration,
    idle: Duration,
) -> impl Stream<Item = Result<ModelEvent, ModelError>> + Send
where
    B: AsRef<[u8]> + Send + 'static,
    E: std::fmt::Display + Send + 'static,
{
    let source = Box::pin(bytes.eventsource());
    let state = (source, dialect, Out::default());
    stream::unfold(
        state,
        move |(mut source, mut dialect, mut out)| async move {
            loop {
                if let Some(event) = out.ready.pop_front() {
                    return Some((event, (source, dialect, out)));
                }
                if out.done {
                    return None;
                }
                let (wait, phase) = if out.started {
                    (idle, TimeoutPhase::Idle)
                } else {
                    (first_token, TimeoutPhase::FirstToken)
                };
                match tokio::time::timeout(wait, source.next()).await {
                    Err(_) => out.fail(ModelError::TimedOut { phase }),
                    Ok(None) => dialect.end(&mut out),
                    Ok(Some(Err(error))) => out.fail(ModelError::Interrupted {
                        detail: error.to_string(),
                    }),
                    Ok(Some(Ok(event))) if event.data.trim() == "[DONE]" => dialect.end(&mut out),
                    Ok(Some(Ok(event))) => dialect.accept(&event.data, &mut out),
                }
            }
        },
    )
}
