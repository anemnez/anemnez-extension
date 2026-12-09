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

use anemnez_clock::Clock;
use anemnez_connector::decide::{self, Args, Binding, Caller, Consent, Decision, Method, Strength, Target};
use anemnez_extension::caller::Subject;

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
    /// A card asking the person whether `subject` may `capability` on `resource`: its id.
    fn raise<'a>(&'a self, subject: &'a Subject, capability: &'a str, resource: &'a str) -> Answer<'a, String>;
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
    pub bindings: &'a [Binding],
    pub args: Args,
}

/// The bounds: how long the grants read and a card's raising may take, and how long a card may wait for its answer
/// (the method's `ask_within`, inside its `bound_secs` by the contract's margin).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub read_within: Duration,
    pub ask_within: Duration,
}

/// What the host came to: the decision as decide said it, and what it couldn't read, by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decided {
    pub decision: Decision,
    pub said: Vec<String>,
}

/// The caller's strength, read from what the judge proved: verified only when a token proved a principal.
#[must_use]
pub fn strength(subject: &Subject) -> Strength {
    if subject.principal.is_some() { Strength::Verified } else { Strength::Claimed }
}

/// Fill `ask`'s consent through `consents`, each wait bounded on `clock`, and decide.
pub async fn decided(consents: &dyn Consents, ask: Ask<'_>, bounds: Bounds, clock: &Clock) -> Decided {
    let mut said = Vec::new();
    let capability = ask.method.capability.clone();
    let read = clock.timeout(bounds.read_within, consents.grants(ask.subject, &capability, &ask.resource)).await;
    let consent = match read {
        Ok(Ok(Granted::Allow { grant })) => Consent::Allow { grant },
        Ok(Ok(Granted::Deny)) => Consent::Deny,
        Ok(Ok(Granted::Ask)) => asked(consents, &ask, &capability, bounds, clock, &mut said).await,
        Ok(Err(why)) => {
            said.push(format!("grants-unread: {why}: no grant is filled, so it is refused"));
            Consent::Deny
        }
        Err(_) => {
            said.push(format!(
                "grants-unread: no answer within {} s: no grant is filled, so it is refused",
                bounds.read_within.as_secs()
            ));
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

/// An Ask: a card raised and its answer awaited within `ask_within`. A card that couldn't be raised is Deny; one not
/// answered in time is `Ask { card }`, left open for the person.
async fn asked(
    consents: &dyn Consents,
    ask: &Ask<'_>,
    capability: &str,
    bounds: Bounds,
    clock: &Clock,
    said: &mut Vec<String>,
) -> Consent {
    let raised = clock.timeout(bounds.read_within, consents.raise(ask.subject, capability, &ask.resource)).await;
    let card = match raised {
        Ok(Ok(card)) => card,
        Ok(Err(why)) => {
            said.push(format!("card-unraised: {why}: the person can't be asked, so it is refused"));
            return Consent::Deny;
        }
        Err(_) => {
            said.push(format!(
                "card-unraised: no answer within {} s: the person can't be asked, so it is refused",
                bounds.read_within.as_secs()
            ));
            return Consent::Deny;
        }
    };
    match clock.timeout(bounds.ask_within, consents.answer(&card)).await {
        Ok(Ok(Answered::Allowed { grant })) => Consent::Allow { grant },
        Ok(Ok(Answered::Denied)) => Consent::Deny,
        Ok(Err(why)) => {
            said.push(format!("card-unread: {why}: card {card} stays open for the person"));
            Consent::Ask { card }
        }
        Err(_) => Consent::Ask { card },
    }
}
