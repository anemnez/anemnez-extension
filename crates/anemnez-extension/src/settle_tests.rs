//! The one reader's rows (D m/100757; E's [one-reader]): what a method declares, and what one call of it comes to.

use super::*;
use crate::options::{Callers, Effect, Permission, Presence, ResultShape};

fn options(settle: Settle, target_from: Option<&str>) -> MethodOptions {
    let mut options = MethodOptions::new(
        "Edit a message",
        ResultShape::One,
        Effect::Act,
        Presence::Full,
        Permission::Ask,
        Callers::Agent,
    );
    options.settle = settle;
    options.target_from = target_from.map(str::to_owned);
    options
}

/// [safe-default]: a method that says nothing settles by read-back, at every call. SEEN RED with `Settle`'s default
/// `Resend`: a fresh method read `Resend`.
#[test]
fn a_method_that_says_nothing_settles_by_read_back() {
    let unsaid = options(Settle::default(), None);
    assert_eq!(unsaid.settle, Settle::ByReadBack);
    assert_eq!(declared(&unsaid), Ok(Settle::ByReadBack));
    assert_eq!(at_call(&unsaid, None), Ok(Settle::ByReadBack));
    let json = serde_json::to_string(&unsaid).expect("writes");
    assert!(!json.contains("settle") && !json.contains("target_from"), "unsaid is written as before: {json}");
}

/// [resend-needs-a-target]: a `Resend` with no target is a create's, refused by name. SEEN RED with `declared_of`
/// answering the settle as written: a create read `Ok(Resend)`.
#[test]
fn a_resend_with_no_target_is_a_create() {
    assert_eq!(declared(&options(Settle::Resend, None)), Err(RESEND_ON_A_CREATE));
    assert_eq!(declared(&options(Settle::Resend, Some(""))), Err(RESEND_ON_A_CREATE));
    assert_eq!(declared(&options(Settle::Resend, Some("message"))), Ok(Settle::Resend));
}

/// [target-read-by-value]: a call whose target field is empty or absent has its resend refused by name, and a call that
/// names its target resends. SEEN RED with `at_call` answering `declared` alone: an empty target read `Ok(Resend)`.
#[test]
fn an_empty_target_at_the_call_refuses_the_resend_by_name() {
    let edit = options(Settle::Resend, Some("message"));
    assert_eq!(at_call(&edit, Some("1700000000.000100")), Ok(Settle::Resend));
    assert_eq!(at_call(&edit, Some("")), Err(NO_TARGET));
    assert_eq!(at_call(&edit, None), Err(NO_TARGET));
    assert_eq!(at_call(&options(Settle::ByReadBack, Some("message")), None), Ok(Settle::ByReadBack));
}
