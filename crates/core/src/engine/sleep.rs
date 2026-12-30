//! When Loki dreams: long after the last word, at most once a day, and never
//! while anybody talks to it.

use std::{sync::Arc, time::Duration};

use loki_protocol::DreamReport;
use thiserror::Error;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{Engine, Event};
use crate::{
    dream::{Day, Heard},
    memory::Memories,
    now_ms,
    slots::{ModelError, ModelProvider},
    store::{NewChange, StoreError},
};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// A little less than a day, so a dream does not come later every night.
const BETWEEN_DREAMS: Duration = Duration::from_secs(20 * 60 * 60);
const LOOK_EVERY: Duration = Duration::from_secs(60);
const RETRY_AFTER: Duration = Duration::from_secs(60 * 60);
const MAX_RETRIES: u32 = 3;
const MAX_MESSAGES: u32 = 200;
/// A long day is gone through in parts, each saved on its own.
const MAX_PARTS: usize = 8;

/// Goes through what was said. Another model may do it than the one that chats.
pub struct Dreamer {
    pub model: Arc<dyn ModelProvider>,
    /// How long it has to be quiet first.
    pub after: Duration,
}

#[derive(Debug, Error)]
pub enum DreamError {
    #[error("this host does not dream")]
    Off,
    #[error("somebody is talking")]
    Busy,
    #[error("it is dreaming already")]
    Already,
    #[error("somebody started to talk")]
    Interrupted,
    #[error(transparent)]
    Model(#[from] ModelError),
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl Engine {
    pub fn can_dream(&self) -> bool {
        self.shared.parts.dreamer.is_some() && self.memories().is_some()
    }

    /// Goes to sleep whenever it has been quiet for long enough.
    pub(super) async fn rest(self) {
        let Some(after) = self.shared.parts.dreamer.as_ref().map(|it| it.after) else {
            return;
        };
        let mut failures = 0;
        let mut not_before = Instant::now();
        loop {
            tokio::select! {
                () = self.shared.stop.cancelled() => return,
                () = tokio::time::sleep(after.min(LOOK_EVERY)) => {}
            }
            if Instant::now() < not_before || !self.is_quiet_for(after).await {
                continue;
            }
            let dreamt = match self.has_something_to_dream_about().await {
                Ok(false) => continue,
                Ok(true) => self.dream().await,
                Err(error) => Err(error.into()),
            };
            match dreamt {
                Ok(_) => failures = 0,
                Err(DreamError::Interrupted | DreamError::Busy | DreamError::Already) => {}
                Err(error) => {
                    tracing::warn!(%error, "could not dream");
                    failures += 1;
                    let pause = if failures % MAX_RETRIES == 0 {
                        DAY
                    } else {
                        RETRY_AFTER
                    };
                    not_before = Instant::now() + pause;
                }
            }
        }
    }

    async fn is_quiet_for(&self, length: Duration) -> bool {
        let active = self.active().await;
        !active.stopping && active.working.is_empty() && active.stirred.elapsed() >= length
    }

    async fn heard_until(&self) -> Result<i64, StoreError> {
        let last = self.shared.parts.store.last_dream().await?;
        // The first dream is about today, not about years of conversations.
        Ok(last.map_or_else(
            || now_ms() - DAY.as_millis() as i64,
            // Later than now when the clock was wrong back then.
            |last| last.heard_until.min(now_ms()),
        ))
    }

    async fn has_something_to_dream_about(&self) -> Result<bool, StoreError> {
        let store = &self.shared.parts.store;
        if let Some(last) = store.last_dream().await?
            && (0..BETWEEN_DREAMS.as_millis() as i64).contains(&(now_ms() - last.at))
        {
            return Ok(false);
        }
        let since = self.heard_until().await?;
        Ok(!store.said_since(since, 1).await?.is_empty())
    }

    /// Goes through what was said since the last time. Whoever starts to talk
    /// ends it, and nothing is changed after that.
    pub async fn dream(&self) -> Result<DreamReport, DreamError> {
        let (Some(dreamer), Some(memories)) = (&self.shared.parts.dreamer, self.memories()) else {
            return Err(DreamError::Off);
        };
        let woken = self.active().await.begin_dream(&self.shared.stop)?;
        let mut report = DreamReport::default();
        let mut ended = Ok(());
        for _ in 0..MAX_PARTS {
            match self.dream_on(&*dreamer.model, memories, &woken).await {
                Ok((part, is_all)) => {
                    report.added += part.added;
                    report.merged += part.merged;
                    report.conflicts += part.conflicts;
                    if is_all {
                        break;
                    }
                }
                Err(error) => {
                    ended = Err(error);
                    break;
                }
            }
        }
        self.active().await.end_dream();
        // What was done before it ended is still news.
        if report == DreamReport::default() {
            ended?;
        }
        tracing::info!(?report, "dreamt");
        self.emit(Event::Dreamt(Some(report)));
        Ok(report)
    }

    /// One part of the day, and whether it was the last.
    async fn dream_on(
        &self,
        model: &dyn ModelProvider,
        memories: &Memories,
        woken: &CancellationToken,
    ) -> Result<(DreamReport, bool), DreamError> {
        let thought = tokio::select! {
            biased;
            () = woken.cancelled() => return Err(DreamError::Interrupted),
            thought = self.think(model, memories) => thought?,
        };
        let Some((heard, changes)) = thought else {
            return Ok((DreamReport::default(), true));
        };
        // Held while saving: a message comes either before all of it or after.
        let active = self.active().await;
        if woken.is_cancelled() {
            return Err(DreamError::Interrupted);
        }
        let store = &self.shared.parts.store;
        let report = store.save_dream(heard.until, &changes).await?;
        memories.refresh().await?;
        drop(active);
        Ok((report, heard.is_all))
    }

    /// `None` when there is nothing to go through.
    async fn think(
        &self,
        model: &dyn ModelProvider,
        memories: &Memories,
    ) -> Result<Option<(Heard, Vec<NewChange>)>, DreamError> {
        // Recheck before each part, inside the cancellable work. Busy leaves
        // the cursor untouched and retries on the ordinary idle schedule.
        if !memories.background_ready().await {
            return Err(DreamError::Busy);
        }
        let store = &self.shared.parts.store;
        let since = self.heard_until().await?;
        let said = store.said_since(since, MAX_MESSAGES).await?;
        let (is_quiet, is_cut) = (said.is_empty(), said.len() == MAX_MESSAGES as usize);
        let known = memories.list().await?.0;
        let apart = store.kept_apart().await?.into_iter().collect();
        let (day, mut heard) = Day::read(said, known, apart, since, Day::room(model));
        heard.is_all &= !is_cut;
        if day.is_empty() {
            // Read all the same, or it would be looked at again and again.
            return Ok((!is_quiet).then_some((heard, Vec::new())));
        }
        Ok(Some((heard, day.think(model).await?)))
    }

    /// Tells whoever asked for it that a dream came to nothing.
    pub fn dream_failed(&self) {
        self.emit(Event::Dreamt(None));
    }

    /// A dream that is going on would not know of it, so it ends.
    pub async fn undo_dream_change(&self, id: &str) -> Result<(), StoreError> {
        let mut active = self.active().await;
        active.wake_up();
        self.shared.parts.store.undo_change(id).await?;
        match self.memories() {
            Some(memories) => memories.refresh().await,
            None => Ok(()),
        }
    }
}

impl super::Active {
    pub(super) fn begin_dream(
        &mut self,
        stop: &CancellationToken,
    ) -> Result<CancellationToken, DreamError> {
        if self.dreaming.is_some() {
            return Err(DreamError::Already);
        }
        if self.stopping || !self.working.is_empty() {
            return Err(DreamError::Busy);
        }
        let woken = stop.child_token();
        self.dreaming = Some(woken.clone());
        Ok(woken)
    }

    /// Somebody talks, so whatever was dreamt of is gone.
    pub(super) fn wake_up(&mut self) {
        self.stirred = Instant::now();
        if let Some(dreaming) = &self.dreaming {
            CancellationToken::cancel(dreaming);
        }
    }
}
