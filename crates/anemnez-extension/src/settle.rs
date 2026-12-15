//! How a method's unclear write settles, and where its existing target is read from (CONTRACT.md §1, the `settle` and
//! `target_from` options; D m/100757, S m/100753, m/100755, E m/100756).
//!
//! Both are the method's own options, so the descriptor check and every face read one source (rule 15). A write that
//! went out unanswered settles by reading back its marker ([`Settle::ByReadBack`], every method that says nothing), or,
//! for a write to a target state the vendor makes idempotent, by sending it again ([`Settle::Resend`]). Only a method
//! that names its existing target (`target_from`: Edit's message id) may resend: a create has no target, and sending
//! one again makes a second ([resend-needs-a-target]). At the call the target is read by value, never guessed from a
//! method's name ([target-read-by-value]): a call whose target field is empty settles by read-back, as today.
//!
//! [`declared`] and [`at_call`] are the one reader ([one-reader], E): the descriptor check refuses by the first, and a
//! connector's loop asks the second, so the two can't disagree.

use serde::{Deserialize, Serialize};

use crate::options::MethodOptions;

/// How a write that went out unanswered settles (CONTRACT.md §1, option 21). `#[non_exhaustive]`, so a new way is a
/// minor release: a reader that doesn't know one refuses the descriptor `settle-unknown`, never reads it as the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[non_exhaustive]
pub enum Settle {
    /// Read back by the write's marker (CONNECTOR.md §1): what every method that says nothing does.
    #[default]
    ByReadBack,
    /// Sent again within the call's whole bound: a target-state write the provider makes idempotent (Slack's
    /// `chat.update` with the same text, Telegram's `editMessageText`, which answers "not modified"), never a send, a
    /// post or any create. Only on a method that names its target (`target_from`).
    Resend,
}

/// Whether `settle` is the default, [`Settle::ByReadBack`]: what an options' writer leaves unsaid.
pub(crate) fn is_by_read_back(settle: &Settle) -> bool {
    matches!(settle, Settle::ByReadBack)
}

/// A `Resend` declared on a method that names no target: a create, which sending again would make twice.
pub const RESEND_ON_A_CREATE: &str = "resend-on-a-create";
/// What to do about a resend on a create.
pub const RESEND_ON_A_CREATE_FIX: &str = "state target_from, the request field naming the existing thing the write \
                                          sets; a method with no target (a send, a post, any create) settles by \
                                          read-back: leave settle unsaid";
/// A call to a resending method whose target field is empty: its resend is refused, and it settles by read-back.
pub const NO_TARGET: &str = "no-target";
/// What to do about a call with no target.
pub const NO_TARGET_FIX: &str = "fill the request's target_from field with the thing the write sets: with it empty, \
                                 an unclear write is never sent again";

/// How `options`' write settles, as the method declares it: `Err(RESEND_ON_A_CREATE)` for a `Resend` with no
/// `target_from`. The descriptor check's reading, and [`at_call`]'s first step.
///
/// # Errors
/// [`RESEND_ON_A_CREATE`], by name.
pub fn declared(options: &MethodOptions) -> Result<Settle, &'static str> {
    declared_of(options.settle, options.target_from.as_deref())
}

/// The one rule [resend-needs-a-target]: a `Resend` with no target is a create's.
fn declared_of(settle: Settle, target_from: Option<&str>) -> Result<Settle, &'static str> {
    match (settle, target_from) {
        (Settle::Resend, None | Some("")) => Err(RESEND_ON_A_CREATE),
        (settle, _) => Ok(settle),
    }
}

/// How one call of `options`' method settles, its target read by value from the request (`target`: the value of its
/// `target_from` field, none when absent): as declared, except that a `Resend` whose target is empty or absent is
/// refused for this call ([target-read-by-value]), and the call settles by read-back, as a method that says nothing.
///
/// # Errors
/// [`NO_TARGET`] (or [`RESEND_ON_A_CREATE`] for options that were never checked), by name: the caller settles the call
/// [`Settle::ByReadBack`] and says the name.
pub fn at_call(options: &MethodOptions, target: Option<&str>) -> Result<Settle, &'static str> {
    match (declared(options)?, target) {
        (Settle::Resend, None | Some("")) => Err(NO_TARGET),
        (settle, _) => Ok(settle),
    }
}

/// Why a method's `target_from` or `settle` is refused at the descriptor check
/// ([`crate::descriptor::DescriptorRefusal::Settle`]). `#[non_exhaustive]`: a reader reports one by [`SettleRefusal::name`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SettleRefusal {
    /// `target-from`: the field isn't a top-level, non-repeated string of the request (why, naming it).
    TargetFrom(String),
    /// [`RESEND_ON_A_CREATE`]: a `Resend` with no `target_from`.
    ResendOnACreate,
    /// `settle-unknown`: a settle this build doesn't know (its number), never read as the default.
    Unknown(i32),
}

impl SettleRefusal {
    /// Its name, as a bridge reports it.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            SettleRefusal::TargetFrom(_) => "target-from",
            SettleRefusal::ResendOnACreate => RESEND_ON_A_CREATE,
            SettleRefusal::Unknown(_) => "settle-unknown",
        }
    }
}

impl std::fmt::Display for SettleRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = self.name();
        match self {
            SettleRefusal::TargetFrom(why) => write!(f, "{name}: {why}"),
            SettleRefusal::ResendOnACreate => write!(f, "{name}: it resends with no target; {RESEND_ON_A_CREATE_FIX}"),
            SettleRefusal::Unknown(n) => write!(f, "{name}: {n} is no settle this build knows"),
        }
    }
}

/// A method's `target_from` and `settle` as the descriptor wrote them, checked against its
/// request `input` (the descriptor's check, [`crate::descriptor::check_descriptor`]): each refusal it earns is pushed
/// onto `refused`, `target-from`, `settle-unknown` and `resend-on-a-create` by name.
pub(crate) fn checked(
    path: &str,
    raw: &crate::descriptor::wire::MethodOptions,
    input: Option<&prost_types::DescriptorProto>,
    refused: &mut Vec<crate::descriptor::DescriptorRefusal>,
) -> (Option<String>, Settle) {
    use crate::descriptor::DescriptorRefusal;
    let target_from = raw.target_from.as_ref().map(|t| t.field.as_str()).and_then(|field| {
        match input.map(|input| check_target_from(input, field)) {
            Some(Ok(())) => Some(field.to_owned()),
            Some(Err(why)) => {
                refused.push(DescriptorRefusal::Settle(path.to_owned(), SettleRefusal::TargetFrom(why)));
                None
            }
            None => {
                refused.push(DescriptorRefusal::InputUnknown(path.to_owned()));
                None
            }
        }
    });
    let settle = match raw.settle {
        0 | 1 => Settle::ByReadBack,
        2 => Settle::Resend,
        // A value this build doesn't know: a newer descriptor's, refused, never read as the default (rule 8).
        other => {
            refused.push(DescriptorRefusal::Settle(path.to_owned(), SettleRefusal::Unknown(other)));
            Settle::ByReadBack
        }
    };
    // A target_from refused above reads as none here too: its own refusal is the one said, never also as a create.
    if declared_of(settle, target_from.as_deref()).is_err() && target_said_well(refused, path) {
        refused.push(DescriptorRefusal::Settle(path.to_owned(), SettleRefusal::ResendOnACreate));
    }
    (target_from, settle)
}

/// Whether no `target-from` refusal of `path` is among `refused`: a method that named a target wrongly is refused for
/// that, never also as a create.
fn target_said_well(refused: &[crate::descriptor::DescriptorRefusal], path: &str) -> bool {
    !refused.iter().any(
        |r| matches!(r, crate::descriptor::DescriptorRefusal::Settle(p, SettleRefusal::TargetFrom(_)) if p == path),
    )
}

/// A method's `target_from` `field`, checked against its request `input`: a top-level, non-repeated string field, as a
/// keyed route's key is. Its words name the field.
pub(crate) fn check_target_from(input: &prost_types::DescriptorProto, field: &str) -> Result<(), String> {
    use crate::options::RouteKeyRefusal;
    crate::options::check_route_key(input, field).map(|_| ()).map_err(|why| match why {
        RouteKeyRefusal::NoSuchField { message, .. } => format!("'{field}' is not a top-level field of {message}"),
        RouteKeyRefusal::NotAString { message, .. } => format!("'{field}' of {message} is not a string"),
        RouteKeyRefusal::Repeated { message, .. } => format!("'{field}' of {message} is repeated"),
    })
}

#[cfg(test)]
#[path = "settle_tests.rs"]
mod tests;
