//! The id map's chain on a connector product's own embedded hydramq-log (CONNECTOR.md §6b; rules 7 and 12; M m/85708):
//! the one [`MapChain`] every product's id map runs on, so no product writes its own (rule 2). The log is owned as the
//! calls log's is ([`crate::owned`]), one thread holding the partition, never a second way to own a log.
//!
//! - **One stream, `idmap`**, its records numbered from 1: a record at the stream's position `p` is seq `p + 1`, and
//!   the tail is the stream's next position (0 when empty).
//! - **An append is conditional on the tail**, through hydramq-log's own expected position, so a record lands only at
//!   the tail its caller's fold is current to. A tail that moved is [`Appended::Moved`], with the tail now.
//! - **The fence rides in the entry.** Each record carries the fence it was written under; one whose fence is older
//!   than the newest on the chain is [`Appended::Fenced`]: its holder is deposed. Fences only rise along the chain
//!   (each append is judged against the newest before it lands), so the newest is the tail's own.
//! - **The condition holds only within the one owner.** hydramq-log admits one writer per partition, and this owner's
//!   thread runs each ask whole, so the tail read, the fence check and the append are one step. Two processes never
//!   share one product's log: across instances, the Holder's fence is what deposes the older holder.
//! - **Bounded** (rule 4): each ask is timed out at the bound its caller hands in; past it, the answer is unclear
//!   ([`Appended::Unclear`], [`Since::Unclear`]), and an append that landed unseen is settled by the id map's read,
//!   by value (rule 5). A record that reads but isn't the id map's is a broken chain, refused by name on an append and
//!   on a read ([`Appended::Refused`], [`Since::Refused`]), never retried.
//! - **Never dropped**: the log keeps no retention, since a dropped `Mapped` would give its key a second id.

use std::path::Path;
use std::time::Duration;

use anemnez_clock::Clock;
use anemnez_connector::idmap::Record;
use hydramq_log::{Append, LogError, Partition, Retention, Settings};
use serde::{Deserialize, Serialize};

use crate::idmap_host::{Appended, MapChain, Since};
use crate::owned::{Owned, decode, encode, wall_ms};
use crate::stream_host::Answer;

#[cfg(test)]
#[path = "idmap_log_tests.rs"]
mod tests;

/// The id map's log directory under the product's data.
pub const IDMAP_DIR: &str = "idmap";
/// The one stream the records are on.
pub const STREAM: &[u8] = b"idmap";
/// The entries' kind, so the log reads only as its own.
pub const KIND: &str = "connector.idmap";
/// The most records one read answers: a page, and the id map's host reads on to the tail.
pub const PAGE: usize = 256;

/// The id map log's settings: synced appends, and no retention. The log grows with the map, and every byte of it counts
/// against the host's disk budget (rule 12): a retention here would drop a `Mapped` and give its key a second id, so
/// none is ever added (M's [idmap-retention-said]).
#[must_use]
pub fn settings() -> Settings {
    Settings { retention: Retention { max_age_ms: None, max_bytes: None, max_segments: None }, ..Settings::default() }
}

/// One entry: a record and the fence it was written under. The record's fields sit beside `fence`, tagged by `record`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    fence: u64,
    #[serde(flatten)]
    record: Recorded,
}

/// [`Record`], as an entry spells it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "record", rename_all = "snake_case")]
enum Recorded {
    Mapped { id: String, host: String, key: String, binding: String },
    Moved { id: String, key: String },
}

impl From<&Record> for Recorded {
    fn from(record: &Record) -> Recorded {
        match record.clone() {
            Record::Mapped { id, host, key, binding } => Recorded::Mapped { id, host, key, binding },
            Record::Moved { id, key } => Recorded::Moved { id, key },
        }
    }
}

impl From<Recorded> for Record {
    fn from(recorded: Recorded) -> Record {
        match recorded {
            Recorded::Mapped { id, host, key, binding } => Record::Mapped { id, host, key, binding },
            Recorded::Moved { id, key } => Record::Moved { id, key },
        }
    }
}

/// The id map's chain on the product's own log.
#[derive(Clone)]
pub struct LogMapChain {
    log: Owned,
    clock: Clock,
}

impl LogMapChain {
    /// Open (or create) the log at `<data>/idmap` and start its owner; each torn tail cut is said.
    ///
    /// # Errors
    /// The log's own, said whole: a second opener holds it, or the disk refused.
    pub fn open(data: &Path, clock: Clock) -> Result<(LogMapChain, Vec<String>), String> {
        let (log, cuts) = Owned::open(data, IDMAP_DIR, settings())?;
        Ok((LogMapChain { log, clock }, cuts))
    }

    /// Close the log: answered once the partition and its claim are dropped.
    pub async fn close(&self) {
        self.log.close().await;
    }

    /// Run `job` on the log's thread within `bound`: none past it, or once the owner ended.
    async fn within<T: Send + 'static>(
        &self,
        bound: Duration,
        job: impl FnOnce(&mut Partition) -> T + Send + 'static,
    ) -> Option<T> {
        match self.clock.timeout(bound, self.log.with(job)).await {
            Ok(Ok(answered)) => Some(answered),
            Ok(Err(why)) => {
                tracing::warn!(%why, "the id map's log didn't answer");
                None
            }
            Err(_) => None,
        }
    }
}

impl MapChain for LogMapChain {
    fn append<'a>(&'a self, record: &'a Record, at: u64, fence: u64, bound: Duration) -> Answer<'a, Appended> {
        let entry = Entry { fence, record: Recorded::from(record) };
        let stamp = wall_ms(&self.clock);
        Box::pin(async move {
            self.within(bound, move |log| append(log, &entry, at, stamp)).await.unwrap_or(Appended::Unclear)
        })
    }

    fn since(&self, from: u64, bound: Duration) -> Answer<'_, Since> {
        Box::pin(async move { self.within(bound, move |log| since(log, from)).await.unwrap_or(Since::Unclear) })
    }
}

/// Append `entry` at tail `at`, unless the tail moved or a newer fence is on the chain. A refusal's why names no
/// record's bytes (a `Mapped` holds a person's ticket key).
fn append(log: &mut Partition, entry: &Entry, at: u64, stamp: i64) -> Appended {
    let tail = log.stream_next(STREAM);
    if tail != at {
        return Appended::Moved { tail };
    }
    match newest_fence(log, tail) {
        Ok(Some(newest)) if newest > entry.fence => return Appended::Fenced,
        Ok(_) => {}
        // A read the disk failed this once is asked again; nothing landed (E's [read-fault-is-not-refused]).
        Err(Fault::Unread(why)) => {
            tracing::warn!(%why, "the id map's tail didn't read: unclear");
            return Appended::Unclear;
        }
        Err(Fault::Broken(why)) => return Appended::Refused { why },
    }
    let bytes = match serde_json::to_string(entry).map_err(|e| e.to_string()).and_then(|text| encode(KIND, &text)) {
        Ok(bytes) => bytes,
        Err(e) => return Appended::Refused { why: format!("idmap: an entry didn't encode: {}", kind_of(&e)) },
    };
    let how = Append { timestamp_ms: stamp, ..Append::default() };
    match log.append_stream_expecting(STREAM, &[bytes.as_slice()], how, Some(at)) {
        Ok(_) => Appended::Recorded { seq: at + 1 },
        Err(LogError::StreamNotAt { .. }) => Appended::Moved { tail: log.stream_next(STREAM) },
        Err(e) => Appended::Refused { why: format!("idmap: the log refused the append: {}", kind_of(&e.to_string())) },
    }
}

/// Why the tail's fence wasn't read.
#[derive(Debug, PartialEq, Eq)]
enum Fault {
    /// The read failed this once: unclear, asked again.
    Unread(String),
    /// The entry read but isn't an id map record: a broken chain, refused by name.
    Broken(String),
}

/// The fence the tail's record was written under: the newest on the chain, since fences only rise along it.
fn newest_fence(log: &Partition, tail: u64) -> Result<Option<u64>, Fault> {
    let Some(last) = tail.checked_sub(1) else { return Ok(None) };
    let read = log.read_stream(STREAM, last, 1).map_err(|e| Fault::Unread(format!("idmap: read the tail: {e}")))?;
    let Some((_, entry)) = read.entries.into_iter().next() else { return Ok(None) };
    Ok(Some(entry_at(&entry.message, last).map_err(Fault::Broken)?.fence))
}

/// The records after seq `from`, a page at most, with the last seq read and the tail.
fn since(log: &Partition, from: u64) -> Since {
    let tail = log.stream_next(STREAM);
    let read = match log.read_stream(STREAM, from, PAGE) {
        Ok(read) => read,
        Err(e) => {
            tracing::warn!(%e, from, "the id map's log didn't read");
            return Since::Unclear;
        }
    };
    let mut records = Vec::with_capacity(read.entries.len());
    let mut through = from;
    for (at, entry) in read.entries {
        match entry_at(&entry.message, at) {
            Ok(entry) => records.push((at + 1, Record::from(entry.record))),
            // It read but isn't an id map record: a broken chain, by name (M's [since-says-a-broken-record]).
            Err(why) => return Since::Refused { why },
        }
        through = at + 1;
    }
    Since::Read { records, through, tail }
}

/// The entry at position `at`, read whole.
fn entry_at(bytes: &[u8], at: u64) -> Result<Entry, String> {
    let text = decode(KIND, bytes).map_err(|e| format!("idmap: the record at {at}: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("idmap: the record at {at}: {}", kind_of(&e.to_string())))
}

/// An error's first clause, never the bytes it quotes: a `Mapped` holds a person's ticket key.
fn kind_of(error: &str) -> &str {
    error.split([':', '`', '"']).next().unwrap_or(error).trim()
}
