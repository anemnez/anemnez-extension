//! One call on the calls log (CONNECTOR §1a): the seam between [`crate::call_host::Calls`] and
//! [`crate::calls_log::CallsLog`] (M m/85896, T m/85894), so a connector's write runs through the call host with its
//! intent and outcome kept by the one log, never a product's own (rule 2).
//!
//! The chain half is here, once: the intent is written under the holder's term, before anything leaves; a second call
//! of the same key is refused as the first call, whether it is in flight here or gone unanswered (recovery's), and only a
//! call's own ask again reads its intent as landed; a recovery's intent supersedes the unanswered one, keeping its time
//! so the read-back looks from before the send that may have landed; and the outcome is written once. The wire half is
//! the adapter's [`Wire`]: the lead, the send, the read-back by marker, what a settled call came to, and whether a
//! resend may still go.

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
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

/// Each call's own number in this process: what its claim on its key is held by.
static CALLS: AtomicU64 = AtomicU64::new(1);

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
    /// This call's number, which its claim on `key` is held by while it is in flight here.
    id: u64,
    /// When this call's first intent was asked for, Unix milliseconds, once the log wrote it or didn't answer (never on a
    /// refusal), and [`UNWRITTEN`] before: every ask again carries this time, so its own intent is known by value (E's
    /// should [ours-is-the-intent-we-asked-for], m/94455).
    asked: AtomicI64,
    /// Whether this call recovers the key's unanswered intent (`Call::recover`), so it settles that intent though it
    /// wrote none of its own.
    recovering: AtomicBool,
}

impl<W: Wire<S>, B: Body + Sync, S: Body + Sync> Logged<W, B, S> {
    /// The call `key`, sending `method` with `body` through `wire`, kept on `log`, each time on `clock`.
    #[must_use]
    pub fn new(wire: W, log: CallsLog<B, S>, key: String, method: String, body: B, clock: Clock) -> Self {
        let id = CALLS.fetch_add(1, Ordering::Relaxed);
        Logged {
            wire,
            log,
            key,
            method,
            body,
            grant: None,
            clock,
            written: AtomicI64::new(UNWRITTEN),
            id,
            asked: AtomicI64::new(UNWRITTEN),
            recovering: AtomicBool::new(false),
        }
    }

    /// The consent grant it goes out under, kept in its intent (`decide_host`'s Allow).
    #[must_use]
    pub fn granted(mut self, grant: String) -> Self {
        self.grant = Some(grant);
        self
    }

    /// A recovery of the key's unanswered intent (run by `Call::recover`): it settles that intent, its read-back's or
    /// its resend's, though it may write none of its own.
    #[must_use]
    pub fn recovering(self) -> Self {
        self.recovering.store(true, Ordering::Release);
        self
    }

    /// The adapter's wire.
    pub fn wire(&self) -> &W {
        &self.wire
    }

    /// The call's key on the log.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// The body its intent carries.
    pub fn body(&self) -> &B {
        &self.body
    }

    /// When its first intent was written, in Unix milliseconds; none before.
    pub fn written_ms(&self) -> Option<i64> {
        let written = self.written.load(Ordering::Acquire);
        (written != UNWRITTEN).then_some(written)
    }

    /// Claim the key for this call, then read where it stands (CONNECTOR §1b, a part judged under its claim): what is
    /// read is judged while the claim is held, so no call here settles or runs the key between the read and the act on
    /// it. The claim is this call's until it settles or drops; an intent it then writes, or a settle it makes as a
    /// recovery, is under that same claim.
    ///
    /// # Errors
    /// [`Standing::InFlight`]: another call here holds the key, and nothing was read. [`Standing::Unread`]: the log
    /// couldn't say, said whole.
    pub async fn stand(&self) -> Result<Stands<B, S>, Standing> {
        if self.log.claim(&self.key, self.id).is_err() {
            return Err(Standing::InFlight);
        }
        self.log.stands(&self.key).await.map_err(Standing::Unread)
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
        // Another call of this key in flight here is the first call: under one term, its intent would read as this
        // one's own append landed, so this one is never written or sent (T, direct m/1, 12-14).
        if self.log.claim(&self.key, self.id).is_err() {
            return Err(format!(
                "{} is already a call, in flight here: it is the first call, so this one writes and sends nothing, \
                 and answers as that one does",
                self.key
            ));
        }
        self.write_intent(lead, supersedes).await.map_err(|unwritten| match unwritten {
            // Refused, so nothing of this call's was written now. A call that claimed here and wrote nothing lets the
            // key go; a recovery, or a call whose intent is written, keeps it until it settles or goes, since the
            // intent it would settle is its own (E's must [a-refused-recovery-settles-its-key], m/94731).
            Unwritten::Refused(why) => {
                if !self.recovering.load(Ordering::Acquire) && self.written_ms().is_none() {
                    self.log.release(&self.key, self.id);
                }
                why
            }
            // The log didn't answer, so the intent may yet land: the call keeps the key until it goes (E's should
            // [an-unclear-append-keeps-its-key]).
            Unwritten::Unanswered(why) => why,
        })
    }

    /// [`Self::append_intent`] once the key is this call's: write it, or say why not.
    async fn write_intent(&self, lead: Lead, supersedes: bool) -> Result<(), Unwritten> {
        let wall_ms = if supersedes {
            self.wire.regate().await.map_err(Unwritten::Refused)?;
            let stands = self.log.stands(&self.key).await.map_err(Unwritten::Refused)?;
            let Stands::Unanswered(first) = stands else {
                return Err(Unwritten::Refused(format!(
                    "{} has no unanswered intent to recover: {stands:?}",
                    self.key
                )));
            };
            first.wall_ms
        } else {
            // An ask again carries the first ask's time, so the bytes of any ask that landed are this one's.
            match self.asked.load(Ordering::Acquire) {
                UNWRITTEN => wall_ms(&self.clock),
                asked => asked,
            }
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
            self.log.supersede(&self.key, intent).await.map_err(Unwritten::Unanswered)?;
            wall_ms
        } else {
            // Marked by what the log said: written, or unanswered and so perhaps written; never on a refusal, which is
            // never this call's append (E's must [a-refused-ask-is-not-its-own-append]).
            let asked = self.asked.load(Ordering::Acquire);
            let asked = (asked != UNWRITTEN).then_some(asked);
            let intended = self.log.intend(&self.key, intent.clone()).await;
            if matches!(intended, Ok(Intended::New) | Err(_)) {
                self.asked.store(wall_ms, Ordering::Release);
            }
            match intended.map_err(Unwritten::Unanswered)? {
                Intended::New => wall_ms,
                // Our own intent, unanswered: an append that went unanswered and landed (rule 5: our bytes mean it
                // landed), asked again. It is written; the read-back looks from when it was.
                // Only this call's own ask again: another call's intent of the same body and term is never ours.
                Intended::Already(Stands::Unanswered(ours)) if own_append(asked, &ours, &intent) => ours.wall_ms,
                Intended::Already(stands) => {
                    return Err(Unwritten::Refused(format!("{} is already a call: {stands:?}", self.key)));
                }
            }
        };
        self.written.store(wall_ms, Ordering::Release);
        Ok(())
    }

    /// Write what `settled` came to, once: only by the call whose intent it is, one this call wrote or superseded, or
    /// recovers. A call refused its key settles nothing, so another call's intent, whose send may have landed, is never
    /// closed by it (T, direct m/5, 12-14).
    ///
    /// # Errors
    /// This call wrote no intent and recovers none, the call isn't unanswered (unknown, or settled already), or the log
    /// refused.
    pub async fn append_outcome(&self, settled: &Settled) -> Result<(), String> {
        if self.written_ms().is_none() && !self.recovering.load(Ordering::Acquire) {
            self.log.release(&self.key, self.id);
            return Err(format!(
                "{}: this call wrote no intent, so it settles none: the call whose intent it is settles it",
                self.key
            ));
        }
        // The claim says who may settle the key here: a recovery refused it, while another call of the key is in
        // flight, settles nothing (M's should [a-recovery-claims-its-key]).
        if !self.log.holds(&self.key, self.id) {
            return Err(format!(
                "{} is already a call, in flight here: that call settles it, never this one",
                self.key
            ));
        }
        let said = self.log.settle(&self.key, self.wire.outcome_of(settled)).await;
        self.log.release(&self.key, self.id);
        said
    }
}

/// A call dropped in flight lets its key go: recovery, never another call here, settles what it left unanswered.
impl<W, B, S> Drop for Logged<W, B, S> {
    fn drop(&mut self) {
        self.log.release(&self.key, self.id);
    }
}

/// Why [`Logged::stand`] read nothing to judge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Another call here holds the key: it settles it, never this one.
    InFlight,
    /// The log couldn't be read: nothing can say whether the key is a call already.
    Unread(String),
}

/// Why an intent wasn't written: refused, so nothing of this call's is on the log, or the log didn't answer, so it may
/// yet be.
enum Unwritten {
    Refused(String),
    Unanswered(String),
}

/// Whether `written` is this call's own append landed: the call asked before, at `asked`, and `written` is the intent it
/// asked for, by value, its time too. Another call's unanswered intent of the same body, term and grant carries its own
/// time, so it is never ours (E's should [ours-is-the-intent-we-asked-for]).
fn own_append<B: PartialEq>(asked: Option<i64>, written: &Intent<B>, ours: &Intent<B>) -> bool {
    asked.is_some_and(|asked| written.wall_ms == asked) && same_call(written, ours)
}

/// Whether `written` is the intent `ours` would write: the same method, body, term and grant, a first intent.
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
            // A recovery claims its key at its start, as any call does: while another call of the key is in flight
            // here, it reads nothing and settles nothing (M's should [a-recovery-claims-its-key], m/94657).
            if self.recovering.load(Ordering::Acquire) && self.log.claim(&self.key, self.id).is_err() {
                return Found::Unclear;
            }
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

    fn recovers(&self) {
        self.recovering.store(true, Ordering::Release);
    }
}
