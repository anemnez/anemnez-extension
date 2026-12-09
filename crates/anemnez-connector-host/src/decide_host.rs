//! decide's host (CONNECTOR.md §6d, "Where it runs"): the I/O that fills `anemnez_connector::decide`'s Request, and
//! nothing that decides. On the API plane, after the caller is judged (`anemnez_extension::caller::judge`, once, by
//! the product) and before the call kernel's Start (§1).
//!
//! - **The seam is [`Consents`]**, defined here (M m/81853): the caller's grants for (capability, resource) as
//!   anemnez-consent judges them, and a card raised and awaited when they say Ask. Its implementation over iris-client
//!   lives outside the SDK, since iris-client depends on anemnez-service and so on this crate. The rows script it.
//! - **It fails closed by value.** A grants read that doesn't answer within its bound, or answers an error, fills no
//!   grant (Deny), so decide refuses it `NoGrant` and never allows it; so does an Ask whose card couldn't be raised. An
//!   Ask whose card isn't answered within the method's `ask_within` is `Ask { card }`, the card left open for the
//!   person; its late answer is never applied to this call, which has ended (the await is dropped at the bound).
//! - **Every wait is cut to the call's own deadline** (M's decide-inside-the-calls-bound, rule 4): the grants read, the
//!   raise and the card's wait each take at most what is left before `Bounds::until`, the call kernel's `total_until`,
//!   less `keep`, the room the send needs,
//!   and one with no room left isn't begun ([`NO_ROOM`]): refused, or the card left open, never a wait past the bound.
//! - **Only the I/O.** The whole Request goes to `decide`, whose answer is returned as it said it: the host never
//!   filters or reorders an Unmet, and carries nothing past `fields`. The caller's strength is read from what the judge
//!   proved, never claimed: `Verified` only when a token proved a principal.
//!
//! What it hands back: the [`Decision`], and beside it what it couldn't read (`said`), for the product's audit. An
//! Allow's binding and grant go into the call's intent record through the product's own `Calls::append_intent`
//! (call_host is unchanged: the intent is the product's to write, §1), so the chain shows why each write went out.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use anemnez_clock::{Clock, Host};
use anemnez_connector::decide::{self, Args, Binding, Caller, Consent, Decision, Method, Strength, Target};
use anemnez_extension::caller::{Proof, Subject};

#[cfg(test)]
#[path = "decide_host_tests.rs"]
mod tests;

/// What the caller's grants say for one (capability, resource), as anemnez-consent judged them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Granted {
    /// A grant allows it: its id, for the intent record.
    Allow { grant: String },
    /// The deepest rung says ask the person.
    Ask,
    /// A Deny, or no grant at all.
    Deny,
}

/// What the person answered a card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answered {
    /// Allowed: the grant the answer made (a one-time allow's own id, or a standing grant's).
    Allowed { grant: String },
    /// Denied.
    Denied,
}

/// A boxed future, as every seam call answers.
pub type Answer<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// The consent seam: grants read and judged, a card raised and awaited. Each call is raced against the host's bound,
/// so an implementation needs no bound of its own, and one that never answers is a refusal, never a hang.
pub trait Consents: Send + Sync {
    /// `subject`'s grants for `capability` on `resource` (consent's form, e.g. `github:github.com/anemnez/repo`).
    fn grants<'a>(&'a self, subject: &'a Subject, capability: &'a str, resource: &'a str) -> Answer<'a, Granted>;
    /// A card asking the person whether `subject` may `capability` on `resource`, showing `summary`, the act itself
    /// (at most [`SUMMARY_MAX`] characters, cut and marked by the host), so an allow-once consents to this act and not
    /// to any act on the resource: its id.
    fn raise<'a>(
        &'a self,
        subject: &'a Subject,
        capability: &'a str,
        resource: &'a str,
        summary: &'a str,
    ) -> Answer<'a, String>;
    /// `card`'s answer, once the person gives it.
    fn answer<'a>(&'a self, card: &'a str) -> Answer<'a, Answered>;
}

/// One call to decide, as the product read it: who, what, on what, through which bindings, carrying what.
#[derive(Clone, Debug)]
pub struct Ask<'a> {
    /// Who the call is made for, as the SDK's judge proved it.
    pub subject: &'a Subject,
    /// The Ladon registry the caller acts in.
    pub registry: &'a str,
    pub method: Method,
    pub target: Target,
    /// The target as consent names a resource (`github:<host>/<owner>/<repo>`).
    pub resource: String,
    /// What the person's card shows of the act (T's card-says-the-act): Slack's channel and the text's first line,
    /// GitHub's PR title. Never a token or a secret. The host caps it at [`SUMMARY_MAX`] characters.
    pub summary: &'a str,
    pub bindings: &'a [Binding],
    pub args: Args,
}

/// The bounds: how long the grants read and a card's raising may each take, how long a card may wait for its answer
/// (the method's `ask_within`, inside its `bound_secs` by the contract's margin), and the call's own deadline, the same
/// `total_until` its call kernel gets, which every wait is cut to (rule 4: the inner bound shorter), so deciding never
/// spends the call's bound and leaves an Allow that can't be sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub read_within: Duration,
    pub ask_within: Duration,
    pub until: Host,
    /// The room left for the send itself (the call policy's `min_bound`): every wait ends that long before `until`, so
    /// a yes answered late is still sent rather than refused at Start (M's nit).
    pub keep: Duration,
}

/// The refusal's word when a wait has no room left before the call's deadline.
pub const NO_ROOM: &str = "no-room-to-decide";

/// What the host came to: the decision as decide said it, and what it couldn't read, by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decided {
    pub decision: Decision,
    pub said: Vec<String>,
}

/// The most of a summary a card shows, in characters: past it, the summary is cut and ends in [`CUT`].
pub const SUMMARY_MAX: usize = 200;
/// The mark a cut summary ends in.
pub const CUT: char = '…';

/// `summary`, cut to [`SUMMARY_MAX`] characters and marked when it was longer.
#[must_use]
pub fn capped(summary: &str) -> String {
    if summary.chars().count() <= SUMMARY_MAX {
        return summary.to_owned();
    }
    summary.chars().take(SUMMARY_MAX - 1).chain(std::iter::once(CUT)).collect()
}

/// The caller's strength, read from what the judge proved (M m/81922, T's placed-is-proven): Verified when a token
/// proved a principal, or when the name is proven at least Placed (Agora's kernel-proven placement with the lane's live
/// lease); a name only claimed stays Claimed.
#[must_use]
pub fn strength(subject: &Subject) -> Strength {
    let placed = subject.name.as_ref().is_some_and(|(_, proof)| *proof >= Proof::Placed);
    if subject.principal.is_some() || placed { Strength::Verified } else { Strength::Claimed }
}

/// One wait, cut to what is left of the call's bound: `ask` is begun only when there is room.
enum Waited<T> {
    Said(Result<T, String>),
    /// Not answered within this long.
    Silent(Duration),
    /// The call's deadline had passed before it began: never started.
    NoRoom,
}

async fn wait<'a, T>(
    clock: &Clock,
    bounds: Bounds,
    within: Duration,
    ask: impl FnOnce() -> Answer<'a, T>,
) -> Waited<T> {
    let left = bounds.until.saturating_since(clock.now_host()).saturating_sub(bounds.keep);
    if left.is_zero() {
        return Waited::NoRoom;
    }
    let within = within.min(left);
    match clock.timeout(within, ask()).await {
        Ok(said) => Waited::Said(said),
        Err(_) => Waited::Silent(within),
    }
}

/// Fill `ask`'s consent through `consents`, each wait bounded on `clock` and cut to the call's deadline, and decide.
pub async fn decided(consents: &dyn Consents, ask: Ask<'_>, bounds: Bounds, clock: &Clock) -> Decided {
    let mut said = Vec::new();
    let capability = ask.method.capability.clone();
    let read = || consents.grants(ask.subject, &capability, &ask.resource);
    let consent = match wait(clock, bounds, bounds.read_within, read).await {
        Waited::Said(Ok(Granted::Allow { grant })) => Consent::Allow { grant },
        Waited::Said(Ok(Granted::Deny)) => Consent::Deny,
        Waited::Said(Ok(Granted::Ask)) => asked(consents, &ask, &capability, bounds, clock, &mut said).await,
        Waited::Said(Err(why)) => {
            said.push(format!("grants-unread: {why}: no grant is filled, so it is refused"));
            Consent::Deny
        }
        Waited::Silent(within) => {
            said.push(format!(
                "grants-unread: no answer within {} s: no grant is filled, so it is refused",
                within.as_secs()
            ));
            Consent::Deny
        }
        Waited::NoRoom => {
            said.push(format!("{NO_ROOM}: the call's bound had passed before its grants were read: refused"));
            Consent::Deny
        }
    };
    let request = decide::Request {
        caller: Caller { registry: ask.registry.to_owned(), strength: strength(ask.subject) },
        method: ask.method,
        target: ask.target,
        consent,
        bindings: ask.bindings,
        args: ask.args,
    };
    Decided { decision: decide::decide(&request), said }
}

/// An Ask: a card raised and its answer awaited within `ask_within`, each cut to the call's deadline. A card that
/// couldn't be raised is Deny; one not answered in time is `Ask { card }`, left open for the person.
async fn asked(
    consents: &dyn Consents,
    ask: &Ask<'_>,
    capability: &str,
    bounds: Bounds,
    clock: &Clock,
    said: &mut Vec<String>,
) -> Consent {
    let summary = capped(ask.summary);
    let raise = || consents.raise(ask.subject, capability, &ask.resource, &summary);
    let card = match wait(clock, bounds, bounds.read_within, raise).await {
        Waited::Said(Ok(card)) => card,
        Waited::Said(Err(why)) => {
            said.push(format!("card-unraised: {why}: the person can't be asked, so it is refused"));
            return Consent::Deny;
        }
        Waited::Silent(within) => {
            said.push(format!(
                "card-unraised: no answer within {} s: the person can't be asked, so it is refused",
                within.as_secs()
            ));
            return Consent::Deny;
        }
        Waited::NoRoom => {
            said.push(format!("{NO_ROOM}: the call's bound passed before a card could be raised: refused"));
            return Consent::Deny;
        }
    };
    match wait(clock, bounds, bounds.ask_within, || consents.answer(&card)).await {
        Waited::Said(Ok(Answered::Allowed { grant })) => Consent::Allow { grant },
        Waited::Said(Ok(Answered::Denied)) => Consent::Deny,
        Waited::Said(Err(why)) => {
            said.push(format!("card-unread: {why}: card {card} stays open for the person"));
            Consent::Ask { card }
        }
        Waited::Silent(within) => {
            said.push(format!("card-unanswered: within {} s: card {card} stays open for the person", within.as_secs()));
            Consent::Ask { card }
        }
        Waited::NoRoom => {
            said.push(format!("{NO_ROOM}: the call's bound passed before card {card} could be awaited: it stays open"));
            Consent::Ask { card }
        }
    }
}
