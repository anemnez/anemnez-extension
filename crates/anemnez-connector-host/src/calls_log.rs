//! The calls log (CONNECTOR §1a): each write's intent and its outcome, by the caller's intent (CONNECTOR §1, the intent
//! record; CHAT.md §4, `same_by intent`). A connector product's own embedded hydramq-log (rules 7 and 12;
//! [`crate::owned`]), host-local, since a send's text is the vendor's words (CONNECTOR §6c). Lifted from Slack's
//! `src/calls` (M m/83409): what a call is to say is the adapter's [`Intent::body`] and what it came to the adapter's
//! [`Outcome::Sent`]; the rest is one implementation (rule 2).
//!
//! Each call is a stream of its own, named `<binding>/<intent>`: its intent first, then its outcome. An intent appends
//! only to an empty stream, expecting position 0, so a second send with the same intent finds the first and is never
//! sent again; an outcome appends only after an unanswered intent, expecting its position, so a call is settled once.
//! An intent with no outcome is a call that may have landed unseen: it settles by read-back (or, for a write that
//! can't be read back, as unsettleable) before anything resends it.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use anemnez_clock::Clock;
use hydramq_log::{Append, LogError, Partition, Retention, Settings};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::owned::{Owned, decode, encode, wall_ms};

#[cfg(test)]
#[path = "calls_log_tests.rs"]
mod tests;

/// The calls log's directory under the product's data.
pub const CALLS_DIR: &str = "calls";
/// How long a call is kept: far past any caller's asking for its outcome again.
pub const KEPT_FOR: Duration = Duration::from_secs(30 * 24 * 3600);
/// The most bytes the log keeps, whatever their age (rule 12: it counts against the host's disk budget).
pub const KEPT_BYTES: u64 = 256 * 1024 * 1024;
/// A segment's size: retention drops whole segments.
pub const SEGMENT_BYTES: u64 = 8 * 1024 * 1024;
/// The most records one call's stream is read for: an intent, the intents that superseded it, and an outcome.
pub const RECORDS_READ: usize = 64;
/// How long one ask of the log may take, its synced append included (rule 4; J's [owned-with-unbounded]). Past it the
/// ask is unclear: an intent written but unanswered is the read-back case the log already handles.
pub const LOG_WITHIN: Duration = Duration::from_secs(5);
/// The most streams one ask of the recovery scan reads, each inside [`LOG_WITHIN`].
pub const SCAN_PAGE: usize = 256;

/// What an adapter keeps in a record: its intent's body, or what a sent call came to. Any serde record that compares
/// and prints.
pub trait Body: Serialize + DeserializeOwned + Clone + fmt::Debug + PartialEq + Send + 'static {}
impl<T: Serialize + DeserializeOwned + Clone + fmt::Debug + PartialEq + Send + 'static> Body for T {}

/// The calls log's settings: synced appends, and retention by [`KEPT_FOR`] and [`KEPT_BYTES`], enforced after each
/// append.
#[must_use]
pub fn settings() -> Settings {
    Settings {
        segment_bytes: SEGMENT_BYTES,
        retention: Retention {
            max_age_ms: Some(i64::try_from(KEPT_FOR.as_millis()).unwrap_or(i64::MAX)),
            max_bytes: Some(KEPT_BYTES),
            max_segments: None,
        },
        ..Settings::default()
    }
}

/// What a call is to do, written before it leaves. The adapter's `body` is written beside the shared keys, in one
/// record, so a record Slack wrote before the lift reads the same.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(bound = "B: Body")]
pub struct Intent<B> {
    /// The vendor's method (`chat.postMessage`, `sendMessage`).
    pub method: String,
    /// What the adapter says the call is: its channel, thread and text.
    #[serde(flatten)]
    pub body: B,
    /// The bot lease's fencing token it was written under.
    pub term: u64,
    /// When it was written, in Unix milliseconds: where a read-back starts looking.
    pub wall_ms: i64,
    /// It replaces an unanswered intent of the same call (a recovery).
    pub supersedes: bool,
    /// The consent grant it went out under (`decide_host`'s Allow, §6d), so the chain shows why each write left.
    /// Absent in a record written before it was kept, and read as none, so an older reader skips it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grant: Option<String>,
}

/// What a call came to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "came_to", rename_all = "snake_case", bound = "S: Body")]
pub enum Outcome<S> {
    /// It landed: what the vendor named of it (Slack's `ts`, Telegram's `message_id`).
    Sent(S),
    /// Nothing landed, or nothing can say it did: why, and what to do.
    Refused { why: String, fix: String },
}

/// One entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "record", rename_all = "snake_case", bound = "B: Body, S: Body")]
pub enum Record<B, S> {
    Intent(Intent<B>),
    Outcome(Outcome<S>),
}

/// Where a call stands, read from its stream.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Stands<B, S> {
    /// No call has this intent.
    Unknown,
    /// A call had this intent, but retention dropped its records: it may have landed, and nothing here can say. Never
    /// sent again (E's [retention-never-drops-unanswered]): taken as the first call, said with [`Self::DROPPED_FIX`].
    Dropped,
    /// It came to `outcome`, but retention dropped the intent before it (J's [aged-intent-out-of-turn]).
    AgedSettled(Outcome<S>),
    /// Its newest intent has no outcome: it may have landed.
    Unanswered(Intent<B>),
    /// It came to `outcome`, under `intent`.
    Settled(Intent<B>, Outcome<S>),
}

impl<B, S> Stands<B, S> {
    /// What to do about a call retention dropped.
    pub const DROPPED_FIX: &'static str = "this intent's call is older than the calls log keeps (30 days), so it may have \
         landed: send it again only under a new intent";
}

/// What writing an intent found.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Intended<B, S> {
    /// Written now: the call may go.
    New,
    /// The intent was there already: this is that call, standing as said.
    Already(Stands<B, S>),
}

/// The calls log, shared by every bot an instance holds. `kind` names its entries (`slack.call`), so a log reads only
/// as its own.
pub struct CallsLog<B, S> {
    log: Owned,
    kind: &'static str,
    clock: Clock,
    /// Each key a call is in flight for in this process, and which call: a term is one holder's, so two calls of a key
    /// under one term are two in this process, and only the first is ever written (T, direct m/1, 12-14).
    flights: Arc<Mutex<BTreeMap<String, u64>>>, // lock: in-flight claims, served to no reader; held only to claim or let go
    /// For the rows: the jobs the log refuses, by name and how many of that name pass first, each once, so a row sees
    /// the log fail where it chose.
    #[cfg(test)]
    refusing: Arc<Mutex<Vec<(&'static str, usize)>>>, // lock: the rows' refusals, held only to add or take one
    of: std::marker::PhantomData<fn() -> (B, S)>,
}

impl<B, S> Clone for CallsLog<B, S> {
    fn clone(&self) -> Self {
        CallsLog {
            log: self.log.clone(),
            kind: self.kind,
            clock: self.clock.clone(),
            flights: Arc::clone(&self.flights),
            #[cfg(test)]
            refusing: Arc::clone(&self.refusing),
            of: std::marker::PhantomData,
        }
    }
}

impl<B, S> CallsLog<B, S> {
    /// For the rows: the log's `what` job (`intend`, `stands` or `write`) is refused once, after `passing` more of that
    /// name have been served.
    #[cfg(test)]
    pub(crate) fn refuse(&self, what: &'static str, passing: usize) {
        self.refusing.lock().unwrap_or_else(PoisonError::into_inner).push((what, passing));
    }

    /// Whether the row asked that this `what` be refused now: its first ask of that name, once its passing are served.
    #[cfg(test)]
    fn refused(&self, what: &str) -> bool {
        let mut refusing = self.refusing.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(at) = refusing.iter().position(|(asked, _)| *asked == what) else { return false };
        if refusing[at].1 > 0 {
            refusing[at].1 -= 1;
            return false;
        }
        refusing.remove(at);
        true
    }

    /// Claim `key` for the call `by`: refused with the call that holds it, when another call of the key is in flight in
    /// this process. The same call claiming again is its own.
    pub(crate) fn claim(&self, key: &str, by: u64) -> Result<(), u64> {
        let mut flights = self.flights.lock().unwrap_or_else(PoisonError::into_inner);
        match flights.get(key) {
            Some(&holder) if holder != by => Err(holder),
            _ => {
                flights.insert(key.to_owned(), by);
                Ok(())
            }
        }
    }

    /// Whether the call `by` holds `key` in this process: the one place that says who may settle it here.
    pub(crate) fn holds(&self, key: &str, by: u64) -> bool {
        self.flights.lock().unwrap_or_else(PoisonError::into_inner).get(key) == Some(&by)
    }

    /// Let `key` go, when `by` holds it.
    pub(crate) fn release(&self, key: &str, by: u64) {
        let mut flights = self.flights.lock().unwrap_or_else(PoisonError::into_inner);
        if flights.get(key) == Some(&by) {
            flights.remove(key);
        }
    }
}

impl<B: Body, S: Body> CallsLog<B, S> {
    /// Open (or create) the log at `<data>/calls`, its entries of `kind`, and start its owner; each torn tail cut is
    /// said.
    ///
    /// # Errors
    /// The log's own, said whole.
    pub fn open(data: &Path, kind: &'static str, clock: Clock) -> Result<(Self, Vec<String>), String> {
        Self::open_under(data, kind, clock, settings())
    }

    /// [`Self::open`] under `settings`: the rows' small segments and short keep.
    pub(crate) fn open_under(
        data: &Path,
        kind: &'static str,
        clock: Clock,
        settings: Settings,
    ) -> Result<(Self, Vec<String>), String> {
        let (log, cuts) = Owned::open(data, CALLS_DIR, settings)?;
        let log = CallsLog {
            log,
            kind,
            clock,
            flights: Arc::default(),
            #[cfg(test)]
            refusing: Arc::default(),
            of: std::marker::PhantomData,
        };
        Ok((log, cuts))
    }

    /// Write `intent` as call `key`'s first record: [`Intended::New`] when written now, else where the call with that
    /// key already stands.
    ///
    /// # Errors
    /// The log refused, said whole: nothing may be sent.
    pub async fn intend(&self, key: &str, intent: Intent<B>) -> Result<Intended<B, S>, String> {
        let (key, at, kind) = (key.to_owned(), wall_ms(&self.clock), self.kind);
        self.bounded("intend", move |log| {
            if log.stream_next(key.as_bytes()) > 0 {
                return stands(log, kind, &key).map(Intended::Already);
            }
            match append::<B, S>(log, kind, &key, &Record::Intent(intent), 0, at) {
                Ok(()) => Ok(Intended::New),
                Err(LogError::StreamNotAt { .. }) => stands(log, kind, &key).map(Intended::Already),
                Err(e) => Err(format!("calls: intend {key}: {e}")),
            }
        })
        .await?
    }

    /// Run `job` on the log's thread within [`LOG_WITHIN`] on the clock: past it, unclear, said with `what`.
    async fn bounded<T: Send + 'static>(
        &self,
        what: &str,
        job: impl FnOnce(&mut Partition) -> T + Send + 'static,
    ) -> Result<T, String> {
        #[cfg(test)]
        if self.refused(what) {
            return Err(format!("calls: {what}: refused, as the row asked"));
        }
        let deadline = self.clock.now_mono() + LOG_WITHIN;
        match self.clock.timeout_at(deadline, self.log.with(job)).await {
            Ok(answered) => answered,
            Err(_) => Err(format!(
                "calls: {what}: unclear, the log didn't answer within {LOG_WITHIN:?}; an intent it wrote is settled by \
                 read-back"
            )),
        }
    }

    /// Write `intent` over call `key`'s unanswered one (a recovery, under this holder's term).
    ///
    /// # Errors
    /// The call isn't unanswered (unknown, or settled), or the log refused.
    pub async fn supersede(&self, key: &str, intent: Intent<B>) -> Result<(), String> {
        self.after_unanswered(key, Record::Intent(intent)).await
    }

    /// Write call `key`'s outcome, once.
    ///
    /// # Errors
    /// The call isn't unanswered (unknown, or settled already), or the log refused.
    pub async fn settle(&self, key: &str, outcome: Outcome<S>) -> Result<(), String> {
        self.after_unanswered(key, Record::Outcome(outcome)).await
    }

    /// Where call `key` stands.
    ///
    /// # Errors
    /// The log's read, or a record that doesn't read, said whole.
    pub async fn stands(&self, key: &str) -> Result<Stands<B, S>, String> {
        let (key, kind) = (key.to_owned(), self.kind);
        self.bounded("stands", move |log| stands(log, kind, &key)).await?
    }

    /// Each of `binding`'s calls whose newest intent has no outcome, by its intent: what may have landed unseen, to be
    /// settled before anything resends it (§1, new-holder-settles-first).
    ///
    /// # Errors
    /// The log's read, or a record that doesn't read, said whole.
    pub async fn unanswered(&self, binding: &str) -> Result<Vec<(String, Intent<B>)>, String> {
        let (prefix, kind) = (format!("{binding}/"), self.kind);
        // The keys first, one ask; then their streams a page at a time, each page its own bounded ask, so a busy log's
        // scan never passes one bound (J's [scan-under-one-bound]).
        let scanned = prefix.clone();
        let keys: Vec<String> = self
            .bounded("unanswered: keys", move |log| {
                log.streams()
                    .into_iter()
                    .filter_map(|(key, _)| String::from_utf8(key.to_vec()).ok())
                    .filter(|key| key.starts_with(&scanned))
                    .collect()
            })
            .await?;
        let mut found = Vec::new();
        for page in keys.chunks(SCAN_PAGE) {
            let page = page.to_vec();
            let read = self
                .bounded("unanswered: a page", move |log| {
                    let mut open = Vec::new();
                    for key in page {
                        if let Stands::<B, S>::Unanswered(written) = stands(log, kind, &key)? {
                            open.push((key, written));
                        }
                    }
                    Ok::<_, String>(open)
                })
                .await??;
            found.extend(read.into_iter().map(|(key, written)| (key[prefix.len()..].to_owned(), written)));
        }
        Ok(found)
    }

    /// Close the log: answered once the partition and its claim are dropped.
    pub async fn close(&self) {
        self.log.close().await;
    }

    async fn after_unanswered(&self, key: &str, record: Record<B, S>) -> Result<(), String> {
        let (key, at, kind) = (key.to_owned(), wall_ms(&self.clock), self.kind);
        self.bounded("write", move |log| {
            match stands::<B, S>(log, kind, &key)? {
                Stands::Unanswered(_) => {}
                other @ (Stands::Unknown | Stands::Dropped | Stands::AgedSettled(_) | Stands::Settled(..)) => {
                    return Err(format!("calls: {key} isn't unanswered: {other:?}"));
                }
            }
            let next = log.stream_next(key.as_bytes());
            append(log, kind, &key, &record, next, at).map_err(|e| format!("calls: {key}: {e}"))
        })
        .await?
    }
}

/// Append `record` to stream `key`, expecting position `at`, then enforce retention (a failure there is said, and
/// never undoes the append).
fn append<B: Body, S: Body>(
    log: &mut Partition,
    kind: &str,
    key: &str,
    record: &Record<B, S>,
    at: u64,
    timestamp_ms: i64,
) -> Result<(), LogError> {
    let io = |e: String| LogError::Io { what: format!("encode a record of {key}"), source: std::io::Error::other(e) };
    let text = serde_json::to_string(record).map_err(|e| io(e.to_string()))?;
    let entry = encode(kind, &text).map_err(io)?;
    let how = Append { timestamp_ms, ..Append::default() };
    log.append_stream_expecting(key.as_bytes(), &[entry.as_slice()], how, Some(at))?;
    if let Err(e) = log.enforce_retention(timestamp_ms) {
        tracing::warn!("calls: retention not enforced after {key}: {e}");
    }
    Ok(())
}

/// Where call `key` stands in `log`: its newest intent, and the outcome after it, if any. A stream whose oldest records
/// retention dropped starts as [`Stands::Dropped`], never [`Stands::Unknown`]: a later intent it still holds (a
/// recovery's) stands as written, and an outcome alone is settled with its intent aged out. Only a record out of turn
/// inside a whole stream is corruption.
fn stands<B: Body, S: Body>(log: &Partition, kind: &str, key: &str) -> Result<Stands<B, S>, String> {
    let mut stands = Stands::Unknown;
    let read = match log.read_stream(key.as_bytes(), 0, RECORDS_READ) {
        Err(LogError::BelowStreamStart { start, .. }) => {
            stands = Stands::Dropped;
            log.read_stream(key.as_bytes(), start, RECORDS_READ)
        }
        read => read,
    }
    .map_err(|e| format!("calls: read {key}: {e}"))?;
    if read.entries.is_empty() && log.stream_next(key.as_bytes()) > 0 {
        return Ok(Stands::Dropped);
    }
    for (at, entry) in read.entries {
        let text = decode(kind, &entry.message).map_err(|e| format!("calls: {key} at {at}: {e}"))?;
        let record: Record<B, S> = serde_json::from_str(&text).map_err(|e| format!("calls: {key} at {at}: {e}"))?;
        stands = match (stands, record) {
            (Stands::Unknown | Stands::Dropped | Stands::Unanswered(_), Record::Intent(intent)) => {
                Stands::Unanswered(intent)
            }
            (Stands::Dropped, Record::Outcome(outcome)) => Stands::AgedSettled(outcome),
            (Stands::Unanswered(intent), Record::Outcome(outcome)) => Stands::Settled(intent, outcome),
            (stands, record) => return Err(format!("calls: {key} at {at}: {record:?} out of turn after {stands:?}")),
        };
    }
    Ok(stands)
}
