//! watch: one subscription, polled with conditional requests by the registry's holder alone (CONNECTOR.md §4,
//! approved by D m/65260).
//!
//! The facts it reads are appended to the registry's chain as one record with its own id, carrying the new ETag and
//! cursor: durable first, then said once (rules 5 and 8; the events log is the chain). An append that goes unanswered
//! is settled by reading the chain for that id, never by asking the vendor again, so a fact is never said twice.

use std::time::Duration;

use anemnez_clock::{Backoff, Host};

use crate::rate::Gate;

/// How a subscription is polled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WatchPolicy {
    /// Our period; the vendor's `X-Poll-Interval` may lengthen it, never shorten it.
    pub period: Duration,
    /// One ask's, one append's and one chain read's bound.
    pub bound: Duration,
    pub backoff: Backoff,
    /// Failing this many periods in a row is said, once.
    pub said_after: u32,
}

/// What a read of the chain's tail found for a record's id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chain {
    /// Our record is there: it landed.
    Ours,
    /// No record of that id: append it again, the same record.
    Absent,
    /// Another holder's record at that position: deposed.
    Theirs { named: String },
    /// The read itself didn't answer plainly.
    Unclear,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Tick,
    /// The vendor answered: `changed` false is a 304, which costs GitHub's budget nothing.
    Answered {
        changed: bool,
        poll_interval: Option<Duration>,
    },
    Failed {
        why: String,
    },
    /// The repo or project no longer answers to this binding (a 404, or a 403 that isn't a limit).
    Gone {
        why: String,
    },
    Recorded,
    RecordRefused {
        why: String,
    },
    /// The append went out unanswered: a timeout, a lost connection.
    AppendUnclear,
    /// The answer to the `ReadChainTail` numbered `read`: an answer to any other read is dropped (D's
    /// [read-keyed], m/65339), so a stale Absent never appends a third time.
    ChainRead {
        read: u64,
        found: Chain,
    },
}

/// What the host hands in with every event: the time, the rate machine's gate, and a random draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct At {
    pub now: Host,
    pub gate: Gate,
    pub jitter: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// A conditional request with the last ETag.
    Ask { bound: Duration },
    /// Append the facts read, the new ETag and the cursor as one record with this id.
    AppendFacts { record: u64, bound: Duration },
    /// Read the chain's tail for this record's id.
    ReadChainTail { record: u64, read: u64, bound: Duration },
    /// Said once into Health and the binding's status.
    Say(Said),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    Failing { since: Host, why: String },
    Answering,
    Stopped { why: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Idle {
        next: Host,
    },
    Asking {
        deadline: Host,
    },
    Recording {
        record: u64,
        deadline: Host,
    },
    /// An append went unanswered; `deadline` is the chain read's, or when to read again.
    Settling {
        record: u64,
        deadline: Host,
        reading: bool,
    },
    /// The chain refused an append and then said it doesn't hold the record: the same record goes again at `until`,
    /// on Backoff, never at once (D's [refused-then-absent-waits], m/65454).
    Backing {
        record: u64,
        until: Host,
    },
    Stopped {
        why: String,
    },
}

/// The watch machine.
#[derive(Clone, Debug)]
pub struct Watch {
    policy: WatchPolicy,
    state: State,
    /// The last record the chain holds for this watch: the next is one past it.
    recorded: u64,
    /// The vendor's poll interval, from its last answer.
    poll_interval: Option<Duration>,
    /// Failing periods in a row, and since when.
    failing: u32,
    failing_since: Option<Host>,
    /// The failing was said, so recovery is said too.
    said_failing: bool,
    /// Chain reads that didn't answer, for the Backoff.
    settle_streak: u32,
    /// Chain reads asked so far: the number of the one whose answer is taken.
    reads: u64,
    /// The append now settling was refused, so an Absent read can't be ours landing late.
    refused: bool,
    /// Refusals the chain read couldn't explain, in a row, since when, and whether that was said.
    refusals: u32,
    refused_since: Option<Host>,
    said_refusals: bool,
}

impl Watch {
    /// A watch resumed from the chain: `recorded` is the last record the chain holds for it (0 for none). A new holder
    /// starts here, so no fact is said twice and none is missed.
    pub fn resume(policy: WatchPolicy, recorded: u64, now: Host) -> Watch {
        Watch {
            policy,
            state: State::Idle { next: now },
            recorded,
            poll_interval: None,
            failing: 0,
            failing_since: None,
            said_failing: false,
            settle_streak: 0,
            reads: 0,
            refused: false,
            refusals: 0,
            refused_since: None,
            said_refusals: false,
        }
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// The last record the chain holds for this watch.
    pub fn recorded(&self) -> u64 {
        self.recorded
    }

    pub fn deadline(&self) -> Option<Host> {
        match self.state {
            State::Idle { next } => Some(next),
            State::Asking { deadline } | State::Recording { deadline, .. } | State::Settling { deadline, .. } => {
                Some(deadline)
            }
            State::Backing { until, .. } => Some(until),
            State::Stopped { .. } => None,
        }
    }

    pub fn step(&mut self, at: At, event: Event) -> Vec<Action> {
        let mut actions = Vec::new();
        let now = at.now;
        let bound = self.policy.bound;
        match (self.state.clone(), event) {
            (State::Idle { next }, Event::Tick) if now >= next => match at.gate {
                Gate::Go => {
                    self.state = State::Asking { deadline: now.plus(bound) };
                    actions.push(Action::Ask { bound });
                }
                Gate::Wait { until, .. } => self.state = State::Idle { next: until.max(now) },
            },
            (State::Asking { .. }, Event::Answered { changed, poll_interval }) => {
                self.poll_interval = poll_interval;
                self.answering(&mut actions);
                if changed {
                    let record = self.recorded + 1;
                    self.state = State::Recording { record, deadline: now.plus(bound) };
                    actions.push(Action::AppendFacts { record, bound });
                } else {
                    self.idle(now);
                }
            }
            (State::Asking { .. }, Event::Failed { why }) => self.failed(&mut actions, at, why),
            (State::Asking { deadline }, Event::Tick) if now >= deadline => {
                self.failed(&mut actions, at, "no answer within the bound".into());
            }
            (State::Asking { .. }, Event::Gone { why }) => self.stop(&mut actions, why),
            (State::Recording { record, .. }, Event::Recorded) => self.landed(&mut actions, now, record),
            (State::Recording { record, .. }, Event::RecordRefused { .. }) => {
                // A refused conditional append is read by value (rule 5; M's must, m/65402): it may be our own record,
                // landed late, at that position. Only another holder's record there is deposed.
                self.refused = true;
                self.read_chain(&mut actions, now, record);
            }
            (State::Recording { record, .. }, Event::AppendUnclear) => self.read_chain(&mut actions, now, record),
            (State::Recording { record, deadline }, Event::Tick) if now >= deadline => {
                self.read_chain(&mut actions, now, record);
            }
            (State::Settling { record, reading: true, .. }, Event::ChainRead { read, found }) if read == self.reads => {
                match found {
                    Chain::Ours => self.landed(&mut actions, now, record),
                    Chain::Absent if self.refused => {
                        // A refusal the read can't explain: the same record again on Backoff, never at once, and said
                        // once after said_after rounds (D's [refused-then-absent-waits], m/65454).
                        self.refused = false;
                        self.settle_streak = 0;
                        let since = *self.refused_since.get_or_insert(now);
                        self.refusals = self.refusals.saturating_add(1);
                        if self.refusals >= self.policy.said_after && !self.said_refusals {
                            self.said_refusals = true;
                            let why = "the chain refuses the append and doesn't hold the record".to_string();
                            actions.push(Action::Say(Said::Failing { since, why }));
                        }
                        let wait = self.policy.backoff.next_delay(self.refusals - 1, at.jitter);
                        self.state = State::Backing { record, until: now.plus(wait) };
                    }
                    Chain::Absent => {
                        // The same record, the same id: never the vendor again, the facts are in hand.
                        self.settle_streak = 0;
                        self.state = State::Recording { record, deadline: now.plus(bound) };
                        actions.push(Action::AppendFacts { record, bound });
                    }
                    Chain::Theirs { named } => {
                        self.stop(&mut actions, format!("deposed: another holder's record stands ({named})"));
                    }
                    Chain::Unclear => self.read_later(at, record),
                }
            }
            (State::Settling { record, deadline, reading }, Event::Tick) if now >= deadline => {
                if reading {
                    self.read_later(at, record);
                } else {
                    self.read_chain(&mut actions, now, record);
                }
            }
            (State::Backing { record, until }, Event::Tick) if now >= until => {
                self.state = State::Recording { record, deadline: now.plus(bound) };
                actions.push(Action::AppendFacts { record, bound });
            }
            // Out of turn for its state, and nothing to do: a late answer to an ask already given up on, a tick
            // before its deadline, a chain read when none was asked.
            (
                State::Idle { .. }
                | State::Asking { .. }
                | State::Recording { .. }
                | State::Settling { .. }
                | State::Backing { .. }
                | State::Stopped { .. },
                Event::Tick
                | Event::Answered { .. }
                | Event::Failed { .. }
                | Event::Gone { .. }
                | Event::Recorded
                | Event::RecordRefused { .. }
                | Event::AppendUnclear
                | Event::ChainRead { .. },
            ) => {}
        }
        debug_assert!(self.check().is_ok(), "{:?}", self.check());
        actions
    }

    fn idle(&mut self, now: Host) {
        let wait = self.poll_interval.map_or(self.policy.period, |vendor| vendor.max(self.policy.period));
        self.state = State::Idle { next: now.plus(wait) };
    }

    fn landed(&mut self, actions: &mut Vec<Action>, now: Host, record: u64) {
        if self.said_refusals {
            actions.push(Action::Say(Said::Answering));
        }
        self.refused = false;
        self.refusals = 0;
        self.refused_since = None;
        self.said_refusals = false;
        self.recorded = record;
        self.settle_streak = 0;
        self.idle(now);
    }

    fn read_chain(&mut self, actions: &mut Vec<Action>, now: Host, record: u64) {
        let bound = self.policy.bound;
        self.reads += 1;
        self.state = State::Settling { record, deadline: now.plus(bound), reading: true };
        actions.push(Action::ReadChainTail { record, read: self.reads, bound });
    }

    fn read_later(&mut self, at: At, record: u64) {
        let wait = self.policy.backoff.next_delay(self.settle_streak, at.jitter);
        self.settle_streak = self.settle_streak.saturating_add(1);
        self.state = State::Settling { record, deadline: at.now.plus(wait), reading: false };
    }

    /// An outage is never a fact: back to Idle on Backoff, said once after `said_after` periods in a row.
    fn failed(&mut self, actions: &mut Vec<Action>, at: At, why: String) {
        let since = *self.failing_since.get_or_insert(at.now);
        self.failing = self.failing.saturating_add(1);
        if self.failing >= self.policy.said_after && !self.said_failing {
            self.said_failing = true;
            actions.push(Action::Say(Said::Failing { since, why }));
        }
        let wait = self.policy.backoff.next_delay(self.failing - 1, at.jitter).max(self.policy.period);
        self.state = State::Idle { next: at.now.plus(wait) };
    }

    fn answering(&mut self, actions: &mut Vec<Action>) {
        if self.said_failing {
            actions.push(Action::Say(Said::Answering));
        }
        self.failing = 0;
        self.failing_since = None;
        self.said_failing = false;
    }

    fn stop(&mut self, actions: &mut Vec<Action>, why: String) {
        actions.push(Action::Say(Said::Stopped { why: why.clone() }));
        self.state = State::Stopped { why };
    }

    /// The invariants (CONNECTOR.md §4), for the proofs.
    pub fn check(&self) -> Result<(), String> {
        match &self.state {
            State::Recording { record, .. } | State::Settling { record, .. } | State::Backing { record, .. }
                if *record != self.recorded + 1 =>
            {
                Err(format!("record {record} isn't the one past the chain's {}", self.recorded))
            }
            State::Idle { .. }
            | State::Asking { .. }
            | State::Recording { .. }
            | State::Settling { .. }
            | State::Backing { .. }
            | State::Stopped { .. } => {
                if self.said_failing && self.failing < self.policy.said_after {
                    Err("failing said before said_after periods".into())
                } else if self.said_refusals && self.refusals < self.policy.said_after {
                    Err("refusals said before said_after rounds".into())
                } else {
                    Ok(())
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
