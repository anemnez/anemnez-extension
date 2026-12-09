//! decide's host rows (M m/81853): a scripted consent seam, every bound on a ManualClock driven by `run_until`, never a
//! sleep and never a live Iris. decide's own rules are proven in anemnez-connector; these prove the host fills its
//! Request as the I/O came back, and fails closed when it didn't.

use std::sync::Mutex;

use anemnez_clock::ManualClock;
use anemnez_connector::decide::{Kind, Unmet};
use anemnez_extension::caller::{Name, Principal, Proof};
use tokio::sync::oneshot;

use super::*;

/// Real time a row may take before it fails as stuck.
const STUCK: Duration = Duration::from_secs(10);
const READ: Duration = Duration::from_secs(2);
const ASK: Duration = Duration::from_secs(20);
const KEEP: Duration = Duration::from_secs(2);

/// The bounds, the call's deadline `room` from now.
fn bounds(clock: &ManualClock, room: Duration) -> Bounds {
    Bounds { read_within: READ, ask_within: ASK, until: clock.clock().now_host() + room, keep: KEEP }
}

/// One scripted answer: given now, or never.
enum Says<T> {
    Now(Result<T, String>),
    Never,
}

/// The scripted seam: each call answers its script once, what was asked kept in order. A card's answer is a oneshot
/// the row may keep, so a late answer can be sent after the call has ended.
struct Scripted {
    grants: Mutex<Option<Says<Granted>>>,
    raise: Mutex<Option<Says<String>>>,
    answer: Mutex<Option<oneshot::Receiver<Answered>>>,
    asked: Mutex<Vec<String>>,
}

impl Scripted {
    fn new(grants: Says<Granted>) -> Scripted {
        Scripted {
            grants: Mutex::new(Some(grants)),
            raise: Mutex::new(None),
            answer: Mutex::new(None),
            asked: Mutex::default(),
        }
    }

    fn asking(grants: Says<Granted>, raise: Says<String>) -> (Scripted, oneshot::Sender<Answered>) {
        let (late, answer) = oneshot::channel();
        let s = Scripted::new(grants);
        *s.raise.lock().expect("unpoisoned") = Some(raise);
        *s.answer.lock().expect("unpoisoned") = Some(answer);
        (s, late)
    }

    fn ask(&self, what: String) {
        self.asked.lock().expect("unpoisoned").push(what);
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().expect("unpoisoned").clone()
    }
}

fn says<'a, T: Send + 'a>(said: Option<Says<T>>) -> Answer<'a, T> {
    match said {
        Some(Says::Now(answer)) => Box::pin(async move { answer }),
        Some(Says::Never) | None => Box::pin(std::future::pending()),
    }
}

impl Consents for Scripted {
    fn grants<'a>(&'a self, _subject: &'a Subject, capability: &'a str, resource: &'a str) -> Answer<'a, Granted> {
        self.ask(format!("grants {capability} {resource}"));
        says(self.grants.lock().expect("unpoisoned").take())
    }

    fn raise<'a>(
        &'a self,
        _subject: &'a Subject,
        capability: &'a str,
        resource: &'a str,
        summary: &'a str,
    ) -> Answer<'a, String> {
        self.ask(format!("raise {capability} {resource}: {summary}"));
        says(self.raise.lock().expect("unpoisoned").take())
    }

    fn answer<'a>(&'a self, card: &'a str) -> Answer<'a, Answered> {
        self.ask(format!("answer {card}"));
        let answer = self.answer.lock().expect("unpoisoned").take();
        Box::pin(async move {
            match answer {
                // A sender dropped unsent is never an answer: it stays pending, as a card the person hasn't answered.
                Some(answer) => match answer.await {
                    Ok(answered) => Ok(answered),
                    Err(_) => std::future::pending().await,
                },
                None => std::future::pending().await,
            }
        })
    }
}

fn binding(id: &str, registry: &str, owner: &str) -> Binding {
    Binding {
        id: id.into(),
        host: "github.com".into(),
        scope: vec![owner.into()],
        registry: registry.into(),
        words: vec![],
        title_rule: false,
        merge_by_person: false,
    }
}

fn claimed() -> Subject {
    Subject::default()
}

fn verified() -> Subject {
    let mut s = Subject::default();
    s.principal = Some(Principal::new("prosopon", "lane-s").expect("a principal"));
    s
}

fn ask<'a>(subject: &'a Subject, registry: &'a str, owner: &str, bindings: &'a [Binding]) -> Ask<'a> {
    Ask {
        subject,
        registry,
        method: Method { name: "PullRequests.Open".into(), capability: "github.pr.write".into(), kind: Kind::Write },
        target: Target { host: "github.com".into(), owner: owner.into() },
        resource: format!("github:github.com/{owner}/repo"),
        summary: "Open: lead only where the key is held",
        bindings,
        args: Args::default(),
    }
}

async fn decide_on(clock: &ManualClock, consents: &Scripted, ask: Ask<'_>) -> Decided {
    decide_within(clock, consents, ask, Duration::from_secs(60)).await
}

async fn decide_within(clock: &ManualClock, consents: &Scripted, ask: Ask<'_>, room: Duration) -> Decided {
    let running = clock.clock();
    let (decided, _) = clock
        .run_until(decided(consents, ask, bounds(clock, room), &running), STUCK)
        .await
        .expect("the decision is reached");
    decided
}

fn refused(decided: &Decided) -> Vec<Unmet> {
    match &decided.decision {
        Decision::Refuse(unmet) => unmet.clone(),
        allowed => panic!("refused, not {allowed:?}"),
    }
}

#[tokio::test]
async fn a_grant_read_and_one_binding_allow_under_that_grant() {
    let clock = ManualClock::new();
    let consents = Scripted::new(Says::Now(Ok(Granted::Allow { grant: "g1".into() })));
    let bindings = [binding("anemnez", "personal", "anemnez")];
    let subject = claimed();
    let decided = decide_on(&clock, &consents, ask(&subject, "personal", "anemnez", &bindings)).await;
    assert_eq!(decided.decision, Decision::Allow { binding: "anemnez".into(), grant: "g1".into(), fields: vec![] });
    assert_eq!(consents.asked(), ["grants github.pr.write github:github.com/anemnez/repo"]);
    assert!(decided.said.is_empty());
}

#[tokio::test]
async fn a_two_fault_request_names_both() {
    let clock = ManualClock::new();
    let consents = Scripted::new(Says::Now(Ok(Granted::Deny)));
    let subject = claimed();
    let decided = decide_on(&clock, &consents, ask(&subject, "personal", "nobody", &[])).await;
    assert_eq!(
        refused(&decided),
        [
            Unmet::NoGrant { capability: "github.pr.write".into(), resource: "github.com/nobody".into() },
            Unmet::NoBinding { host: "github.com".into(), owner: "nobody".into() },
        ]
    );
}

#[tokio::test]
async fn an_unanswered_grants_read_is_refused_at_its_bound_and_never_allowed() {
    let clock = ManualClock::new();
    let consents = Scripted::new(Says::Never);
    let bindings = [binding("anemnez", "personal", "anemnez")];
    let subject = verified();
    let decided = decide_on(&clock, &consents, ask(&subject, "personal", "anemnez", &bindings)).await;
    assert!(matches!(refused(&decided).as_slice(), [Unmet::NoGrant { .. }]), "{decided:?}");
    assert!(decided.said[0].starts_with("grants-unread: no answer within 2 s"), "{:?}", decided.said);
}

#[tokio::test]
async fn a_grants_read_that_errs_is_refused_and_never_allowed() {
    let clock = ManualClock::new();
    let consents = Scripted::new(Says::Now(Err("irisd refused".into())));
    let bindings = [binding("anemnez", "personal", "anemnez")];
    let subject = verified();
    let decided = decide_on(&clock, &consents, ask(&subject, "personal", "anemnez", &bindings)).await;
    assert!(matches!(refused(&decided).as_slice(), [Unmet::NoGrant { .. }]), "{decided:?}");
    assert!(decided.said[0].contains("irisd refused"), "{:?}", decided.said);
}

#[tokio::test]
async fn an_ask_past_its_bound_is_refused_with_the_card_open_and_its_late_answer_never_applied() {
    let clock = ManualClock::new();
    let (consents, late) = Scripted::asking(Says::Now(Ok(Granted::Ask)), Says::Now(Ok("card-7".into())));
    let bindings = [binding("anemnez", "personal", "anemnez")];
    let subject = claimed();
    let decided = decide_on(&clock, &consents, ask(&subject, "personal", "anemnez", &bindings)).await;
    assert_eq!(refused(&decided), [Unmet::GrantAsks { card: "card-7".into() }]);
    assert_eq!(decided.said, ["card-unanswered: within 20 s: card card-7 stays open for the person"]);
    assert_eq!(
        consents.asked(),
        [
            "grants github.pr.write github:github.com/anemnez/repo",
            "raise github.pr.write github:github.com/anemnez/repo: Open: lead only where the key is held",
            "answer card-7",
        ]
    );
    assert!(
        late.send(Answered::Allowed { grant: "late".into() }).is_err(),
        "the await was dropped at the bound: a late answer reaches no call"
    );
}

#[tokio::test]
async fn an_ask_answered_within_its_bound_allows_under_the_answers_grant() {
    let clock = ManualClock::new();
    let (consents, answer) = Scripted::asking(Says::Now(Ok(Granted::Ask)), Says::Now(Ok("card-8".into())));
    answer.send(Answered::Allowed { grant: "once-8".into() }).expect("the answer is awaited");
    let bindings = [binding("anemnez", "personal", "anemnez")];
    let subject = claimed();
    let decided = decide_on(&clock, &consents, ask(&subject, "personal", "anemnez", &bindings)).await;
    assert_eq!(decided.decision, Decision::Allow { binding: "anemnez".into(), grant: "once-8".into(), fields: vec![] });
}

#[tokio::test]
async fn a_card_that_cant_be_raised_is_refused_and_never_allowed() {
    let clock = ManualClock::new();
    let (consents, _answer) = Scripted::asking(Says::Now(Ok(Granted::Ask)), Says::Never);
    let bindings = [binding("anemnez", "personal", "anemnez")];
    let subject = claimed();
    let decided = decide_on(&clock, &consents, ask(&subject, "personal", "anemnez", &bindings)).await;
    assert!(matches!(refused(&decided).as_slice(), [Unmet::NoGrant { .. }]), "{decided:?}");
    assert!(decided.said[0].starts_with("card-unraised"), "{:?}", decided.said);
}

#[tokio::test]
async fn a_claimed_callers_work_write_is_refused_even_with_a_grant() {
    let clock = ManualClock::new();
    let bindings = [binding("ybor", "work", "ybor-org")];
    let claimed = claimed();
    let consents = Scripted::new(Says::Now(Ok(Granted::Allow { grant: "g2".into() })));
    let decided = decide_on(&clock, &consents, ask(&claimed, "work", "ybor-org", &bindings)).await;
    assert_eq!(refused(&decided), [Unmet::NeedsVerified { binding: "ybor".into() }]);
    let verified = verified();
    let consents = Scripted::new(Says::Now(Ok(Granted::Allow { grant: "g2".into() })));
    let decided = decide_on(&clock, &consents, ask(&verified, "work", "ybor-org", &bindings)).await;
    assert!(matches!(decided.decision, Decision::Allow { .. }), "a verified principal's: {decided:?}");
}

#[test]
fn strength_is_verified_by_a_principal_or_a_placed_name_never_a_claim() {
    assert_eq!(strength(&claimed()), Strength::Claimed);
    assert_eq!(strength(&named(Proof::Claimed)), Strength::Claimed);
    assert_eq!(strength(&named(Proof::Placed)), Strength::Verified);
    assert_eq!(strength(&verified()), Strength::Verified);
}

#[tokio::test]
async fn an_asks_wait_ends_at_the_calls_deadline_not_past_it() {
    let clock = ManualClock::new();
    let (consents, _answer) = Scripted::asking(Says::Now(Ok(Granted::Ask)), Says::Now(Ok("card-9".into())));
    let bindings = [binding("anemnez", "personal", "anemnez")];
    let subject = claimed();
    let start = clock.clock().now_host();
    let room = Duration::from_secs(9);
    let decided = decide_within(&clock, &consents, ask(&subject, "personal", "anemnez", &bindings), room).await;
    assert_eq!(refused(&decided), [Unmet::GrantAsks { card: "card-9".into() }]);
    assert_eq!(clock.clock().now_host().saturating_since(start), room - KEEP, "the ask's wait left the send its room");
    assert_eq!(decided.said, ["card-unanswered: within 7 s: card card-9 stays open for the person"]);
}

#[tokio::test]
async fn a_call_whose_bound_has_passed_is_refused_by_name_without_asking() {
    let clock = ManualClock::new();
    let consents = Scripted::new(Says::Now(Ok(Granted::Allow { grant: "g1".into() })));
    let bindings = [binding("anemnez", "personal", "anemnez")];
    let subject = claimed();
    let decided =
        decide_within(&clock, &consents, ask(&subject, "personal", "anemnez", &bindings), Duration::ZERO).await;
    assert!(matches!(refused(&decided).as_slice(), [Unmet::NoGrant { .. }]), "{decided:?}");
    assert!(decided.said[0].starts_with(NO_ROOM), "{:?}", decided.said);
    assert!(consents.asked().is_empty(), "nothing begun past the bound");
}

fn named(proof: Proof) -> Subject {
    let mut s = Subject::default();
    s.name = Some((Name::new("lane-t").expect("a name"), proof));
    s
}

/// T's placed-is-proven (M m/81922): a lane Agora placed writes through a work binding; one only claimed doesn't.
#[tokio::test]
async fn a_placed_lanes_work_write_is_allowed_and_a_claimed_ones_is_refused() {
    let clock = ManualClock::new();
    let bindings = [binding("ybor", "work", "ybor-org")];
    let placed = named(Proof::Placed);
    let consents = Scripted::new(Says::Now(Ok(Granted::Allow { grant: "g3".into() })));
    let decided = decide_on(&clock, &consents, ask(&placed, "work", "ybor-org", &bindings)).await;
    assert_eq!(decided.decision, Decision::Allow { binding: "ybor".into(), grant: "g3".into(), fields: vec![] });
    let claimed = named(Proof::Claimed);
    let consents = Scripted::new(Says::Now(Ok(Granted::Allow { grant: "g3".into() })));
    let decided = decide_on(&clock, &consents, ask(&claimed, "work", "ybor-org", &bindings)).await;
    assert_eq!(refused(&decided), [Unmet::NeedsVerified { binding: "ybor".into() }]);
}

/// T's card-says-the-act: the card shows the act, cut at SUMMARY_MAX and marked when longer.
#[test]
fn a_cards_summary_is_capped_and_marked() {
    assert_eq!(capped("Open: a title"), "Open: a title");
    let long = "x".repeat(SUMMARY_MAX + 50);
    let cut = capped(&long);
    assert_eq!(cut.chars().count(), SUMMARY_MAX);
    assert!(cut.ends_with(CUT));
    assert_eq!(capped(&"é".repeat(SUMMARY_MAX)).chars().count(), SUMMARY_MAX, "counted in characters, never bytes");
}

/// The card is raised with the summary as the host capped it, never the product's whole text.
#[tokio::test]
async fn a_card_is_raised_with_the_capped_summary() {
    let clock = ManualClock::new();
    let (consents, _answer) = Scripted::asking(Says::Now(Ok(Granted::Ask)), Says::Now(Ok("card-10".into())));
    let bindings = [binding("anemnez", "personal", "anemnez")];
    let subject = claimed();
    let long = "y".repeat(SUMMARY_MAX * 2);
    let mut asked = ask(&subject, "personal", "anemnez", &bindings);
    asked.summary = &long;
    decide_on(&clock, &consents, asked).await;
    let raised = consents.asked().into_iter().find(|a| a.starts_with("raise")).expect("a card was raised");
    assert!(raised.ends_with(&capped(&long)), "{raised}");
}
