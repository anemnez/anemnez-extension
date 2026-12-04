//! The stream machine's host (CONNECTOR.md §5a): one bot's long-lived socket, run as the kernel says.
//!
//! The decisions are `anemnez_connector::stream`'s: when to ask, open, keep, ack and close. This only does the I/O,
//! each action started as its own task, its answer back as an event, the one deadline re-armed after every step
//! (house rule 1). Nothing here decides what an answer means.
//!
//! What a vendor's frames mean is its own, behind [`Vendor`]: Slack's Socket Mode is one adapter (ask
//! `apps.connections.open`, read `events_api` and `disconnect`, write an ack by `envelope_id`). The inbox log the
//! envelopes are kept in is the product's own, behind [`Inbox`]: append by key, idempotent.
//!
//! - **Nested bounds, the inner shorter** (rule 4; D m/72109): an append is timed out at [`inner`] of the keep's
//!   bound, so the host answers `KeepFailed` before the kernel drops the entry, and a late append never lands
//!   unacked by the host's own clock. An ask's vendor call gets [`inner`] of the ask's bound for the same reason.
//! - **An ack goes on its socket or nowhere** (D's must [an-ack-goes-on-its-socket]): each socket has its own task;
//!   an ack is handed to that task only, and a closed socket's acks are dropped, said by the kernel.
//! - **One holder per bot** is the caller's ([`StreamHost::start`] under `anemnez-swarm-client`'s Holder; D's must
//!   [one-socket-holder]): this host assumes it holds the bot's socket and never checks.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use anemnez_clock::Clock;
use anemnez_connector::stream::{Action, Event, Failure, Held, Live, Phase, Stream as Machine, StreamPolicy};
use tokio::sync::{mpsc, watch};
use tokio::task::AbortHandle;

use crate::Client;
use crate::stream::{Frame, Opening, Stream, StreamRequest};

/// How long one ack's send may take: an ack past the vendor's window is retried by the vendor, so this only keeps a
/// stuck send from holding the socket's task.
pub const SEND_WITHIN: Duration = Duration::from_secs(2);

/// A vendor's ask that failed, said whole, and whether asking again can help.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskFailure {
    pub why: String,
    pub failure: Failure,
}

/// What a vendor reads a text frame as.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Said {
    /// A frame that asks for an ack: kept by `key` (the vendor's event id, else its envelope id), `body` appended
    /// whole.
    Envelope { envelope: String, key: String, body: String },
    /// The vendor says this socket will close soon (Slack's `disconnect`).
    Retiring,
    /// Anything else (Slack's `hello`): progress only.
    Other,
}

/// A boxed future, as the vendor and inbox seams answer.
pub type Answer<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What a vendor's stream means: the adapter's half.
pub trait Vendor: Send + Sync + 'static {
    /// Ask the vendor for a single-use stream URL through `client`, within `bound`.
    fn ask<'a>(&'a self, client: &'a Client, bound: Duration) -> Answer<'a, Result<String, AskFailure>>;
    /// The open for `url`, within `bound`: the vendor's `max_frame` and any headers it needs.
    fn request(&self, url: String, bound: Duration) -> StreamRequest;
    /// What a text frame says.
    fn read(&self, text: &str) -> Said;
    /// The frame that acks `envelope`.
    fn ack(&self, envelope: &str) -> String;
}

/// The product's inbox log: append by key, idempotent.
pub trait Inbox: Send + Sync + 'static {
    /// Append `body` by `key`: `New` when written now, `AlreadyHeld` when the key was there.
    fn keep<'a>(&'a self, key: &'a str, body: &'a str) -> Answer<'a, Result<Held, String>>;
}

/// The bound an inner call gets inside `outer`: three quarters, so it ends first (rule 4).
#[must_use]
pub fn inner(outer: Duration) -> Duration {
    outer.saturating_sub(outer / 4)
}

/// How many of the machine's sayings the host keeps to publish, the newest (D's must [what-is-said-is-bounded]).
pub const SAID_KEPT: usize = 64;

/// The newest [`SAID_KEPT`] sayings, and how many there have been.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sayings {
    /// The newest, oldest first.
    pub newest: std::collections::VecDeque<String>,
    /// Every saying since the host started.
    pub total: u64,
}

impl Sayings {
    pub(crate) fn push(&mut self, why: String) {
        if self.newest.len() == SAID_KEPT {
            self.newest.pop_front();
        }
        self.newest.push_back(why);
        self.total += 1;
    }
}

/// What the host held after its last step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub phase: Phase,
    pub live: Option<Live>,
    /// The sockets whose tasks are running, by number.
    pub open: Vec<u64>,
    /// What the machine said: the newest, and a count.
    pub said: Sayings,
}

/// A running host. Dropping it stops the bot's stream as [`StreamHost::stop`] does.
pub struct StreamHost {
    tx: mpsc::UnboundedSender<In>,
    seen: watch::Receiver<Seen>,
}

impl StreamHost {
    /// Run one bot's stream on the current tokio runtime: asked through `vendor` and `client`, kept in `inbox`.
    #[must_use]
    pub fn start(
        policy: StreamPolicy,
        vendor: Arc<dyn Vendor>,
        inbox: Arc<dyn Inbox>,
        client: Client,
        clock: Clock,
    ) -> StreamHost {
        let machine = Machine::new(policy, clock.now_host());
        let first =
            Seen { phase: machine.phase().clone(), live: machine.live(), open: Vec::new(), said: Sayings::default() };
        let (seen_tx, seen) = watch::channel(first);
        let (tx, rx) = mpsc::unbounded_channel();
        let io = Io { vendor, inbox, client, clock, tx: tx.clone() };
        tokio::spawn(run(machine, io, rx, seen_tx));
        StreamHost { tx, seen }
    }

    /// What the host held after its last step, and a receiver to await the next.
    #[must_use]
    pub fn seen(&self) -> watch::Receiver<Seen> {
        self.seen.clone()
    }

    /// The cause of a refusal changed (a new token version, a person's clear): the machine may ask again.
    pub fn cleared(&self) {
        let _ = self.tx.send(In::Event(Event::Cleared));
    }

    /// Close every socket and ask nothing more.
    pub fn stop(&self) {
        let _ = self.tx.send(In::Event(Event::Stop));
    }
}

impl Drop for StreamHost {
    fn drop(&mut self) {
        self.stop();
    }
}

/// What reaches the loop: a machine event, or one that carries what the machine never holds (an open stream, an
/// envelope's body).
enum In {
    Event(Event),
    Opened { socket: u64, stream: Box<Stream> },
    Envelope { socket: u64, envelope: String, key: String, body: String },
}

/// The host's I/O: what each started action needs.
#[derive(Clone)]
struct Io {
    vendor: Arc<dyn Vendor>,
    inbox: Arc<dyn Inbox>,
    client: Client,
    clock: Clock,
    tx: mpsc::UnboundedSender<In>,
}

/// One socket's task: its acks go in, and only to it.
struct Socket {
    acks: mpsc::UnboundedSender<String>,
    task: AbortHandle,
}

impl Drop for Socket {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The host loop: one event at a time into the machine, each action started, the deadline re-armed.
async fn run(mut machine: Machine, io: Io, mut rx: mpsc::UnboundedReceiver<In>, seen: watch::Sender<Seen>) {
    let mut sockets: BTreeMap<u64, Socket> = BTreeMap::new();
    let mut said = Sayings::default();
    let mut draws = crate::host::Draws::default();
    loop {
        let wake = crate::host::wake_at(&io.clock, machine.deadline());
        // An envelope's body, held for the step it came with: taken by that step's Keep, dropped otherwise.
        let mut body: Option<String> = None;
        let event = tokio::select! {
            got = rx.recv() => match got {
                // Every handle is gone and its Drop said Stop first; nothing is left to run for.
                None => return,
                Some(In::Event(event)) => event,
                Some(In::Opened { socket, stream }) => {
                    sockets.insert(socket, socket_task(socket, *stream, &io));
                    Event::Opened { socket }
                }
                Some(In::Envelope { socket, envelope, key, body: whole }) => {
                    body = Some(whole);
                    Event::Envelope { socket, envelope, key }
                }
            },
            () = crate::host::sleep_for(&io.clock, wake) => Event::Tick,
        };
        let stopping = matches!(event, Event::Stop);
        let now = io.clock.now_host();
        for action in machine.step(now, draws.next(), event) {
            match action {
                Action::Ask { bound, attempt } => ask(&io, bound, attempt),
                Action::Open { url, bound, socket } => open(&io, url, bound, socket),
                Action::Keep { socket, envelope, key, bound } => {
                    keep(&io, socket, envelope, key, body.take(), bound);
                }
                Action::Ack { socket, envelope } => {
                    if let Some(open) = sockets.get(&socket) {
                        let _ = open.acks.send(io.vendor.ack(&envelope));
                    }
                }
                Action::Close { socket } => {
                    sockets.remove(&socket);
                }
                Action::Say { why } => {
                    tracing::warn!(target: "anemnez_connector_host::stream_host", %why, "the bot's stream");
                    said.push(why);
                }
            }
        }
        seen.send_replace(Seen {
            phase: machine.phase().clone(),
            live: machine.live(),
            open: sockets.keys().copied().collect(),
            said: said.clone(),
        });
        if stopping {
            sockets.clear();
            return;
        }
    }
}

fn ask(io: &Io, bound: Duration, attempt: u64) {
    let io = io.clone();
    tokio::spawn(async move {
        let answer = io.clock.timeout(bound, io.vendor.ask(&io.client, inner(bound))).await;
        let event = match answer {
            Ok(Ok(url)) => Event::Asked { attempt, url },
            Ok(Err(AskFailure { why, failure })) => Event::AskFailed { attempt, why, failure },
            Err(_) => Event::AskFailed {
                attempt,
                why: format!("the ask passed its bound of {bound:?}"),
                failure: Failure::Transient,
            },
        };
        let _ = io.tx.send(In::Event(event));
    });
}

fn open(io: &Io, url: String, bound: Duration, socket: u64) {
    let io = io.clone();
    tokio::spawn(async move {
        let request = io.vendor.request(url, bound);
        let said = match io.client.stream(request).await {
            Opening::Open(stream) => In::Opened { socket, stream: Box::new(stream) },
            // A URL off the list, or a redirect: the vendor hands back the same host again, so asking can't help.
            Opening::Refused(refused) => {
                In::Event(Event::OpenFailed { socket, why: refused.fix(), failure: Failure::Refused })
            }
            Opening::NotOpened { why } | Opening::Unclear { why } => {
                In::Event(Event::OpenFailed { socket, why, failure: Failure::Transient })
            }
        };
        let _ = io.tx.send(said);
    });
}

fn keep(io: &Io, socket: u64, envelope: String, key: String, body: Option<String>, bound: Duration) {
    let io = io.clone();
    tokio::spawn(async move {
        let event = append(io.inbox.as_ref(), &io.clock, socket, envelope, &key, body, bound).await;
        let _ = io.tx.send(In::Event(event));
    });
}

/// One append and its answer, within [`inner`] of the keep's bound. A Keep with no body held fails by name and never
/// reaches the inbox: an empty body appended by the real key would make every redelivery AlreadyHeld, acked, and the
/// event gone for good (D's must [a-missing-body-is-never-appended]).
async fn append(
    inbox: &dyn Inbox,
    clock: &Clock,
    socket: u64,
    envelope: String,
    key: &str,
    body: Option<String>,
    bound: Duration,
) -> Event {
    let Some(body) = body else {
        return Event::KeepFailed { socket, envelope, why: "no body held for this keep".into() };
    };
    let within = inner(bound);
    match clock.timeout(within, inbox.keep(key, &body)).await {
        Ok(Ok(held)) => Event::Kept { socket, envelope, held },
        Ok(Err(why)) => Event::KeepFailed { socket, envelope, why },
        Err(_) => Event::KeepFailed { socket, envelope, why: format!("the append passed {within:?}") },
    }
}

/// One socket's task: every frame in said to the loop (progress first, then what the vendor reads it as), and every
/// ack handed to it sent on it alone. It ends when the stream is over or the loop drops it.
fn socket_task(socket: u64, mut stream: Stream, io: &Io) -> Socket {
    let (acks, mut out) = mpsc::unbounded_channel::<String>();
    let io = io.clone();
    let task = tokio::spawn(async move {
        loop {
            let said = tokio::select! {
                frame = stream.next() => match frame {
                    Frame::Text(text) => {
                        let _ = io.tx.send(In::Event(Event::Progress { socket }));
                        match io.vendor.read(&text) {
                            Said::Envelope { envelope, key, body } => Some(In::Envelope { socket, envelope, key, body }),
                            Said::Retiring => Some(In::Event(Event::Retiring { socket })),
                            Said::Other => None,
                        }
                    }
                    Frame::Progress => Some(In::Event(Event::Progress { socket })),
                    Frame::TooLarge { why } | Frame::Closed { why } => {
                        let _ = io.tx.send(In::Event(Event::Closed { socket, why }));
                        return;
                    }
                },
                ack = out.recv() => match ack {
                    None => return,
                    Some(ack) => match io.clock.timeout(SEND_WITHIN, stream.send(ack)).await {
                        Ok(Ok(())) => None,
                        Ok(Err(why)) => {
                            let _ = io.tx.send(In::Event(Event::Closed { socket, why }));
                            return;
                        }
                        Err(_) => {
                            let why = format!("an ack's send passed {SEND_WITHIN:?}");
                            let _ = io.tx.send(In::Event(Event::Closed { socket, why }));
                            return;
                        }
                    },
                },
            };
            if let Some(said) = said {
                let _ = io.tx.send(said);
            }
        }
    });
    Socket { acks, task: task.abort_handle() }
}

#[cfg(test)]
#[path = "stream_host_tests.rs"]
mod tests;
