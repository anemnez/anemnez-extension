//! What a caller is shown and what it is admitted, from one function (ergon:M/faces-visible-per-caller; D m/90681).

use super::{
    DENIED_BY_DEFAULT, DENIED_BY_GRANT, GRANTS_UNREAD, Granted, Grants, Judged, NOT_FOR_AGENT, NOT_FOR_OWNER,
    NOT_FOR_PRODUCT, NOT_LISTED, NoGrants, Party, judge,
};
use crate::caller::Principal;
use crate::options::{Callers, Effect, MethodOptions, Permission, Presence, ResultShape};

fn method(callers: Callers, presence: Presence, permission: Permission) -> MethodOptions {
    MethodOptions::new("a method", ResultShape::One, Effect::Write, presence, permission, callers)
}

/// D m/90681 [shown-is-the-admission]: an agent isn't shown the owner-only method, and when it names that method
/// anyway, the server's admission refuses it with the same why. The owner is shown it and admitted. Red with the
/// callers left unread.
#[test]
fn an_agent_calling_the_owner_only_method_it_wasnt_shown_is_refused_with_the_same_why() {
    let unstick = method(Callers::Owner, Presence::Full, Permission::Allow);
    let seen = judge(&unstick, Party::Agent, Granted::Unset);
    assert_eq!(seen, Judged::Hidden { why: NOT_FOR_AGENT });
    let entry = seen.entry("/p.v1.P/Unstick");
    assert!(!entry.is_shown() && entry.why == NOT_FOR_AGENT, "{entry:?}");
    assert_eq!(seen.admits(), Err(NOT_FOR_AGENT), "named anyway, refused with the why it was hidden with");
    assert_eq!(judge(&unstick, Party::Owner, Granted::Unset).admits(), Ok(Permission::Allow));
}

/// Each party reaches what its `callers` names: an agent its own, the owner an agent's and its own, a product an
/// agent's and its own; and each refusal names the party.
#[test]
fn each_party_reaches_the_methods_its_callers_name() {
    use Callers::{Agent, Owner, Product};
    let rows = [
        (Party::Agent, Agent, Ok(())),
        (Party::Agent, Owner, Err(NOT_FOR_AGENT)),
        (Party::Agent, Product, Err(NOT_FOR_AGENT)),
        (Party::Owner, Agent, Ok(())),
        (Party::Owner, Owner, Ok(())),
        (Party::Owner, Product, Err(NOT_FOR_OWNER)),
        (Party::Product, Agent, Ok(())),
        (Party::Product, Owner, Err(NOT_FOR_PRODUCT)),
        (Party::Product, Product, Ok(())),
    ];
    for (party, callers, reaches) in rows {
        let judged = judge(&method(callers, Presence::Full, Permission::Allow), party, Granted::Unset);
        assert_eq!(judged.admits().map(|_| ()), reaches, "{party:?} on {callers:?}");
    }
}

/// A hidden presence is no agent face, as exposure says; the owner still reaches it. A method denied by its own
/// default is hidden from everyone.
#[test]
fn a_hidden_presence_hides_from_agents_and_a_denied_default_from_all() {
    let hidden = method(Callers::Agent, Presence::Hidden, Permission::Allow);
    assert_eq!(judge(&hidden, Party::Agent, Granted::Unset), Judged::Hidden { why: NOT_LISTED });
    assert!(judge(&hidden, Party::Owner, Granted::Unset).admits().is_ok());
    let denied = method(Callers::Agent, Presence::Full, Permission::Deny);
    for party in [Party::Agent, Party::Owner, Party::Product] {
        assert_eq!(judge(&denied, party, Granted::Unset), Judged::Hidden { why: DENIED_BY_DEFAULT });
    }
}

/// A grant tightens the default and never loosens it in this cut: Ask over Allow asks, Allow over Ask still asks, and
/// Deny hides by its own name.
#[test]
fn a_grant_tightens_and_never_loosens() {
    let allow = method(Callers::Agent, Presence::Full, Permission::Allow);
    let ask = method(Callers::Agent, Presence::Full, Permission::Ask);
    assert_eq!(judge(&allow, Party::Agent, Granted::Set(Permission::Ask)).admits(), Ok(Permission::Ask));
    assert_eq!(judge(&ask, Party::Agent, Granted::Set(Permission::Allow)).admits(), Ok(Permission::Ask));
    assert_eq!(judge(&allow, Party::Agent, Granted::Set(Permission::Deny)), Judged::Hidden { why: DENIED_BY_GRANT });
}

/// D m/90681 [unread-grants-hide-nothing-silently]: grants that couldn't be read aren't "no grant". The method shows
/// as Ask at most, its why grants-unread, and admission holds the call to Ask the same. Red with Unread read as Unset
/// (Allow, no why).
#[test]
fn unread_grants_ask_at_most_and_say_so() {
    let allow = method(Callers::Agent, Presence::Full, Permission::Allow);
    let unread = judge(&allow, Party::Agent, Granted::Unread);
    assert_eq!(unread, Judged::Shown { presence: Presence::Full, permission: Permission::Ask, why: GRANTS_UNREAD });
    assert_eq!(unread.admits(), Ok(Permission::Ask));
    assert_eq!(unread.entry("/p.v1.P/Post").why, GRANTS_UNREAD);
    let denied = method(Callers::Agent, Presence::Full, Permission::Deny);
    assert_eq!(judge(&denied, Party::Agent, Granted::Unread), Judged::Hidden { why: DENIED_BY_DEFAULT });
}

/// D m/90681 [a-change-is-told]: grants say when they change, so a face asks again. A product's own grants move their
/// generation with each change; the product that keeps none never moves.
#[test]
fn grants_say_when_they_change_and_none_never_do() {
    struct Turned(std::sync::atomic::AtomicU64);
    impl Grants for Turned {
        fn granted(&self, _: Party, _: Option<&Principal>, _: &str) -> Granted {
            Granted::Set(Permission::Ask)
        }
        fn generation(&self) -> u64 {
            self.0.load(std::sync::atomic::Ordering::Acquire)
        }
    }
    let turned = Turned(0.into());
    let before = turned.generation();
    turned.0.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    assert_ne!(turned.generation(), before, "a change moves it");
    assert_eq!((NoGrants.generation(), NoGrants.granted(Party::Agent, None, "/p.v1.P/Post")), (0, Granted::Unset));
}

/// E m/91164 [grants-know-who-asks]: a store answers each agent by its own principal, so one agent is denied a method
/// the other is shown and admitted, each judged by its own answer, and an agent no token proved is the store's to
/// answer too. Red with the principal left out of the ask.
#[test]
fn a_store_denies_one_agent_and_not_the_other() {
    struct ByPrincipal(Principal);
    impl Grants for ByPrincipal {
        fn granted(&self, _: Party, principal: Option<&Principal>, _: &str) -> Granted {
            match principal {
                Some(p) if *p == self.0 => Granted::Set(Permission::Deny),
                Some(_) => Granted::Unset,
                None => Granted::Set(Permission::Ask),
            }
        }
        fn generation(&self) -> u64 {
            0
        }
    }
    let (denied, allowed) =
        (Principal::new("anemnez", "agent-a").unwrap(), Principal::new("anemnez", "agent-b").unwrap());
    let grants = ByPrincipal(denied.clone());
    let post = method(Callers::Agent, Presence::Full, Permission::Allow);
    let judged = |principal: Option<&Principal>| {
        judge(&post, Party::Agent, grants.granted(Party::Agent, principal, "/p.v1.P/Post"))
    };
    assert_eq!(judged(Some(&denied)), Judged::Hidden { why: DENIED_BY_GRANT });
    assert!(
        matches!(judged(Some(&allowed)), Judged::Shown { permission: Permission::Allow, .. }),
        "{:?}",
        judged(Some(&allowed))
    );
    assert!(matches!(judged(None), Judged::Shown { permission: Permission::Ask, .. }), "{:?}", judged(None));
}
