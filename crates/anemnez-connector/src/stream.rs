//! stream: one long-lived vendor socket per bot (CONNECTOR.md §5a, approved by D m/70456; the framing crate by M).
//!
//! The host asks the vendor for a stream URL, opens it through the client's stream face, appends each envelope to its
//! durable inbox log by key, and acks on the envelope's own socket. This decides when to ask, open, keep, ack, close and
//! say. Every instant is Host (rule 3). A socket is named by the attempt whose URL opened it, so a late answer for an
//! attempt given up on opens nothing and acks nothing.
//!
//! The dedupe is the inbox log's ([the-inbox-is-the-dedupe]): `Keep` is idempotent by key on the host's side, and the
//! seen set here is only a bounded cache that saves an append.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

use anemnez_clock::{Backoff, Host};

/// Slack's Socket Mode ack window: an envelope not acked within it is retried (Slack's Socket Mode docs). The outer
/// bound every keep sits inside (D's should [the-bound-is-inside-the-vendors], m/72049).
pub const SLACK_ACK_WINDOW: Duration = Duration::from_secs(3);

/// Slack's keep bound: the append and its ack inside the ack window, with room for the ack's own write.
pub const SLACK_KEEP_BOUND: Duration = Duration::from_secs(2);

const _: () =
    assert!(SLACK_KEEP_BOUND.as_millis() < SLACK_ACK_WINDOW.as_millis(), "a keep outlives Slack's ack window");

/// How a bot's stream is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamPolicy {
    /// One ask for a stream URL (Slack's `apps.connections.open`).
    pub ask_bound: Duration,
    /// One open: the dial, TLS and the handshake.
    pub open_bound: Duration,
    /// A stream with no frame or ping in for this long is closed: above the vendor's ping interval.
    pub silence: Duration,
    /// One append to the inbox log: past it, the entry is dropped and said, never acked, and the vendor redelivers
    /// (D's should [keep-is-bounded], m/71651). Under the vendor's own ack window, held there by a const assert per
    /// vendor, so the kernel drops before the vendor has given up on the ack.
    pub keep_bound: Duration,
    pub backoff: Backoff,
    /// The most keys the seen cache holds, the newest kept.
    pub seen: usize,
}

impl StreamPolicy {
    /// Slack's Socket Mode, as §5a says: a two-minute silence bound and ten thousand keys.
    #[must_use]
    pub fn slack() -> StreamPolicy {
        StreamPolicy {
            ask_bound: Duration::from_secs(20),
            open_bound: Duration::from_secs(20),
            silence: Duration::from_secs(120),
            keep_bound: SLACK_KEEP_BOUND,
            backoff: Backoff {
                initial: Duration::from_secs(1),
                factor: 2,
                max: Duration::from_secs(120),
                jitter_permille: 200,
            },
            seen: 10_000,
        }
    }
}

/// Why an ask or an open failed, as the host read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Asked again on Backoff.
    Transient,
    /// Named (a revoked token, a 401 or 403 to the ask, a host off the list): never asked again until `Cleared`.
    Refused,
}

/// What the inbox log answered to an append by key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    /// Appended now.
    New,
    /// Already in the log: nothing was written.
    AlreadyHeld,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Tick,
    /// Ask `attempt` answered with a single-use stream URL.
    Asked {
        attempt: u64,
        url: String,
    },
    AskFailed {
        attempt: u64,
        why: String,
        failure: Failure,
    },
    /// The socket opened from ask `socket`'s URL is open.
    Opened {
        socket: u64,
    },
    OpenFailed {
        socket: u64,
        why: String,
        failure: Failure,
    },
    /// A frame or a ping came in on `socket`.
    Progress {
        socket: u64,
    },
    /// A frame on `socket` that asks for an ack, kept by `key` (`event_id`, else `envelope_id`: [no-id-is-named]).
    Envelope {
        socket: u64,
        envelope: String,
        key: String,
    },
    /// The host's append of `envelope` by its key answered.
    Kept {
        socket: u64,
        envelope: String,
        held: Held,
    },
    /// The append failed: no ack, so the vendor redelivers it.
    KeepFailed {
        socket: u64,
        envelope: String,
        why: String,
    },
    /// The vendor says `socket` will close soon (Slack's `disconnect`, `refresh_requested` or `warning`).
    Retiring {
        socket: u64,
    },
    Closed {
        socket: u64,
        why: String,
    },
    /// The cause of a refusal changed: a new Ladon version of the bot's or app's token, or a person's clear.
    Cleared,
    /// The host is stopping: close everything, ask nothing more.
    Stop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Ask the vendor for a stream URL, bounded; answered by `Asked` or `AskFailed` naming `attempt`.
    Ask {
        bound: Duration,
        attempt: u64,
    },
    /// Open `url` through the stream face, bounded; answered by `Opened` or `OpenFailed` naming `socket`.
    Open {
        url: String,
        bound: Duration,
        socket: u64,
    },
    /// Append `envelope` to the inbox log by `key`, idempotent by key, bounded; answered by `Kept` or `KeepFailed`. An
    /// answer past `bound` finds the entry gone and acks nothing.
    Keep {
        socket: u64,
        envelope: String,
        key: String,
        bound: Duration,
    },
    /// Ack `envelope` on `socket`, its own.
    Ack {
        socket: u64,
        envelope: String,
    },
    Close {
        socket: u64,
    },
    /// Said once (rule 15).
    Say {
        why: String,
    },
}

/// What the machine is doing toward a socket to use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Asking again at `next` (on Backoff, or at once).
    Idle {
        next: Host,
    },
    Asking {
        deadline: Host,
    },
    Opening {
        socket: u64,
        deadline: Host,
    },
    /// The open socket is the one in use, and nothing else is in flight.
    Steady,
    /// Said, and nothing asked until `Cleared`.
    Refused {
        why: String,
    },
    Stopped,
}

/// The socket in use, and when its silence closes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Live {
    pub socket: u64,
    pub silent_at: Host,
}

/// The stream machine, one per bot.
#[derive(Clone, Debug)]
pub struct Stream {
    policy: StreamPolicy,
    phase: Phase,
    /// The socket open (during a handover, the retiring one, until the new one opens).
    live: Option<Live>,
    /// The number of the last ask started; a socket is named by its ask.
    attempt: u64,
    /// Failures in a row, for the Backoff.
    streak: u32,
    /// Appends in flight, by the socket and envelope they came on.
    keeping: BTreeMap<(u64, String), (String, Host)>,
    /// The newest keys kept: a cache that saves an append, never the dedupe.
    seen: BTreeSet<String>,
    order: VecDeque<String>,
}

impl Stream {
    /// A bot's machine, asking at `now`.
    #[must_use]
    pub fn new(policy: StreamPolicy, now: Host) -> Stream {
        Stream {
            policy,
            phase: Phase::Idle { next: now },
            live: None,
            attempt: 0,
            streak: 0,
            keeping: BTreeMap::new(),
            seen: BTreeSet::new(),
            order: VecDeque::new(),
        }
    }

    #[must_use]
    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    #[must_use]
    pub fn live(&self) -> Option<Live> {
        self.live
    }

    /// When this machine next needs a `Tick`.
    #[must_use]
    pub fn deadline(&self) -> Option<Host> {
        let phase = match self.phase {
            Phase::Idle { next } => Some(next),
            Phase::Asking { deadline } | Phase::Opening { deadline, .. } => Some(deadline),
            Phase::Steady | Phase::Refused { .. } | Phase::Stopped => None,
        };
        let silent = self.live.map(|l| l.silent_at);
        let keep = self.keeping.values().map(|(_, deadline)| *deadline).min();
        [phase, silent, keep].into_iter().flatten().min()
    }

    /// One event at `now`, with the host's random draw for the Backoff.
    pub fn step(&mut self, now: Host, jitter: u32, event: Event) -> Vec<Action> {
        let mut actions = Vec::new();
        match event {
            Event::Tick => self.tick(&mut actions, now, jitter),
            Event::Asked { attempt, url } => {
                if matches!(self.phase, Phase::Asking { .. }) && attempt == self.attempt {
                    let deadline = now.plus(self.policy.open_bound);
                    self.phase = Phase::Opening { socket: attempt, deadline };
                    actions.push(Action::Open { url, bound: self.policy.open_bound, socket: attempt });
                }
            }
            Event::AskFailed { attempt, why, failure } => {
                if matches!(self.phase, Phase::Asking { .. }) && attempt == self.attempt {
                    self.failed(&mut actions, now, jitter, why, failure);
                }
            }
            Event::Opened { socket } => self.opened(&mut actions, now, socket),
            Event::OpenFailed { socket, why, failure } => {
                if self.opening() == Some(socket) {
                    self.failed(&mut actions, now, jitter, why, failure);
                }
            }
            Event::Progress { socket } => self.progress(now, socket),
            Event::Envelope { socket, envelope, key } => self.envelope(&mut actions, now, socket, envelope, key),
            Event::Kept { socket, envelope, held: _ } => self.kept(&mut actions, socket, envelope),
            Event::KeepFailed { socket, envelope, why } => {
                if self.keeping.remove(&(socket, envelope.clone())).is_some() {
                    actions.push(Action::Say {
                        why: format!("envelope {envelope} wasn't kept ({why}): not acked, so the vendor redelivers it"),
                    });
                }
            }
            Event::Retiring { socket } => {
                if self.phase == Phase::Steady && self.is_live(socket) {
                    self.ask(&mut actions, now);
                }
            }
            Event::Closed { socket, why } => {
                if self.is_live(socket) {
                    self.live = None;
                    if self.phase == Phase::Steady {
                        self.wait(now, jitter);
                    }
                } else if self.opening() == Some(socket) {
                    self.failed(&mut actions, now, jitter, why, Failure::Transient);
                }
            }
            Event::Cleared => {
                if matches!(self.phase, Phase::Refused { .. }) {
                    self.streak = 0;
                    self.phase = Phase::Idle { next: now };
                }
            }
            Event::Stop => {
                if let Some(socket) = self.opening() {
                    actions.push(Action::Close { socket });
                }
                if let Some(live) = self.live.take() {
                    actions.push(Action::Close { socket: live.socket });
                }
                self.phase = Phase::Stopped;
            }
        }
        debug_assert!(self.check().is_ok(), "{:?}", self.check());
        actions
    }

    fn opened(&mut self, actions: &mut Vec<Action>, now: Host, socket: u64) {
        if self.opening() == Some(socket) {
            if let Some(old) = self.live.take() {
                actions.push(Action::Close { socket: old.socket });
            }
            self.live = Some(Live { socket, silent_at: now.plus(self.policy.silence) });
            self.phase = Phase::Steady;
            self.streak = 0;
        } else if !self.is_live(socket) {
            // An open the machine gave up on (its deadline passed): it is closed, never used. A repeat for the socket in
            // use changes nothing.
            actions.push(Action::Close { socket });
        }
    }

    /// An envelope on the socket in use: acked at once if its key is cached, else kept by key (once per delivery).
    fn envelope(&mut self, actions: &mut Vec<Action>, now: Host, socket: u64, envelope: String, key: String) {
        if !self.is_live(socket) {
            return;
        }
        self.progress(now, socket);
        if self.seen.contains(&key) {
            actions.push(Action::Ack { socket, envelope });
        } else if let std::collections::btree_map::Entry::Vacant(slot) = self.keeping.entry((socket, envelope.clone()))
        {
            slot.insert((key.clone(), now.plus(self.policy.keep_bound)));
            actions.push(Action::Keep { socket, envelope, key, bound: self.policy.keep_bound });
        }
    }

    /// An append answered (new or already held): acked on its own socket if that is still in use, else said.
    fn kept(&mut self, actions: &mut Vec<Action>, socket: u64, envelope: String) {
        let Some((key, _)) = self.keeping.remove(&(socket, envelope.clone())) else { return };
        self.remember(key);
        if self.is_live(socket) {
            actions.push(Action::Ack { socket, envelope });
        } else {
            actions.push(Action::Say {
                why: format!(
                    "envelope {envelope} was kept after socket {socket} closed: not acked; the vendor redelivers it on \
                     the open socket, where the log answers already held"
                ),
            });
        }
    }

    fn tick(&mut self, actions: &mut Vec<Action>, now: Host, jitter: u32) {
        let late: Vec<(u64, String)> =
            self.keeping.iter().filter(|(_, (_, deadline))| now >= *deadline).map(|(at, _)| at.clone()).collect();
        for (socket, envelope) in late {
            self.keeping.remove(&(socket, envelope.clone()));
            actions.push(Action::Say {
                why: format!(
                    "envelope {envelope} on socket {socket}: its append didn't answer within {:?}; not acked, so the \
                     vendor redelivers it",
                    self.policy.keep_bound
                ),
            });
        }
        if let Some(live) = self.live
            && now >= live.silent_at
        {
            actions.push(Action::Close { socket: live.socket });
            self.live = None;
            if self.phase == Phase::Steady {
                self.wait(now, jitter);
            }
        }
        match self.phase.clone() {
            Phase::Idle { next } if now >= next => self.ask(actions, now),
            Phase::Asking { deadline } if now >= deadline => {
                self.failed(actions, now, jitter, "the ask passed its bound".into(), Failure::Transient);
            }
            Phase::Opening { socket, deadline } if now >= deadline => {
                actions.push(Action::Close { socket });
                self.failed(actions, now, jitter, "the open passed its bound".into(), Failure::Transient);
            }
            Phase::Idle { .. }
            | Phase::Asking { .. }
            | Phase::Opening { .. }
            | Phase::Steady
            | Phase::Refused { .. }
            | Phase::Stopped => {}
        }
    }

    fn ask(&mut self, actions: &mut Vec<Action>, now: Host) {
        self.attempt = self.attempt.wrapping_add(1);
        self.phase = Phase::Asking { deadline: now.plus(self.policy.ask_bound) };
        actions.push(Action::Ask { bound: self.policy.ask_bound, attempt: self.attempt });
    }

    /// An ask or open failed: refused said and held, transient on Backoff. A retiring socket still open stays in use.
    fn failed(&mut self, actions: &mut Vec<Action>, now: Host, jitter: u32, why: String, failure: Failure) {
        match failure {
            Failure::Transient => {
                if self.live.is_some() {
                    // The handover failed: keep using the retiring socket, and ask again on Backoff.
                    let next = now.plus(self.policy.backoff.next_delay(self.streak, jitter));
                    self.streak = self.streak.saturating_add(1);
                    self.phase = Phase::Idle { next };
                } else {
                    self.wait(now, jitter);
                }
            }
            Failure::Refused => {
                if let Some(live) = self.live.take() {
                    actions.push(Action::Close { socket: live.socket });
                }
                let why = format!(
                    "{why}: the stream asks nothing more until it is cleared, by a new Ladon version of the bot's or \
                     the app's token, or a person's `clear` of the binding"
                );
                actions.push(Action::Say { why: why.clone() });
                self.phase = Phase::Refused { why };
            }
        }
    }

    fn wait(&mut self, now: Host, jitter: u32) {
        let next = now.plus(self.policy.backoff.next_delay(self.streak, jitter));
        self.streak = self.streak.saturating_add(1);
        self.phase = Phase::Idle { next };
    }

    fn progress(&mut self, now: Host, socket: u64) {
        if let Some(live) = self.live.as_mut()
            && live.socket == socket
        {
            live.silent_at = now.plus(self.policy.silence);
        }
    }

    fn remember(&mut self, key: String) {
        if self.policy.seen == 0 || self.seen.contains(&key) {
            return;
        }
        while self.order.len() >= self.policy.seen {
            if let Some(old) = self.order.pop_front() {
                self.seen.remove(&old);
            }
        }
        self.seen.insert(key.clone());
        self.order.push_back(key);
    }

    fn is_live(&self, socket: u64) -> bool {
        self.live.is_some_and(|l| l.socket == socket)
    }

    fn opening(&self) -> Option<u64> {
        match self.phase {
            Phase::Opening { socket, .. } => Some(socket),
            Phase::Idle { .. } | Phase::Asking { .. } | Phase::Steady | Phase::Refused { .. } | Phase::Stopped => None,
        }
    }

    /// The invariants (CONNECTOR.md §5a), for the proofs.
    pub fn check(&self) -> Result<(), String> {
        match (&self.phase, self.live) {
            (Phase::Steady, None) => return Err("Steady with no socket open".into()),
            (Phase::Refused { .. } | Phase::Stopped, Some(live)) => {
                return Err(format!("{:?} with socket {} still open", self.phase, live.socket));
            }
            (
                Phase::Idle { .. }
                | Phase::Asking { .. }
                | Phase::Opening { .. }
                | Phase::Steady
                | Phase::Refused { .. }
                | Phase::Stopped,
                _,
            ) => {}
        }
        if let (Some(opening), Some(live)) = (self.opening(), self.live)
            && opening <= live.socket
        {
            return Err(format!("opening socket {opening}, not newer than the open {}", live.socket));
        }
        if let Some(socket) = self.opening()
            && socket != self.attempt
        {
            return Err(format!("opening socket {socket}, not the ask in flight {}", self.attempt));
        }
        if self.seen.len() > self.policy.seen || self.seen.len() != self.order.len() {
            return Err(format!("the seen cache holds {} keys past its {}", self.seen.len(), self.policy.seen));
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "stream_tests.rs"]
mod tests;
