//! A row per §6d precondition, then a walk over every combination of caller strength, consent's answer, binding set,
//! method kind, fields and policy facts, checking the claims' invariants on each decision.

use super::*;

fn binding(id: &str, registry: &str, owners: &[&str], words: &[&str]) -> Binding {
    Binding {
        id: id.into(),
        host: "github.com".into(),
        scope: owners.iter().map(|o| (*o).to_string()).collect(),
        registry: registry.into(),
        words: words.iter().map(|w| (*w).to_string()).collect(),
        title_rule: false,
        merge_by_person: false,
    }
}

fn personal() -> Binding {
    binding("anemnez", "personal", &["anemnez"], &[])
}

fn work() -> Binding {
    let mut b = binding("ybor", "work", &["ybor-org"], &["outcome"]);
    b.title_rule = true;
    b.merge_by_person = true;
    b
}

fn request<'a>(bindings: &'a [Binding], registry: &str, owner: &str, kind: Kind) -> Request<'a> {
    Request {
        caller: Caller { registry: registry.into(), strength: Strength::Verified },
        method: Method { name: "PullRequests.Open".into(), capability: "github.pr.write".into(), kind },
        target: Target { host: "github.com".into(), owner: owner.into() },
        consent: Consent::Allow { grant: "g1".into() },
        bindings,
        args: Args::default(),
    }
}

fn refused(decision: Decision) -> Vec<Unmet> {
    match decision {
        Decision::Refuse(unmet) => unmet,
        Decision::Allow { binding, .. } => panic!("allowed through {binding}"),
    }
}

#[test]
fn a_granted_call_through_its_one_binding_is_allowed() {
    let bindings = [personal(), work()];
    let r = request(&bindings, "personal", "Anemnez", Kind::Write);
    assert_eq!(decide(&r), Decision::Allow { binding: "anemnez".into(), grant: "g1".into(), fields: vec![] });
}

#[test]
fn consent_denied_or_asking_is_refused_with_its_fix() {
    let bindings = [personal()];
    let mut r = request(&bindings, "personal", "anemnez", Kind::Read);
    r.consent = Consent::Deny;
    let unmet = refused(decide(&r));
    assert!(matches!(&unmet[..], [Unmet::NoGrant { .. }]), "{unmet:?}");
    assert!(unmet[0].fix().contains("iris raise github.pr.write github.com/anemnez"));
    r.consent = Consent::Ask { card: "c7".into() };
    assert_eq!(refused(decide(&r)), vec![Unmet::GrantAsks { card: "c7".into() }]);
}

#[test]
fn no_binding_for_the_owner_is_refused_by_name() {
    let bindings = [personal()];
    let r = request(&bindings, "personal", "someone-else", Kind::Read);
    assert_eq!(refused(decide(&r)), vec![Unmet::NoBinding { host: "github.com".into(), owner: "someone-else".into() }]);
}

#[test]
fn a_binding_outside_the_callers_registry_is_refused() {
    let bindings = [work()];
    let r = request(&bindings, "personal", "ybor-org", Kind::Read);
    assert!(matches!(&refused(decide(&r))[..], [Unmet::CrossesRegistry { .. }]));
}

/// [decide-never-allows-a-claimed-work-write]
#[test]
fn a_claimed_caller_never_writes_through_a_work_binding_but_may_read() {
    let bindings = [work()];
    let mut r = request(&bindings, "work", "ybor-org", Kind::Write);
    r.caller.strength = Strength::Claimed;
    r.args.title_matches = Some(true);
    assert_eq!(refused(decide(&r)), vec![Unmet::NeedsVerified { binding: "ybor".into() }]);
    r.method.kind = Kind::Read;
    assert!(matches!(decide(&r), Decision::Allow { .. }), "a read on a claimed caller is recorded as claimed");
}

#[test]
fn a_title_off_the_bindings_pattern_is_refused_and_a_merge_needs_the_persons_act() {
    let bindings = [work()];
    let mut r = request(&bindings, "work", "ybor-org", Kind::Write);
    r.args.title_matches = Some(false);
    assert_eq!(refused(decide(&r)), vec![Unmet::TitleUnmatched { binding: "ybor".into() }]);
    let mut r = request(&bindings, "work", "ybor-org", Kind::Merge);
    r.args.title_matches = Some(true);
    assert!(matches!(&refused(decide(&r))[..], [Unmet::PersonActOnly { .. }]));
    r.args.person_act = true;
    assert!(matches!(decide(&r), Decision::Allow { .. }));
}

/// [no-lane-words-leave-without-the-bindings-list], D's [mirror-opts-in-to-words]
#[test]
fn a_text_field_the_binding_doesnt_list_never_leaves() {
    let bindings = [personal(), work()];
    let mut r = request(&bindings, "personal", "anemnez", Kind::Write);
    r.args.fields = vec!["outcome".into()];
    assert_eq!(refused(decide(&r)), vec![Unmet::WordsNotAllowed { fields: vec!["outcome".into()] }]);
    let mut r = request(&bindings, "work", "ybor-org", Kind::Write);
    r.args.fields = vec!["outcome".into()];
    r.args.title_matches = Some(true);
    assert!(matches!(decide(&r), Decision::Allow { ref fields, .. } if *fields == ["outcome"]));
}

/// [a-refusal-names-every-unmet-precondition]
#[test]
fn a_request_with_three_faults_names_all_three() {
    let bindings = [work()];
    let mut r = request(&bindings, "personal", "ybor-org", Kind::Write);
    r.consent = Consent::Deny;
    r.args.fields = vec!["why".into()];
    let unmet = refused(decide(&r));
    assert!(unmet.iter().any(|u| matches!(u, Unmet::NoGrant { .. })), "{unmet:?}");
    assert!(unmet.iter().any(|u| matches!(u, Unmet::CrossesRegistry { .. })), "{unmet:?}");
    assert!(unmet.iter().any(|u| matches!(u, Unmet::WordsNotAllowed { .. })), "{unmet:?}");
}

/// D's [an-unchecked-title-is-unmatched] (m/66444): a write through a title_rule binding the host never checked is
/// refused, never let through.
#[test]
fn a_title_the_host_never_checked_is_refused() {
    let bindings = [work()];
    let r = request(&bindings, "work", "ybor-org", Kind::Write);
    assert_eq!(r.args.title_matches, None);
    assert_eq!(refused(decide(&r)), vec![Unmet::TitleUnchecked { binding: "ybor".into() }]);
}

/// D's [scope-is-one-case]: a scope or host entry not in lowercase is refused at load, so matching and overlap
/// compare one form.
#[test]
fn a_mixed_case_scope_or_host_is_refused_at_load() {
    let a = binding("a", "personal", &["Anemnez"], &[]);
    assert_eq!(check_bindings(&[a]), Err(BindingError::NotLowercase { id: "a".into(), entry: "Anemnez".into() }));
    let mut b = binding("b", "personal", &["anemnez"], &[]);
    b.host = "GitHub.com".into();
    assert_eq!(check_bindings(&[b]), Err(BindingError::NotLowercase { id: "b".into(), entry: "GitHub.com".into() }));
}

#[test]
fn mapping_a_person_is_a_persons_act_whatever_the_binding() {
    let bindings = [personal()];
    let r = request(&bindings, "personal", "anemnez", Kind::MapPerson);
    assert!(matches!(&refused(decide(&r))[..], [Unmet::PersonActOnly { .. }]));
}

#[test]
fn overlapping_bindings_are_refused_at_load() {
    let a = binding("a", "personal", &["anemnez", "prova-rs"], &[]);
    let b = binding("b", "personal", &["prova-rs"], &[]);
    assert_eq!(
        check_bindings(&[a.clone(), b]),
        Err(BindingError::Overlap {
            a: "a".into(),
            b: "b".into(),
            host: "github.com".into(),
            owner: "prova-rs".into()
        })
    );
    let mut ghes = binding("b", "personal", &["prova-rs"], &[]);
    ghes.host = "ghes.example.com".into();
    assert_eq!(check_bindings(&[a.clone(), ghes]), Ok(()), "another host is another forge");
    assert_eq!(check_bindings(&[a.clone(), a]), Err(BindingError::DuplicateId { id: "a".into() }));
}

#[test]
fn every_combination_keeps_the_claims() {
    let sets: Vec<Vec<Binding>> = vec![
        vec![],
        vec![personal()],
        vec![work()],
        vec![personal(), work()],
        vec![work(), binding("dup", "work", &["ybor-org"], &["outcome", "why"])],
    ];
    let consents = [Consent::Allow { grant: "g".into() }, Consent::Ask { card: "c".into() }, Consent::Deny];
    let kinds = [Kind::Read, Kind::Write, Kind::Merge, Kind::MapPerson];
    let fields: [&[&str]; 3] = [&[], &["outcome"], &["outcome", "why"]];
    for set in &sets {
        for registry in ["personal", "work"] {
            for strength in [Strength::Verified, Strength::Claimed] {
                for consent in &consents {
                    for kind in kinds {
                        for owner in ["anemnez", "ybor-org", "nobody"] {
                            for f in fields {
                                for title in [None, Some(true), Some(false)] {
                                    for person_act in [false, true] {
                                        let r = Request {
                                            caller: Caller { registry: registry.into(), strength },
                                            method: Method { name: "m".into(), capability: "c".into(), kind },
                                            target: Target { host: "github.com".into(), owner: owner.into() },
                                            consent: consent.clone(),
                                            bindings: set,
                                            args: Args {
                                                fields: f.iter().map(|s| (*s).to_string()).collect(),
                                                title_matches: title,
                                                person_act,
                                            },
                                        };
                                        holds(&r, &decide(&r));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The claims, on one decision.
fn holds(r: &Request<'_>, d: &Decision) {
    match d {
        Decision::Allow { binding, fields, .. } => {
            let found = bindings_for(r.bindings, &r.target);
            assert_eq!(found.len(), 1, "Allow names exactly one binding: {r:?}");
            let b = found[0];
            assert_eq!(&b.id, binding);
            assert!(matches!(r.consent, Consent::Allow { .. }), "never allowed without consent's grant: {r:?}");
            assert!(
                !(r.method.kind.writes() && b.registry == WORK_REGISTRY && r.caller.strength == Strength::Claimed),
                "a claimed work write allowed: {r:?}"
            );
            assert!(fields.iter().all(|f| b.words.contains(f)), "a field off the binding's words left: {r:?}");
            assert_eq!(b.registry, r.caller.registry, "crossed a registry: {r:?}");
            assert!(
                !(r.method.kind.writes() && b.title_rule && r.args.title_matches != Some(true)),
                "a title_rule write allowed without a checked title: {r:?}"
            );
        }
        Decision::Refuse(unmet) => {
            assert!(!unmet.is_empty(), "a refusal names something: {r:?}");
            for u in unmet {
                assert!(!u.fix().is_empty() && !u.whose().is_empty());
            }
            // Two independent faults are both named: consent and the binding's absence.
            if matches!(r.consent, Consent::Deny) && bindings_for(r.bindings, &r.target).is_empty() {
                assert!(unmet.iter().any(|u| matches!(u, Unmet::NoGrant { .. })));
                assert!(unmet.iter().any(|u| matches!(u, Unmet::NoBinding { .. })));
            }
        }
    }
}
