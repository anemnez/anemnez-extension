//! The watch machine's host (CONNECTOR.md §4): one subscription polled by the registry's holder alone, run as the
//! kernel says (placed by M m/82499; D m/82483 point 3).
//!
//! The decisions are `anemnez_connector::watch`'s: when to ask, when to record, how an unanswered append is settled by
//! reading the chain, when to back off and when to stop. This only does the I/O, each action started as its own task,
//! its answer back as an event, the one deadline re-armed after every step (house rule 1). Nothing here decides what an
//! answer means.
//!
//! - **The vendor's half is [`Poll`]**: one ask from the last recorded `mark` (an ETag, a cursor, Telegram's next
//!   `update_id`). A conditional poll (GitHub's, Jira's) has a period; a long-poll (Telegram's `getUpdates`, D m/78158
//!   ruling 1) has period 0 and holds its vendor `timeout` inside the bound it is handed, so the vendor answers first.
//! - **The product's half is [`Records`]**: the chain's conditional append (its `at` and the Holder's fence, §3) and its
//!   tail read, by value. An append that goes unanswered is settled by reading the chain for that record, never by
//!   asking the vendor again (rule 5), so a fact is never said twice and none is lost.
//! - **The mark moves only once its record is on the chain.** An answer's facts and new mark are held in the host
//!   between the ask and the record landing (by the append's answer or by the chain read finding it ours), and the next
//!   ask carries the new mark only then. A crash, a lost answer or a new holder asks again from the last recorded mark,
//!   and the vendor answers the same facts again, never fewer.
//! - **Nested bounds, the inner shorter** (rule 4): each vendor call and each chain call is handed [`inner`] of the
//!   machine's bound and timed out at the bound, so the host answers before the kernel's own deadline.
//! - **A late answer is dropped by its serial.** The kernel numbers its chain reads; the host numbers each ask and
//!   append it starts, so an answer to one already given up on never reaches the machine as the current one's.
//! - **Rate**: every ask is gated by the rate machine (§2), taught by each answer's [`Signal`].
//! - **One holder per credential** is the caller's ([`WatchHost::start`] under `anemnez-swarm-client`'s Holder, §4/§5a;
//!   M's [one-holder-is-the-helper]): this host assumes it holds the watch and never checks. The chain's fenced append
//!   is the guard, and a deposed holder stops, said by name.

use std::sync::Arc;
use std::time::Duration;

use anemnez_clock::Clock;
use anemnez_connector::rate::{Rate, RatePolicy, Signal};
use anemnez_connector::watch::{Action, At, Chain, Event, Said, State, Watch, WatchPolicy};
use tokio::sync::{mpsc, watch};

use crate::Client;
pub use crate::stream_host::{Answer, Sayings, inner};

/// What one ask came to, as the vendor's adapter reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Polled {
    /// New facts since `mark`: `facts` to record whole, and the mark the next ask starts from once they are recorded.
    Changed { facts: String, mark: String, poll_interval: Option<Duration>, signal: Signal },
    /// Nothing new (a 304; a long-poll that timed out empty).
    Unchanged { poll_interval: Option<Duration>, signal: Signal },
    /// No answer to trust: an outage, a 5xx, a limit. Never a fact; asked again on Backoff.
    Failed { why: String, signal: Signal },
    /// The subscription no longer answers to this binding (a 404; a 401 to a token that won't change): stops.
    Gone { why: String },
}

/// The vendor's half: one ask.
pub trait Poll: Send + Sync + 'static {
    /// Ask from `mark` (none: from the start) through `client`, within `bound`.
    fn ask<'a>(&'a self, client: &'a Client, mark: Option<&'a str>, bound: Duration) -> Answer<'a, Polled>;
}

/// What a conditional append came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Appended {
    /// The chain holds the record.
    Recorded,
    /// The chain refused it (its tail moved, or a newer fence): read by value next, never taken as lost.
    Refused { why: String },
    /// Unanswered: a timeout, a lost connection.
    Unclear,
}

/// The product's half: the chain the facts are recorded on.
pub trait Records: Send + Sync + 'static {
    /// Append `facts` and `mark` as record `record`, conditionally (the chain's `at` and the Holder's fence), within
    /// `bound`.
    fn append<'a>(&'a self, record: u64, facts: &'a str, mark: &'a str, bound: Duration) -> Answer<'a, Appended>;
    /// What the chain's tail holds for record `record`, within `bound`, by value.
    fn read<'a>(&'a self, record: u64, bound: Duration) -> Answer<'a, Chain>;
}

/// Where a watch resumes: the last record the chain holds for it, and the mark that record carried.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resumed {
    pub recorded: u64,
    pub mark: Option<String>,
}

/// What the host held after its last step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub state: State,
    /// The last record on the chain, and the mark the next ask carries.
    pub recorded: u64,
    pub mark: Option<String>,
    /// What the machine said: the newest, and a count.
    pub said: Sayings,
}

/// A running host. Dropping it stops the watch as [`WatchHost::stop`] does.
pub struct WatchHost {
    tx: mpsc::UnboundedSender<In>,
    seen: watch::Receiver<Seen>,
}

impl WatchHost {
    /// Run one subscription's watch on the current tokio runtime, from `resumed`: asked through `poll` and `client`,
    /// recorded on `records`, gated by a rate machine under `rate`.
    #[must_use]
    pub fn start(
        policy: WatchPolicy,
        rate: RatePolicy,
        poll: Arc<dyn Poll>,
        records: Arc<dyn Records>,
        client: Client,
        clock: Clock,
        resumed: Resumed,
    ) -> WatchHost {
        let machine = Watch::resume(policy, resumed.recorded, clock.now_host());
        let first = Seen {
            state: machine.state().clone(),
            recorded: machine.recorded(),
            mark: resumed.mark.clone(),
            said: Sayings::default(),
        };
        let (seen_tx, seen) = watch::channel(first);
        let (tx, rx) = mpsc::unbounded_channel();
        let io = Io { poll, records, client, clock, tx: tx.clone() };
        let held = Held { mark: resumed.mark, ..Held::default() };
        tokio::spawn(run(machine, Rate::new(rate), held, io, rx, seen_tx));
        WatchHost { tx, seen }
    }

    /// What the host held after its last step, and a receiver to await the next.
    #[must_use]
    pub fn seen(&self) -> watch::Receiver<Seen> {
        self.seen.clone()
    }

    /// Ask nothing more: the lease is lost or the instance drains. An action already started may still answer; it is
    /// dropped.
    pub fn stop(&self) {
        let _ = self.tx.send(In::Stop);
    }
}

impl Drop for WatchHost {
    fn drop(&mut self) {
        self.stop();
    }
}

/// What reaches the loop.
enum In {
    /// Ask number `ask` came to this.
    Asked {
        ask: u64,
        polled: Polled,
    },
    /// Append number `append` came to this.
    Appended {
        append: u64,
        appended: Appended,
    },
    /// The kernel's chain read `read` found this.
    Read {
        read: u64,
        found: Chain,
    },
    Stop,
}

#[derive(Clone)]
struct Io {
    poll: Arc<dyn Poll>,
    records: Arc<dyn Records>,
    client: Client,
    clock: Clock,
    tx: mpsc::UnboundedSender<In>,
}

/// What the host holds that the kernel never does.
#[derive(Default)]
struct Held {
    /// The mark the next ask carries: the last recorded one.
    mark: Option<String>,
    /// An answer's facts and new mark, held until their record lands.
    pending: Option<(String, String)>,
    /// The ask and the append whose answers are current; any other's are late and dropped.
    ask: u64,
    append: u64,
}

/// The host loop: one event at a time into the machine, each action started, the deadline re-armed.
async fn run(
    mut machine: Watch,
    mut rate: Rate,
    mut held: Held,
    io: Io,
    mut rx: mpsc::UnboundedReceiver<In>,
    seen: watch::Sender<Seen>,
) {
    let mut said = Sayings::default();
    let mut draws = crate::host::Draws::default();
    loop {
        let deadline = [machine.deadline(), rate.deadline()].into_iter().flatten().min();
        let wake = crate::host::wake_at(&io.clock, deadline);
        let event = tokio::select! {
            got = rx.recv() => match got {
                None | Some(In::Stop) => return,
                Some(In::Asked { ask, polled }) => {
                    if ask != held.ask {
                        continue;
                    }
                    let now = io.clock.now_host();
                    match polled {
                        Polled::Changed { facts, mark, poll_interval, signal } => {
                            rate.answered(now, &signal, draws.next());
                            held.pending = Some((facts, mark));
                            Event::Answered { changed: true, poll_interval }
                        }
                        Polled::Unchanged { poll_interval, signal } => {
                            rate.answered(now, &signal, draws.next());
                            Event::Answered { changed: false, poll_interval }
                        }
                        Polled::Failed { why, signal } => {
                            rate.answered(now, &signal, draws.next());
                            Event::Failed { why }
                        }
                        Polled::Gone { why } => Event::Gone { why },
                    }
                }
                Some(In::Appended { append, appended }) => {
                    if append != held.append {
                        continue;
                    }
                    match appended {
                        Appended::Recorded => Event::Recorded,
                        Appended::Refused { why } => Event::RecordRefused { why },
                        Appended::Unclear => Event::AppendUnclear,
                    }
                }
                Some(In::Read { read, found }) => Event::ChainRead { read, found },
            },
            () = crate::host::sleep_for(&io.clock, wake) => Event::Tick,
        };
        let now = io.clock.now_host();
        rate.tick(now);
        let before = machine.recorded();
        let at = At { now, gate: rate.may_send(now), jitter: draws.next() };
        for action in machine.step(at, event) {
            match action {
                Action::Ask { bound } => {
                    held.ask += 1;
                    ask(&io, held.ask, held.mark.clone(), bound);
                }
                Action::AppendFacts { record, bound } => {
                    held.append += 1;
                    match &held.pending {
                        Some((facts, mark)) => append(&io, held.append, record, facts.clone(), mark.clone(), bound),
                        // The kernel appends only facts an answer handed in: none held is the host's bug, said and
                        // left to the kernel's deadline, which reads the chain by value.
                        None => tracing::error!(record, "an append with no facts held: anemnez-connector-host's bug"),
                    }
                }
                Action::ReadChainTail { record, read, bound } => read_tail(&io, record, read, bound),
                Action::Say(saying) => {
                    let why = match saying {
                        Said::Failing { why, .. } => format!("failing: {why}"),
                        Said::Answering => "answering again".to_owned(),
                        Said::Stopped { why } => format!("stopped: {why}"),
                    };
                    tracing::warn!(target: "anemnez_connector_host::watch_host", %why, "the watch");
                    said.push(why);
                }
            }
        }
        // The record landed (by its append's answer, or the chain read found it ours): the next ask starts past it.
        if machine.recorded() > before
            && let Some((_, mark)) = held.pending.take()
        {
            held.mark = Some(mark);
        }
        seen.send_replace(Seen {
            state: machine.state().clone(),
            recorded: machine.recorded(),
            mark: held.mark.clone(),
            said: said.clone(),
        });
    }
}

// Each action's bound is fixed here, as the machine steps, never when its task first runs: a clock that moves in
// between would push the host's bound past the kernel's deadline (M's [bound-fixed-at-the-step], m/83367).

fn ask(io: &Io, serial: u64, mark: Option<String>, bound: Duration) {
    let io = io.clone();
    let deadline = io.clock.now_mono() + bound;
    tokio::spawn(async move {
        let asked = io.poll.ask(&io.client, mark.as_deref(), inner(bound));
        let polled = match io.clock.timeout_at(deadline, asked).await {
            Ok(polled) => polled,
            Err(_) => {
                Polled::Failed { why: format!("the ask passed its bound of {bound:?}"), signal: Signal::default() }
            }
        };
        let _ = io.tx.send(In::Asked { ask: serial, polled });
    });
}

fn append(io: &Io, serial: u64, record: u64, facts: String, mark: String, bound: Duration) {
    let io = io.clone();
    let deadline = io.clock.now_mono() + bound;
    tokio::spawn(async move {
        let appending = io.records.append(record, &facts, &mark, inner(bound));
        let appended = io.clock.timeout_at(deadline, appending).await.unwrap_or(Appended::Unclear);
        let _ = io.tx.send(In::Appended { append: serial, appended });
    });
}

fn read_tail(io: &Io, record: u64, read: u64, bound: Duration) {
    let io = io.clone();
    let deadline = io.clock.now_mono() + bound;
    tokio::spawn(async move {
        let reading = io.records.read(record, inner(bound));
        let found = io.clock.timeout_at(deadline, reading).await.unwrap_or(Chain::Unclear);
        let _ = io.tx.send(In::Read { read, found });
    });
}

#[cfg(test)]
#[path = "watch_host_tests.rs"]
mod tests;
