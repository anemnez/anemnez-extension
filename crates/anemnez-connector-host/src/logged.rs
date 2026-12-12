//! One call on the calls log (CONNECTOR §1a): the seam between [`crate::call_host::Calls`] and
//! [`crate::calls_log::CallsLog`] (M m/85896, T m/85894), so a connector's write runs through the call host with its
//! intent and outcome kept by the one log, never a product's own (rule 2).
//!
//! The chain half is here, once: the intent is written under the holder's term, before anything leaves; a second call
//! of the same key is refused as the first call; a recovery's intent supersedes the unanswered one, keeping its time
//! so the read-back looks from before the send that may have landed; and the outcome is written once. The wire half is
//! the adapter's [`Wire`]: the lead, the send, the read-back by marker, what a settled call came to, and whether a
//! resend may still go.

use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use anemnez_clock::{Clock, Host};
use anemnez_connector::call::{Found, Settled};

use crate::call_host::{Calls, Sent};
use crate::calls_log::{Body, CallsLog, Intended, Intent, Outcome, Stands};
use crate::owned::wall_ms;
use crate::stream_host::Answer as Boxed;

#[cfg(test)]
#[path = "logged_tests.rs"]
mod tests;

/// The holder's lead, read now: until when on this host, under which term.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lead {
    pub until: Host,
    pub term: u64,
}

/// The adapter's half of one call: the vendor's wire and the product's lead.
pub trait Wire<S>: Send + Sync {
    /// The holder's lead now; none when this process doesn't lead. Asked with every event, so a lease lost mid-call
    /// stops the next send.
    fn lead(&self) -> Option<Lead>;
    /// Send the request within `bound`, with `idempotency_key` when the vendor honours one.
    fn send(&self, bound: Duration, idempotency_key: Option<String>) -> Boxed<'_, Sent>;
    /// Read back by the write's marker within `bound`, looking from `since_ms` (Unix milliseconds: when the call's
    /// first intent was written), never by its text.
    fn read_back(&self, bound: Duration, since_ms: i64) -> Boxed<'_, Found>;
    /// What `settled` came to, as the log keeps it: what the vendor named of it, or why and what to do.
    fn outcome_of(&self, settled: &Settled) -> Outcome<S>;
    /// Asked before a recovery's intent is written, after its read-back found nothing: `Err` refuses the resend (the
    /// person's consent was withdrawn, say). Every resend is allowed unless the adapter says.
    fn regate(&self) -> Boxed<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}

/// The written time before any intent is: no wall clock says it.
const UNWRITTEN: i64 = i64::MIN;

/// One call: `wire`'s I/O, its intent and outcome on `log` at `key` (`<binding>/<intent>`).
pub struct Logged<W, B, S> {
    wire: W,
    log: CallsLog<B, S>,
    key: String,
    method: String,
    body: B,
    grant: Option<String>,
    clock: Clock,
    /// When the call's first intent was written, Unix milliseconds: where a read-back looks from. [`UNWRITTEN`] before.
    written: AtomicI64,
}

impl<W: Wire<S>, B: Body + Sync, S: Body + Sync> Logged<W, B, S> {
    /// The call `key`, sending `method` with `body` through `wire`, kept on `log`, each time on `clock`.
    #[must_use]
    pub fn new(wire: W, log: CallsLog<B, S>, key: String, method: String, body: B, clock: Clock) -> Self {
        Logged { wire, log, key, method, body, grant: None, clock, written: AtomicI64::new(UNWRITTEN) }
    }

    /// The consent grant it goes out under, kept in its intent (`decide_host`'s Allow).
    #[must_use]
    pub fn granted(self, grant: String) -> Self {
        Logged { grant: Some(grant), ..self }
    }

    /// The adapter's wire.
    pub fn wire(&self) -> &W {
        &self.wire
    }

    /// The call's key on the log.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// When its first intent was written, in Unix milliseconds; none before.
    pub fn written_ms(&self) -> Option<i64> {
        let written = self.written.load(Ordering::Acquire);
        (written != UNWRITTEN).then_some(written)
    }

    /// Write the intent under the lead's term: refused when this process doesn't lead, when the key is already a
    /// call (that call is this one, never a second send), or when a recovery's resend is refused by the adapter.
    ///
    /// # Errors
    /// Why it wasn't written, said whole.
    pub async fn append_intent(&self, supersedes: bool) -> Result<(), String> {
        let Some(lead) = self.wire.lead() else {
            return Err(format!("{}: this process doesn't lead, so nothing is written or sent", self.key));
        };
        let wall_ms = if supersedes {
            self.wire.regate().await?;
            let stands = self.log.stands(&self.key).await?;
            let Stands::Unanswered(first) = stands else {
                return Err(format!("{} has no unanswered intent to recover: {stands:?}", self.key));
            };
            first.wall_ms
        } else {
            wall_ms(&self.clock)
        };
        let intent = Intent {
            method: self.method.clone(),
            body: self.body.clone(),
            term: lead.term,
            wall_ms,
            supersedes,
            grant: self.grant.clone(),
        };
        let wall_ms = if supersedes {
            self.log.supersede(&self.key, intent).await?;
            wall_ms
        } else {
            match self.log.intend(&self.key, intent.clone()).await? {
                Intended::New => wall_ms,
                // Our own intent, unanswered: an append that went unanswered and landed (rule 5: our bytes mean it
                // landed), asked again. It is written; the read-back looks from when it was.
                Intended::Already(Stands::Unanswered(ours)) if same_call(&ours, &intent) => ours.wall_ms,
                Intended::Already(stands) => return Err(format!("{} is already a call: {stands:?}", self.key)),
            }
        };
        self.written.store(wall_ms, Ordering::Release);
        Ok(())
    }

    /// Write what `settled` came to, once.
    ///
    /// # Errors
    /// The call isn't unanswered (unknown, or settled already), or the log refused.
    pub async fn append_outcome(&self, settled: &Settled) -> Result<(), String> {
        self.log.settle(&self.key, self.wire.outcome_of(settled)).await
    }
}

/// Whether `written` is the intent `ours` would write: the same method, body, term and grant, a first intent. Its time
/// is never compared: a retry of an append is a later now.
fn same_call<B: PartialEq>(written: &Intent<B>, ours: &Intent<B>) -> bool {
    !written.supersedes
        && written.method == ours.method
        && written.body == ours.body
        && written.term == ours.term
        && written.grant == ours.grant
}

/// The call host's seam: the chain is the log's, the rest the wire's.
impl<W: Wire<S>, B: Body + Sync, S: Body + Sync> Calls for Logged<W, B, S> {
    fn fence(&self) -> Option<Host> {
        self.wire.lead().map(|lead| lead.until)
    }

    fn append_intent(&self, supersedes: bool) -> Boxed<'_, Result<(), String>> {
        Box::pin(Logged::append_intent(self, supersedes))
    }

    fn send(&self, bound: Duration, idempotency_key: Option<String>) -> Boxed<'_, Sent> {
        self.wire.send(bound, idempotency_key)
    }

    fn read_back(&self, bound: Duration) -> Boxed<'_, Found> {
        Box::pin(async move {
            // A recovered call reads back before any intent is written here (`Call::recover`): it looks from the
            // unanswered intent the log keeps, so a send that landed before the crash is found (E's
            // [recovery-reads-back-from-the-first-intent]). Never from now: with no intent written, nothing can say.
            let since = match self.written_ms() {
                Some(written) => written,
                None => match self.log.stands(&self.key).await {
                    Ok(Stands::Unanswered(first)) => first.wall_ms,
                    _ => return Found::Unclear,
                },
            };
            self.wire.read_back(bound, since).await
        })
    }

    fn append_outcome<'a>(&'a self, outcome: &'a Settled) -> Boxed<'a, Result<(), String>> {
        Box::pin(Logged::append_outcome(self, outcome))
    }
}
