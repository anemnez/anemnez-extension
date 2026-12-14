//! The call machine's host (CONNECTOR.md §1): one outbound request, from built to settled, run as the kernel says.
//!
//! The decisions are `anemnez_connector::call`'s: when to fence, send, read back, wait and give up, and what each
//! answer means. This only does the I/O, each action raced against the machine's one deadline (house rule 1: an
//! action never holds the machine past its next event), its answer handed back as an event, until the call settles.
//!
//! What the call is (which request, how the vendor's answer reads, what a read-back finds of its marker) is the
//! adapter's, behind [`Calls`]: Slack's `chat.postMessage` is one, read back by its metadata. Where the intent and the
//! outcome are kept (the registry's chain, under the holder's term) and the holder's fence are the product's too, so
//! this host holds no lease and keeps no log of its own (rule 6, rule 12).
//!
//! - **Every wait is bounded by the machine** (rule 4): an append, a send and a read-back are each raced against the
//!   call's deadline, inside its whole bound, so a stuck one is a `Tick` the machine decides on, never a hang. The
//!   outcome's append, the one write the machine doesn't time, is bounded by [`OUTCOME_WITHIN`]: one that doesn't land
//!   leaves the intent unanswered on the chain, settled by the next read-back (CONNECTOR §1, restart).
//! - **The outcome is said once**: [`run`] answers the settled call, and the adapter's `append_outcome` is asked at
//!   most once per call.

use std::time::Duration;

use anemnez_clock::Clock;
use anemnez_connector::call::{Action, Answer, At, Call, Event, Found, Settled, State};

use crate::host::{Draws, sleep_for, wake_at};
use crate::stream_host::Answer as Boxed;

#[cfg(test)]
#[path = "call_host_tests.rs"]
mod tests;

/// The most the outcome's append may take: past it, the intent stays unanswered for the next settle.
pub const OUTCOME_WITHIN: Duration = Duration::from_secs(5);

/// What a send came to, as the adapter reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sent {
    /// The vendor answered: what it said, classified by the adapter.
    Answered(Answer),
    /// It failed before the request left (connect refused, DNS, TLS, the egress client's refusal): safe to send again.
    NotSent(String),
    /// It failed after the request may have left: a Write is unclear until read back.
    Lost(String),
}

/// One call's I/O: the adapter's request and read-back, and the product's chain and fence.
pub trait Calls: Send + Sync {
    /// The holder's leading-until on Host, read now; none when this process doesn't lead. Asked with every event, so a
    /// lease lost mid-call stops the next send.
    fn fence(&self) -> Option<anemnez_clock::Host>;
    /// Append the call's intent to the chain under the holder's term, as a fenced append: `Err` says why it was
    /// refused (another holder's term). `supersedes`: the call was recovered, so the record names the intent it
    /// replaces.
    fn append_intent(&self, supersedes: bool) -> Boxed<'_, Result<(), String>>;
    /// Send the request within `bound`, with `idempotency_key` when the vendor honours one.
    fn send(&self, bound: Duration, idempotency_key: Option<String>) -> Boxed<'_, Sent>;
    /// Read back by the write's marker within `bound`: never by its text.
    fn read_back(&self, bound: Duration) -> Boxed<'_, Found>;
    /// Append the call's settled outcome (a Write's second record; a Read's one). `Err` says why it didn't land.
    fn append_outcome<'a>(&'a self, outcome: &'a Settled) -> Boxed<'a, Result<(), String>>;
    /// Told once, before the first event, when the call it runs recovers an unanswered intent (`Call::recover`): so it
    /// settles the intent it reads back though it writes none, with nothing for an adapter to remember. A seam with no
    /// chain of its own ignores it.
    fn recovers(&self) {}
}

/// Run `call` through `calls` on `clock` until it settles, and answer how. A recovered call (`Call::recover`) starts
/// by reading back, as the machine says.
pub async fn run(mut call: Call, calls: &dyn Calls, clock: &Clock) -> Settled {
    let mut draws = Draws::default();
    if call.recovered() {
        calls.recovers();
    }
    let mut actions = call.step(at(calls, clock, &mut draws), Event::Start);
    loop {
        let mut io = None;
        for action in actions {
            match action {
                Action::AppendOutcome { outcome } => record(calls, clock, &outcome).await,
                Action::AppendIntent { .. } | Action::Send { .. } | Action::SendReadBack { .. } => io = Some(action),
            }
        }
        if let State::Settled(settled) = call.state() {
            return settled.clone();
        }
        let wake = wake_at(clock, call.deadline());
        let event = match io {
            Some(Action::AppendIntent { supersedes }) => tokio::select! {
                appended = calls.append_intent(supersedes) => match appended {
                    Ok(()) => Event::IntentAppended,
                    Err(why) => Event::IntentRefused { why },
                },
                () = sleep_for(clock, wake) => Event::Tick,
            },
            Some(Action::Send { bound, idempotency_key }) => tokio::select! {
                sent = calls.send(bound, idempotency_key) => match sent {
                    Sent::Answered(answer) => Event::Answered(answer),
                    Sent::NotSent(why) => Event::NotSent { why },
                    Sent::Lost(why) => Event::Lost { why },
                },
                () = sleep_for(clock, wake) => Event::Tick,
            },
            Some(Action::SendReadBack { bound }) => tokio::select! {
                found = calls.read_back(bound) => Event::ReadBack(found),
                () = sleep_for(clock, wake) => Event::Tick,
            },
            Some(Action::AppendOutcome { .. }) | None => {
                sleep_for(clock, wake).await;
                Event::Tick
            }
        };
        actions = call.step(at(calls, clock, &mut draws), event);
    }
}

/// What the machine is handed with every event: now, the holder's fence read now, and a draw.
fn at(calls: &dyn Calls, clock: &Clock, draws: &mut Draws) -> At {
    At { now: clock.now_host(), fence: calls.fence(), jitter: draws.next() }
}

/// Append the outcome within [`OUTCOME_WITHIN`]. One that doesn't land is said, and leaves the intent for recovery.
async fn record(calls: &dyn Calls, clock: &Clock, outcome: &Settled) {
    match clock.timeout(OUTCOME_WITHIN, calls.append_outcome(outcome)).await {
        Ok(Ok(())) => {}
        Ok(Err(why)) => {
            tracing::warn!(?outcome, %why, "a call's outcome wasn't appended: its intent waits for a settle")
        }
        Err(_) => {
            tracing::warn!(?outcome, "a call's outcome append didn't answer in time: its intent waits for a settle")
        }
    }
}
