//! The watch's host (CONNECTOR.md §4, v0.7; D m/72686, M m/72684): one watch machine run for one subscription over
//! three seams, shaped as the stream host is.
//!
//! - **[`Poll`]** is the vendor: one ask with the last record's bytes as its mark. The vendor reads its own statuses.
//! - **[`Registry`]** is the registry's chain: a conditional append (the tail seq it read, the Holder's fence) and a
//!   read of the tail for a record's id. A refused append is read by value, as the machine says.
//! - **[`Gates`]** is the binding's one rate machine, shared by its watches.
//!
//! A record is handed to the product only once the chain holds it: from `Recorded`, or a read that found `Ours`
//! (rules 5 and 8). One action per task, its answer back as an event; each ask and append is numbered, so an answer
//! to one given up on is dropped. Each call is timed out at [`inner`] of its bound, so the host's answer comes before
//! the machine's own deadline (rule 4). The one holder is the caller's; the chain's fence is the guard.

use std::sync::Arc;
use std::time::Duration;

use anemnez_clock::{Clock, Host};
use anemnez_connector::rate::{Gate, Signal};
use anemnez_connector::watch::{Action, At, Chain, Event, Said, State, Watch, WatchPolicy};
use tokio::sync::{mpsc, watch};

use crate::host::{Draws, sleep_for, wake_at};
pub use crate::idmap_host::Appended;
use crate::stream_host::{Answer, Sayings, inner};

/// The vendor's answer to one ask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    /// `record` is the facts and the next mark, encoded by the vendor and opaque to the host. `signal` is what the
    /// answer said of the rate, for the binding's gates.
    Answered {
        changed: bool,
        poll_interval: Option<Duration>,
        record: Vec<u8>,
        signal: Option<Signal>,
    },
    /// The vendor said wait: the gates take the signal, and the watch backs off.
    Throttled(Signal),
    Failed {
        why: String,
    },
    /// The subscription no longer answers to this binding.
    Gone {
        why: String,
    },
}

/// The vendor's half.
pub trait Poll: Send + Sync + 'static {
    /// One ask, with the last recorded record's bytes as its mark (empty before the first), within `bound`.
    fn ask<'a>(&'a self, mark: &'a [u8], bound: Duration) -> Answer<'a, Asked>;
}

/// The registry's chain, as the watch's host sees it. Records number from 1; the tail is the last record's seq.
pub trait Registry: Send + Sync + 'static {
    /// Append `bytes` as this watch's record `record`, only if the chain's tail is still `at` and no newer fence than
    /// `fence` stands. A refusal's `why` never carries the bytes.
    fn append<'a>(&'a self, record: u64, bytes: &'a [u8], at: u64, fence: u64, bound: Duration)
    -> Answer<'a, Appended>;
    /// What the chain holds for this watch's record `record`, by value: ours, absent, or a newer holder's (`Theirs`,
    /// which a fenced append reads as), with the chain's tail seq when read.
    fn tail(&self, record: u64, bound: Duration) -> Answer<'_, (Chain, u64)>;
}

/// The binding's rate machine.
pub trait Gates: Send + Sync + 'static {
    fn gate(&self, now: Host) -> Gate;
    fn answered(&self, now: Host, signal: &Signal);
}

/// Where the watch was left: its last record's number and bytes, and the chain's tail seq the caller read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resumed {
    pub recorded: u64,
    pub mark: Vec<u8>,
    pub at: u64,
}

/// A record the chain holds, handed to the product once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fact {
    pub record: u64,
    pub bytes: Vec<u8>,
}

/// What the watch has said (the newest, bounded, and a count) and its state, for Health and the binding's status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub said: Sayings,
    pub state: State,
}

/// The watch's host for one subscription.
pub struct WatchHost {
    stop: watch::Sender<bool>,
    seen: watch::Receiver<Seen>,
}

/// The seams and the clock one host runs over.
pub struct Seams {
    pub poll: Arc<dyn Poll>,
    pub registry: Arc<dyn Registry>,
    pub gates: Arc<dyn Gates>,
    pub clock: Clock,
    /// The Holder's term, carried by every append.
    pub fence: u64,
}

impl WatchHost {
    /// Start the watch from where it was left; the product reads its facts from the receiver, in order, once each.
    #[must_use]
    pub fn start(policy: WatchPolicy, resumed: Resumed, seams: Seams) -> (WatchHost, mpsc::UnboundedReceiver<Fact>) {
        let now = seams.clock.now_host();
        let machine = Watch::resume(policy, resumed.recorded, now);
        let (stop, stopped) = watch::channel(false);
        let (said, seen) = watch::channel(Seen { said: Sayings::default(), state: machine.state().clone() });
        let (facts, read) = mpsc::unbounded_channel();
        let run = Run { machine, seams: Arc::new(seams), resumed, facts, said };
        tokio::spawn(run.go(stopped));
        (WatchHost { stop, seen }, read)
    }

    /// What it has said, and where it stands.
    #[must_use]
    pub fn seen(&self) -> watch::Receiver<Seen> {
        self.seen.clone()
    }

    /// End the loop.
    pub fn stop(&self) {
        self.stop.send_replace(true);
    }
}

/// An answer from a task, numbered so a late one is dropped.
enum In {
    Asked { ask: u64, asked: Asked },
    Appended { append: u64, appended: Appended },
    Read { read: u64, found: Chain, tail: u64 },
}

struct Run {
    machine: Watch,
    seams: Arc<Seams>,
    /// The last recorded record and the chain's tail seq, as the host knows them.
    resumed: Resumed,
    facts: mpsc::UnboundedSender<Fact>,
    said: watch::Sender<Seen>,
}

/// What one run keeps between steps: the answers' channel, the numbers of the ask and append out, the facts in hand.
struct Loop {
    tx: mpsc::UnboundedSender<In>,
    draws: Draws,
    asks: u64,
    appends: u64,
    pending: Option<Vec<u8>>,
}

impl Run {
    async fn go(mut self, mut stopped: watch::Receiver<bool>) {
        let (tx, mut rx) = mpsc::unbounded_channel::<In>();
        let mut l = Loop { tx, draws: Draws::default(), asks: 0, appends: 0, pending: None };
        loop {
            let wake = wake_at(&self.seams.clock, self.machine.deadline());
            let input = tokio::select! {
                _ = stopped.wait_for(|stop| *stop) => return,
                input = rx.recv() => input,
                () = sleep_for(&self.seams.clock, wake) => None,
            };
            let now = self.seams.clock.now_host();
            let Some(event) = self.event_of(&mut l, input, now) else { continue };
            let at = At { now, gate: self.seams.gates.gate(now), jitter: l.draws.next() };
            let before = self.machine.recorded();
            let actions = self.machine.step(at, event);
            if self.machine.recorded() > before
                && let Some(bytes) = l.pending.take()
            {
                self.resumed.recorded = self.machine.recorded();
                self.resumed.mark.clone_from(&bytes);
                let _ = self.facts.send(Fact { record: self.resumed.recorded, bytes });
            }
            for action in actions {
                self.start(&mut l, action);
            }
            let state = self.machine.state().clone();
            let stopped_now = matches!(state, State::Stopped { .. });
            self.said.send_modify(|seen| seen.state = state);
            if stopped_now {
                return;
            }
        }
    }

    /// The machine's event for one answer, or none for an answer to an ask or append already given up on.
    fn event_of(&mut self, l: &mut Loop, input: Option<In>, now: Host) -> Option<Event> {
        Some(match input {
            None => Event::Tick,
            Some(In::Asked { ask, asked }) if ask == l.asks => match asked {
                Asked::Answered { changed, poll_interval, record, signal } => {
                    if let Some(signal) = signal {
                        self.seams.gates.answered(now, &signal);
                    }
                    l.pending = Some(record);
                    Event::Answered { changed, poll_interval }
                }
                Asked::Throttled(signal) => {
                    self.seams.gates.answered(now, &signal);
                    Event::Failed { why: "throttled".into() }
                }
                Asked::Failed { why } => Event::Failed { why },
                Asked::Gone { why } => Event::Gone { why },
            },
            Some(In::Appended { append, appended }) if append == l.appends => match appended {
                Appended::Recorded { seq } => {
                    self.resumed.at = seq;
                    Event::Recorded
                }
                Appended::Moved { tail } => {
                    self.resumed.at = tail;
                    Event::RecordRefused { why: "the chain's tail moved".into() }
                }
                Appended::Fenced => Event::RecordRefused { why: "a newer holder's fence stands".into() },
                Appended::Refused { why } => Event::RecordRefused { why },
                Appended::Unclear => Event::AppendUnclear,
            },
            Some(In::Read { read, found, tail }) => {
                self.resumed.at = self.resumed.at.max(tail);
                Event::ChainRead { read, found }
            }
            Some(In::Asked { .. } | In::Appended { .. }) => return None,
        })
    }

    /// Start one action as its own task; its answer comes back as an event.
    fn start(&self, l: &mut Loop, action: Action) {
        match action {
            Action::Ask { bound } => {
                l.asks += 1;
                let (seams, tx, mark, ask) = (self.seams.clone(), l.tx.clone(), self.resumed.mark.clone(), l.asks);
                tokio::spawn(async move {
                    let within = inner(bound);
                    let asked = seams.clock.timeout(within, seams.poll.ask(&mark, within)).await;
                    let asked = asked.unwrap_or_else(|_| Asked::Failed { why: "no answer within the bound".into() });
                    let _ = tx.send(In::Asked { ask, asked });
                });
            }
            Action::AppendFacts { record, bound } => {
                l.appends += 1;
                let bytes = l.pending.clone().unwrap_or_default();
                let (seams, tx, at, append) = (self.seams.clone(), l.tx.clone(), self.resumed.at, l.appends);
                tokio::spawn(async move {
                    let within = inner(bound);
                    let call = seams.registry.append(record, &bytes, at, seams.fence, within);
                    let appended = seams.clock.timeout(within, call).await.unwrap_or(Appended::Unclear);
                    let _ = tx.send(In::Appended { append, appended });
                });
            }
            Action::ReadChainTail { record, read, bound } => {
                let (seams, tx) = (self.seams.clone(), l.tx.clone());
                tokio::spawn(async move {
                    let within = inner(bound);
                    let found = seams.clock.timeout(within, seams.registry.tail(record, within)).await;
                    let (found, tail) = found.unwrap_or((Chain::Unclear, 0));
                    let _ = tx.send(In::Read { read, found, tail });
                });
            }
            Action::Say(said) => self.said.send_modify(|seen| seen.said.push(says(&said))),
        }
    }
}

/// A saying in words, for Health and the binding's status.
fn says(said: &Said) -> String {
    match said {
        Said::Failing { why, .. } => format!("failing: {why}"),
        Said::Answering => "answering".to_owned(),
        Said::Stopped { why } => format!("stopped: {why}"),
    }
}

#[cfg(test)]
#[path = "watch_host_tests.rs"]
mod tests;
