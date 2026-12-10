//! A hydramq-log partition owned by a thread of its own, for a connector product's embedded logs (rules 7 and 12): its
//! inbox, and the calls log ([`crate::calls_log`]). One thread owns the partition and runs each ask in turn, so no lock
//! is held over it, and its appends (which sync the disk) never stall the runtime's threads. Lifted from Slack's
//! `src/owned` with the calls log (M m/83409), so Telegram's logs are the same ones (rule 2).
//!
//! Each log is one entry kind of text, written and read here ([`encode`], [`decode`]), so every log reads the same way.

use std::path::Path;

use anemnez_clock::Clock;
use hydramq_log::{Partition, Settings};
use hydramq_message::{Limits, Message, SymbolTable, Value, decode_message, encode_message_canonical};
use tokio::sync::{mpsc, oneshot};

#[cfg(test)]
#[path = "owned_tests.rs"]
mod tests;

type Job = Box<dyn FnOnce(&mut Partition) + Send>;

enum Ask {
    Run(Job),
    /// Drop the partition (its claim with it), then answer: every later ask is refused.
    Close(oneshot::Sender<()>),
}

/// A log's owner. Cloned handles share the one thread, which ends when the last handle drops or [`Owned::close`] is
/// asked.
#[derive(Clone)]
pub struct Owned {
    name: &'static str,
    asks: mpsc::UnboundedSender<Ask>,
}

impl Owned {
    /// Open (or create) the log at `<data>/<name>` under `settings`, and start its owner. A torn tail is cut back to
    /// its last whole batch by hydramq-log, and each cut said.
    ///
    /// # Errors
    /// The log's own, said whole: a second opener holds it, or the disk refused.
    pub fn open(data: &Path, name: &'static str, settings: Settings) -> Result<(Owned, Vec<String>), String> {
        let dir = data.join(name);
        std::fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        let opened = Partition::open(&dir, settings).map_err(|e| format!("open {}: {e}", dir.display()))?;
        let cuts = opened.cuts.iter().map(|cut| format!("{name}: a torn tail was cut: {cut:?}")).collect();
        let (asks, mut rx) = mpsc::unbounded_channel();
        let mut log = opened.partition;
        std::thread::Builder::new()
            .name(format!("{name}-log"))
            .spawn(move || {
                while let Some(ask) = rx.blocking_recv() {
                    match ask {
                        Ask::Run(job) => job(&mut log),
                        Ask::Close(answer) => {
                            drop(log);
                            let _ = answer.send(());
                            return;
                        }
                    }
                }
            })
            .map_err(|e| format!("start the {name} log's owner: {e}"))?;
        Ok((Owned { name, asks }, cuts))
    }

    /// Run `job` on the log's thread, and answer what it came to.
    ///
    /// # Errors
    /// The owner ended (the log was closed).
    pub async fn with<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Partition) -> T + Send + 'static,
    ) -> Result<T, String> {
        let (answer, answered) = oneshot::channel();
        let job: Job = Box::new(move |log| {
            let _ = answer.send(job(log));
        });
        self.asks.send(Ask::Run(job)).map_err(|_| self.ended())?;
        answered.await.map_err(|_| self.ended())
    }

    /// Close the log: answered once the partition and its claim are dropped, so it may be opened again at once.
    pub async fn close(&self) {
        let (answer, answered) = oneshot::channel();
        if self.asks.send(Ask::Close(answer)).is_ok() {
            let _ = answered.await;
        }
    }

    fn ended(&self) -> String {
        format!("{}: the log's owner ended", self.name)
    }
}

/// `text` as a log entry: a message of `kind`, its body the text.
///
/// # Errors
/// The message's encoding, said.
pub fn encode(kind: &str, text: &str) -> Result<Vec<u8>, String> {
    let message = Message { kind: Some(kind.into()), body: Some(Value::String(text.into())), ..Message::default() };
    encode_message_canonical(&message).map_err(|e| format!("encode: {e:?}"))
}

/// The text an entry of `kind` holds.
///
/// # Errors
/// An entry that isn't a `kind`, or has no text body, said.
pub fn decode(kind: &str, bytes: &[u8]) -> Result<String, String> {
    let table = SymbolTable::system();
    let message = decode_message(bytes, &Limits::default(), &table).map_err(|e| e.to_string())?;
    if message.kind.as_deref() != Some(kind) {
        return Err(format!("not a {kind}: {:?}", message.kind));
    }
    match message.body {
        Some(Value::String(text)) => Ok(text.into_owned()),
        other => Err(format!("a {kind} with no text body: {other:?}")),
    }
}

/// The wall time in Unix milliseconds, as a log entry's timestamp.
#[must_use]
pub fn wall_ms(clock: &Clock) -> i64 {
    i64::try_from(clock.now_wall().unix_nanos() / 1_000_000).unwrap_or(i64::MAX)
}
