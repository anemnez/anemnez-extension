//! What a caller is shown of a method, and whether its call is admitted, decided once (ergon:M/faces-visible-per-caller;
//! D m/80294 faces/visible-per-caller, shape D m/90681). One function, [`judge`], answers both: a face shows what it
//! admits, and a caller that names a method it wasn't shown is refused by the server with the same why
//! (shown-is-the-admission). Hiding is never the guard.
//!
//! A call is judged by who makes it ([`Party`], read by the host from the call's judged caller), the method's options
//! (its `callers`, `presence` and `permission`, through [`crate::exposure`]) and what the product's grants say of that
//! party and method ([`Grants`]). Consent, a person's signed loosening, isn't read in this first cut: a grant may
//! tighten a method's default, never loosen it.
//!
//! Pure (rule 1): the host reads the grants and hands in their answer, [`Granted`]. A grants store that couldn't be read
//! is [`Granted::Unread`], never "no grant": a method then shows as Ask at most, its why [`GRANTS_UNREAD`], and is
//! admitted the same (unread-grants-hide-nothing-silently).

use crate::caller::Principal;
use crate::describe::MethodShown;
use crate::exposure::{exposure, raised};
use crate::options::{Callers, MethodOptions, Permission, Presence};

/// An agent's call to a method whose callers aren't agents.
pub const NOT_FOR_AGENT: &str = "not-for-agent";
/// An owner's call to a method only products call.
pub const NOT_FOR_OWNER: &str = "not-for-owner";
/// A product's call to a method only its owner calls.
pub const NOT_FOR_PRODUCT: &str = "not-for-product";
/// An agent's call to a method whose presence is hidden: never offered on an agent face.
pub const NOT_LISTED: &str = "not-listed";
/// A method whose own default is DENY.
pub const DENIED_BY_DEFAULT: &str = "denied-by-default";
/// A method the product's grants deny this caller.
pub const DENIED_BY_GRANT: &str = "denied-by-grant";
/// The product's grants couldn't be read: the method asks at most, and says so.
pub const GRANTS_UNREAD: &str = "grants-unread";

/// Every name [`judge`] answers a hidden method with, in one list, so a face teaches each.
pub const HIDDEN_WHYS: [&str; 6] =
    [NOT_FOR_AGENT, NOT_FOR_OWNER, NOT_FOR_PRODUCT, NOT_LISTED, DENIED_BY_DEFAULT, DENIED_BY_GRANT];

/// Who makes a call, as the method's `callers` names them: the host reads it from the call's judged caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Party {
    /// An agent, through an agent face (Agora's stamp, a carried caller): reaches `callers: AGENT` methods only.
    Agent,
    /// The product's owner, a person at their own CLI: reaches agent and owner methods.
    Owner,
    /// Another product, by its code identity: reaches product and agent methods.
    Product,
}

impl Party {
    /// Whether `callers` names this party, and if not, why by name.
    fn reaches(self, callers: Callers) -> Result<(), &'static str> {
        match (self, callers) {
            (Party::Agent, Callers::Agent)
            | (Party::Owner, Callers::Agent | Callers::Owner)
            | (Party::Product, Callers::Agent | Callers::Product) => Ok(()),
            (Party::Agent, _) => Err(NOT_FOR_AGENT),
            (Party::Owner, _) => Err(NOT_FOR_OWNER),
            (Party::Product, _) => Err(NOT_FOR_PRODUCT),
        }
    }
}

/// What a product's grants say of one party and method.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Granted {
    /// Nothing: the method's own default stands.
    Unset,
    /// A permission of the product's, which tightens the default and never loosens it.
    Set(Permission),
    /// The grants couldn't be read: unknown, never "nothing" (rule 5). The method asks at most.
    Unread,
}

/// A product's grants, read by the host before it judges: the seam a store of per-caller grants plugs into.
pub trait Grants: Send + Sync {
    /// What the grants say of `party`'s calls to `path`, made for `principal`: the one the plane judged, read from the
    /// caller as the plane reads it (`Caller::on_behalf`), `None` when no token proved one. A grant's scope names its
    /// principal (CONTRACT a-grant-is-scoped-with-reach), so two agents of one party may each be answered their own
    /// (E m/91164 grants-know-who-asks), and a face caches what it showed by principal.
    fn granted(&self, party: Party, principal: Option<&Principal>, path: &str) -> Granted;

    /// Moves whenever any answer may have changed, so a face that showed a caller its methods asks again and tells the
    /// caller (Agora's `tools/list_changed`): a-change-is-told. Grants that never change answer one value for good.
    fn generation(&self) -> u64;
}

/// The grants of a product that keeps none: every answer [`Granted::Unset`], and it never changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NoGrants;

impl Grants for NoGrants {
    fn granted(&self, _: Party, _: Option<&Principal>, _: &str) -> Granted {
        Granted::Unset
    }

    fn generation(&self) -> u64 {
        0
    }
}

/// One method as one party sees it: shown with its presence and permission, or hidden, each with why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Judged {
    /// Shown, and admitted at `permission` (an Ask is admitted and then asks). `why` is empty, or [`GRANTS_UNREAD`].
    Shown { presence: Presence, permission: Permission, why: &'static str },
    /// Hidden, and refused with `why` when called anyway: one of [`HIDDEN_WHYS`].
    Hidden { why: &'static str },
}

impl Judged {
    /// The server's admission: the permission a call is held to, or the refusal's name, the same why it was hidden with.
    ///
    /// # Errors
    /// The hidden method's why.
    pub fn admits(self) -> Result<Permission, &'static str> {
        match self {
            Judged::Shown { permission, .. } => Ok(permission),
            Judged::Hidden { why } => Err(why),
        }
    }

    /// The Describe entry for `path`.
    #[must_use]
    pub fn entry(self, path: impl Into<String>) -> MethodShown {
        match self {
            Judged::Shown { presence, permission, why } => MethodShown::shown(path, presence, permission, why),
            Judged::Hidden { why } => MethodShown::hidden(path, why),
        }
    }
}

/// How `party` sees the method of `options`, its grants having answered `granted`: what a face shows and what the server
/// admits, from this one function.
#[must_use]
pub fn judge(options: &MethodOptions, party: Party, granted: Granted) -> Judged {
    if let Err(why) = party.reaches(options.callers) {
        return Judged::Hidden { why };
    }
    if party == Party::Agent && options.presence == Presence::Hidden {
        return Judged::Hidden { why: NOT_LISTED };
    }
    // The method's default, a person's act asking at least (one exposure for every face).
    let default = exposure(options).consent;
    if default == Permission::Deny {
        return Judged::Hidden { why: DENIED_BY_DEFAULT };
    }
    let (permission, why) = match granted {
        Granted::Unset => (default, ""),
        Granted::Set(Permission::Deny) => return Judged::Hidden { why: DENIED_BY_GRANT },
        Granted::Set(set) => (raised(default, set), ""),
        Granted::Unread => (raised(default, Permission::Ask), GRANTS_UNREAD),
    };
    Judged::Shown { presence: options.presence, permission, why }
}

#[cfg(test)]
#[path = "visible_tests.rs"]
mod tests;
