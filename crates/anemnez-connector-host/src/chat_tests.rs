//! The chat send loop's rows (a-send-is-its-parts-in-order-each-once): a scripted wire and consent over a real calls log
//! in a temp dir, every time on a ManualClock. Parts go in order under one grant; a part on the log is answered from
//! there, never sent again; a part judged only under its claim; parts sharing a key, a part that differs, a crashed
//! part by its kind, the lead before the gate, and a part that doesn't land stopping the send.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use anemnez_clock::{Backoff, ManualClock};
use anemnez_connector::call::{Answer as Said, Found, Marker};
use anemnez_connector::decide::{Args, Binding, Kind as DecideKind, Method, Target};
use anemnez_extension::caller::Subject;
use serde::{Deserialize, Serialize};

use super::*;
use crate::call_host::Sent;
use crate::calls_log::Intent;
use crate::decide_host::{Answer, Answered, Granted};
use crate::logged::Lead;
use crate::stream_host::Answer as Boxed;

const SEC: Duration = Duration::from_secs(1);

/// A part's words, as its intent keeps them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Words {
    text: String,
}

/// What a landed part came to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Posted {
    id: String,
}

type Log = CallsLog<Words, Posted>;

/// The vendor, scripted: each key's answer (Ok unless set), first its queued answers in order, and every send counted by
/// key; each send may take Host time (`jumps`), as a send held past its bound does.
#[derive(Default)]
struct Vendor {
    answers: Mutex<HashMap<String, Sent>>,
    queued: Mutex<HashMap<String, VecDeque<Sent>>>,
    jumps: Mutex<Option<(ManualClock, Duration)>>,
    sent: Mutex<Vec<String>>,
}

impl Vendor {
    fn answers(&self, key: &str, sent: Sent) {
        self.answers.lock().expect("unpoisoned").insert(key.into(), sent);
    }

    fn queues(&self, key: &str, sent: Sent) {
        self.queued.lock().expect("unpoisoned").entry(key.into()).or_default().push_back(sent);
    }

    /// Each send moves Host on by `by` on `clock` (no Mono, no timer fires): the call's whole bound runs out by sends.
    fn takes(&self, clock: &ManualClock, by: Duration) {
        *self.jumps.lock().expect("unpoisoned") = Some((clock.clone(), by));
    }

    fn answer(&self, key: &str) -> Sent {
        if let Some((clock, by)) = self.jumps.lock().expect("unpoisoned").as_ref() {
            clock.sleep_host(*by);
        }
        let queued = self.queued.lock().expect("unpoisoned").get_mut(key).and_then(VecDeque::pop_front);
        queued
            .or_else(|| self.answers.lock().expect("unpoisoned").get(key).cloned())
            .unwrap_or(Sent::Answered(Said::Ok))
    }

    fn sent(&self) -> Vec<String> {
        self.sent.lock().expect("unpoisoned").clone()
    }
}

/// One part's wire on the scripted vendor.
struct PartWire {
    key: String,
    vendor: Arc<Vendor>,
    leads: bool,
    clock: Clock,
}

impl Wire<Posted> for PartWire {
    fn lead(&self) -> Option<Lead> {
        self.leads.then(|| Lead { until: self.clock.now_host() + SEC * 60, term: 3 })
    }

    fn send(&self, _bound: Duration, _key: Option<String>) -> Boxed<'_, Sent> {
        self.vendor.sent.lock().expect("unpoisoned").push(self.key.clone());
        let sent = self.vendor.answer(&self.key);
        Box::pin(async move { sent })
    }

    fn read_back(&self, _bound: Duration, _since_ms: i64) -> Boxed<'_, Found> {
        Box::pin(async { Found::Unclear })
    }

    fn outcome_of(&self, settled: &Settled) -> Outcome<Posted> {
        match settled {
            Settled::Done(_) => Outcome::Sent(Posted { id: format!("id-{}", self.key) }),
            Settled::Refused(why) => {
                Outcome::Refused { why: format!("{}: {why:?}", refused_name(why)), fix: why.fix().into() }
            }
        }
    }
}

/// Consent, scripted: what a grant read says, every read counted.
struct Consent {
    grants: Result<Granted, String>,
    read: AtomicUsize,
}

impl Consent {
    fn allowing() -> Arc<Consent> {
        Arc::new(Consent { grants: Ok(Granted::Allow { grant: "g-1".into() }), read: AtomicUsize::new(0) })
    }

    fn denying() -> Arc<Consent> {
        Arc::new(Consent { grants: Ok(Granted::Deny), read: AtomicUsize::new(0) })
    }

    fn reads(&self) -> usize {
        self.read.load(Ordering::SeqCst)
    }
}

impl Consents for Consent {
    fn grants<'a>(&'a self, _subject: &'a Subject, _capability: &'a str, _resource: &'a str) -> Answer<'a, Granted> {
        self.read.fetch_add(1, Ordering::SeqCst);
        let grants = self.grants.clone();
        Box::pin(async move { grants })
    }

    fn raise<'a>(&'a self, _: &'a Subject, _: &'a str, _: &'a str, _: &'a str) -> Answer<'a, String> {
        Box::pin(std::future::pending())
    }

    fn answer<'a>(&'a self, _card: &'a str) -> Answer<'a, Answered> {
        Box::pin(std::future::pending())
    }
}

/// One send: its parts, on the scripted vendor, through a bot this instance leads or doesn't.
struct Send {
    parts: Vec<Part<Words>>,
    vendor: Arc<Vendor>,
    leads: bool,
    clock: Clock,
    subject: Subject,
    bindings: Vec<Binding>,
    /// The method's options, when it declares how it settles; none for a send that says nothing.
    options: Option<MethodOptions>,
    /// The request's `message` field, by value.
    message: Option<String>,
}

impl Send {
    fn of(texts: &[(&str, &str)], vendor: &Arc<Vendor>, clock: &ManualClock) -> Send {
        let parts = texts.iter().map(|(key, text)| Part { key: (*key).into(), body: Words { text: (*text).into() } });
        Send {
            parts: parts.collect(),
            vendor: Arc::clone(vendor),
            leads: true,
            clock: clock.clock(),
            subject: Subject::default(),
            bindings: vec![Binding {
                id: "bot".into(),
                host: "chat.example".into(),
                scope: vec!["room".into()],
                registry: "personal".into(),
                words: vec![],
                title_rule: false,
                merge_by_person: false,
            }],
            options: None,
            message: None,
        }
    }
}

impl Message for Send {
    type Body = Words;
    type Said = Posted;
    type Wire = PartWire;

    fn method(&self) -> &str {
        "chat.send"
    }

    fn parts(&self) -> Vec<Part<Words>> {
        self.parts.clone()
    }

    fn wire(&self, part: &Part<Words>) -> PartWire {
        PartWire {
            key: part.key.clone(),
            vendor: Arc::clone(&self.vendor),
            leads: self.leads,
            clock: self.clock.clone(),
        }
    }

    fn ask(&self) -> Ask<'_> {
        Ask {
            subject: &self.subject,
            registry: "personal",
            method: Method { name: "chat.send".into(), capability: "chat.send".into(), kind: DecideKind::Write },
            target: Target { host: "chat.example".into(), owner: "room".into() },
            resource: "chat:chat.example/room".into(),
            summary: "send in room",
            bindings: &self.bindings,
            args: Args::default(),
        }
    }

    fn whose(&self, name: &str) -> String {
        format!("whose {name}")
    }

    fn options(&self) -> Option<&MethodOptions> {
        self.options.as_ref()
    }

    fn field(&self, name: &str) -> Option<String> {
        (name == "message").then(|| self.message.clone()).flatten()
    }
}

fn policy(read_back: ReadBack) -> Policy {
    let marker = if read_back == ReadBack::None { Marker::None } else { Marker::Declared("metadata".into()) };
    Policy {
        kind: Kind::Write(WriteKind { marker, read_back }),
        call: CallPolicy {
            bound: SEC * 10,
            attempts: 2,
            margin: SEC,
            min_bound: SEC * 2,
            bound_secs: SEC * 30,
            backoff: Backoff { initial: SEC, factor: 2, max: SEC * 8, jitter_permille: 0 },
        },
        caller_within: SEC * 35,
        read_within: SEC * 2,
        ask_within: SEC * 20,
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    clock: ManualClock,
    log: Log,
    vendor: Arc<Vendor>,
}

impl Fixture {
    fn new() -> Fixture {
        let (dir, clock) = (tempfile::tempdir().expect("a temp dir"), ManualClock::new());
        let log = Log::open(dir.path(), "chat.part", clock.clock()).expect("opened").0;
        Fixture { _dir: dir, clock, log, vendor: Arc::default() }
    }

    fn chat(&self, consent: &Arc<Consent>, read_back: ReadBack) -> Chat<Words, Posted> {
        let consents: Arc<dyn Consents> = Arc::clone(consent) as Arc<dyn Consents>;
        Chat { log: self.log.clone(), consents, policy: policy(read_back), clock: self.clock.clock() }
    }

    fn send(&self, texts: &[(&str, &str)]) -> Send {
        Send::of(texts, &self.vendor, &self.clock)
    }

    /// The send, awaited as `logged`'s rows run a call: every answer here is immediate, so nothing waits on the
    /// manual clock, and the log's own bounded reads run on it unadvanced (`run_until` would advance it under them).
    async fn sends(&self, chat: &Chat<Words, Posted>, send: &Send) -> Came<Posted> {
        chat.send(send).await
    }

    /// A call of `key` that wrote its intent of `text` and holds its claim, as one in flight here, or one that crashed
    /// once dropped.
    async fn written(&self, key: &str, text: &str) -> Logged<PartWire, Words, Posted> {
        let wire =
            PartWire { key: key.into(), vendor: Arc::clone(&self.vendor), leads: true, clock: self.clock.clock() };
        let body = Words { text: text.into() };
        let call = Logged::new(wire, self.log.clone(), key.into(), "chat.send".into(), body, self.clock.clock());
        call.append_intent(false).await.expect("written");
        call
    }

    async fn stands(&self, key: &str) -> Stands<Words, Posted> {
        self.log.stands(key).await.expect("read")
    }
}

fn names(came: &Came<Posted>) -> Vec<String> {
    match came {
        Came::Refused { unmet, .. } => unmet.iter().map(|unmet| unmet.name.clone()).collect(),
        Came::Sent { .. } => panic!("refused, not {came:?}"),
    }
}

fn posted(key: &str) -> Posted {
    Posted { id: format!("id-{key}") }
}

/// Each part in order, each once, every one under the one grant the gate gave when the first part would leave. Red
/// with the gate asked per part, or parts out of order.
#[tokio::test]
async fn a_send_is_its_parts_in_order_under_one_grant() {
    let f = Fixture::new();
    let consent = Consent::allowing();
    let chat = f.chat(&consent, ReadBack::None);
    let came = f.sends(&chat, &f.send(&[("bot/i-1#1", "one"), ("bot/i-1#2", "two")])).await;
    assert_eq!(came, Came::Sent { parts: vec![posted("bot/i-1#1"), posted("bot/i-1#2")] });
    assert_eq!(f.vendor.sent(), ["bot/i-1#1", "bot/i-1#2"]);
    assert_eq!(consent.reads(), 1, "the gate is asked once for the send");
    for key in ["bot/i-1#1", "bot/i-1#2"] {
        let Stands::Settled(intent, _) = f.stands(key).await else { panic!("{key} settled") };
        assert_eq!(intent.grant.as_deref(), Some("g-1"), "{key} left under the send's grant");
    }
}

/// A send asked again is answered from the log, never sent again, and asks no one. Red with the log unread first.
#[tokio::test]
async fn a_part_on_the_log_is_answered_never_sent_again() {
    let f = Fixture::new();
    let consent = Consent::allowing();
    let chat = f.chat(&consent, ReadBack::None);
    let send = f.send(&[("bot/i-1#1", "one"), ("bot/i-1#2", "two")]);
    let first = f.sends(&chat, &send).await;
    let again = f.sends(&chat, &send).await;
    assert_eq!(again, first);
    assert_eq!(f.vendor.sent().len(), 2, "nothing sent again");
    assert_eq!(consent.reads(), 1, "a send answered whole from the log asks no one");
}

/// E's should [one-key-one-part]: parts that share a key are refused before anything leaves or anyone is asked. Red
/// with the check gone: the second part is answered as the first, its words never sent.
#[tokio::test]
async fn parts_sharing_a_key_are_refused_before_anything_leaves() {
    let f = Fixture::new();
    let consent = Consent::allowing();
    let chat = f.chat(&consent, ReadBack::None);
    let came = f.sends(&chat, &f.send(&[("bot/i-1#1", "one"), ("bot/i-1#1", "two")])).await;
    assert_eq!(names(&came), [PARTS_SHARE_A_KEY]);
    assert!(f.vendor.sent().is_empty());
    assert_eq!(consent.reads(), 0);
    assert_eq!(f.stands("bot/i-1#1").await, Stands::Unknown);
}

/// E's should [a-resend-splits-alike]: a send asked again whose part on the log isn't the part it makes now (a build
/// that splits differently) stops there by name, and nothing after it is sent. Red with the body unread.
#[tokio::test]
async fn a_part_that_differs_from_the_log_stops_the_send() {
    let f = Fixture::new();
    let consent = Consent::allowing();
    let chat = f.chat(&consent, ReadBack::None);
    f.vendor.answers("bot/i-1#2", Sent::Answered(Said::ClientError { code: 400, conflict: false }));
    let first = f.sends(&chat, &f.send(&[("bot/i-1#1", "one two"), ("bot/i-1#2", "three")])).await;
    assert_eq!(names(&first), ["vendor-refused"]);
    let resplit = f.send(&[("bot/i-1#1", "one"), ("bot/i-1#2", "two three")]);
    let came = f.sends(&chat, &resplit).await;
    assert_eq!(names(&came), [PART_DIFFERS]);
    let Came::Refused { landed, .. } = came else { unreachable!() };
    assert!(landed.is_empty(), "the part that differs is the first: nothing before it landed");
    assert_eq!(f.vendor.sent(), ["bot/i-1#1", "bot/i-1#2"], "nothing sent on the resplit");
}

/// A crashed part of a kind that can't be read back is settled unsettleable under the loop's claim, never sent again,
/// and the parts after it aren't sent. Red with the settle unwritten, or the part sent again.
#[tokio::test]
async fn a_crashed_part_that_cant_be_read_back_settles_unsettleable() {
    let f = Fixture::new();
    let consent = Consent::allowing();
    let chat = f.chat(&consent, ReadBack::None);
    drop(f.written("bot/i-1#1", "one").await);
    let came = f.sends(&chat, &f.send(&[("bot/i-1#1", "one"), ("bot/i-1#2", "two")])).await;
    assert_eq!(names(&came), [UNSETTLEABLE]);
    assert!(f.vendor.sent().is_empty(), "never sent again, nor the part after it");
    let Stands::Settled(_, Outcome::Refused { why, .. }) = f.stands("bot/i-1#1").await else { panic!("settled") };
    assert!(why.starts_with(UNSETTLEABLE), "{why}");
}

/// A crashed part of a kind that reads back is unclear, left unanswered for recovery to read back. Red with it
/// settled unsettleable.
#[tokio::test]
async fn a_crashed_part_that_reads_back_is_recoverys() {
    let f = Fixture::new();
    let consent = Consent::allowing();
    let chat = f.chat(&consent, ReadBack::Consistent);
    drop(f.written("bot/i-1", "one").await);
    let came = f.sends(&chat, &f.send(&[("bot/i-1", "one")])).await;
    assert_eq!(names(&came), [UNCLEAR]);
    assert!(f.vendor.sent().is_empty());
    assert!(matches!(f.stands("bot/i-1").await, Stands::Unanswered(_)), "left for recovery");
}

/// E's and M's musts: a part another call here holds is in flight, never crashed: the loop touches nothing and never
/// settles it. Red with the claim read, not taken (the in-flight part settled unsettleable).
#[tokio::test]
async fn a_part_claimed_by_another_call_is_never_settled_by_the_loop() {
    let f = Fixture::new();
    let consent = Consent::allowing();
    let chat = f.chat(&consent, ReadBack::None);
    let first = f.written("bot/i-1#1", "one").await;
    let came = f.sends(&chat, &f.send(&[("bot/i-1#1", "one")])).await;
    assert_eq!(names(&came), [IN_FLIGHT]);
    assert!(matches!(f.stands("bot/i-1#1").await, Stands::Unanswered(_)), "still the first call's to settle");
    assert!(f.vendor.sent().is_empty());
    drop(first);
}

/// A part's first call that lands and lets go before the loop claims it is answered landed by value, never sent or
/// settled again. Red with a stale read judged after the first call settled.
#[tokio::test]
async fn a_part_that_lands_before_the_loop_claims_it_is_answered_landed() {
    let f = Fixture::new();
    let consent = Consent::allowing();
    let chat = f.chat(&consent, ReadBack::None);
    let first = f.written("bot/i-1#1", "one").await;
    first.append_outcome(&Settled::Done(anemnez_connector::call::Landed::Answered)).await.expect("settled");
    drop(first);
    let came = f.sends(&chat, &f.send(&[("bot/i-1#1", "one")])).await;
    assert_eq!(came, Came::Sent { parts: vec![posted("bot/i-1#1")] });
    assert!(f.vendor.sent().is_empty());
    assert_eq!(consent.reads(), 0);
}

/// The lead before the gate: a bot this instance doesn't hold sends nothing and asks no one. Red with the gate first.
#[tokio::test]
async fn a_bot_not_led_here_sends_nothing_and_asks_no_one() {
    let f = Fixture::new();
    let consent = Consent::allowing();
    let chat = f.chat(&consent, ReadBack::None);
    let send = Send { leads: false, ..f.send(&[("bot/i-1#1", "one")]) };
    let came = f.sends(&chat, &send).await;
    assert_eq!(names(&came), ["not-leading"]);
    let Came::Refused { unmet, .. } = &came else { unreachable!() };
    assert_eq!(unmet[0].whose, "whose not-leading", "the adapter says whose");
    assert_eq!(consent.reads(), 0);
    assert_eq!(f.stands("bot/i-1#1").await, Stands::Unknown);
}

/// A gate that refuses sends nothing and writes nothing, its unmet preconditions said whole.
#[tokio::test]
async fn a_refused_gate_sends_and_writes_nothing() {
    let f = Fixture::new();
    let consent = Consent::denying();
    let chat = f.chat(&consent, ReadBack::None);
    let came = f.sends(&chat, &f.send(&[("bot/i-1#1", "one")])).await;
    assert_eq!(names(&came), ["no-grant"]);
    assert!(f.vendor.sent().is_empty());
    assert_eq!(f.stands("bot/i-1#1").await, Stands::Unknown);
}

/// A part that doesn't land stops the send: the parts before it are said as landed, the parts after it aren't sent.
#[tokio::test]
async fn a_part_that_doesnt_land_stops_the_send() {
    let f = Fixture::new();
    let consent = Consent::allowing();
    let chat = f.chat(&consent, ReadBack::None);
    f.vendor.answers("bot/i-1#2", Sent::Answered(Said::ClientError { code: 400, conflict: false }));
    let came = f.sends(&chat, &f.send(&[("bot/i-1#1", "one"), ("bot/i-1#2", "two"), ("bot/i-1#3", "three")])).await;
    let Came::Refused { unmet, landed } = came else { panic!("refused") };
    assert_eq!(unmet.iter().map(|unmet| unmet.name.as_str()).collect::<Vec<_>>(), ["vendor-refused"]);
    assert_eq!(landed, [posted("bot/i-1#1")]);
    assert_eq!(f.vendor.sent(), ["bot/i-1#1", "bot/i-1#2"]);
    assert_eq!(f.stands("bot/i-1#3").await, Stands::Unknown);
}

/// E's must [a-known-end-is-not-a-crash]: a part the run settled whose outcome append the log refused is never taken
/// for a crash: the loop writes what the run came to once more, and answers it landed. Red with the second judge
/// sending our own unanswered intent to `crashed` (settled unsettleable, the parts after it stopped).
#[tokio::test]
async fn a_part_whose_outcome_append_failed_once_is_settled_by_what_the_run_came_to() {
    let f = Fixture::new();
    let consent = Consent::allowing();
    let chat = f.chat(&consent, ReadBack::None);
    f.log.refuse("write", 0);
    let came = f.sends(&chat, &f.send(&[("bot/i-1#1", "one"), ("bot/i-1#2", "two")])).await;
    assert_eq!(came, Came::Sent { parts: vec![posted("bot/i-1#1"), posted("bot/i-1#2")] });
    assert_eq!(
        f.stands("bot/i-1#1").await,
        Stands::Settled(intent_of(&f, "bot/i-1#1").await, Outcome::Sent(posted("bot/i-1#1")))
    );
}

/// E's must [unread-after-a-run-may-have-sent]: after a run that landed, a log that doesn't answer never says nothing
/// was sent: the part is what the run came to, landed. Red with the second judge's unread said as calls-unread,
/// "nothing was sent".
#[tokio::test]
async fn a_log_silent_after_a_landed_run_never_says_nothing_was_sent() {
    let f = Fixture::new();
    let consent = Consent::allowing();
    let chat = f.chat(&consent, ReadBack::None);
    f.log.refuse("stands", 1);
    let came = f.sends(&chat, &f.send(&[("bot/i-1#1", "one")])).await;
    assert_eq!(came, Came::Sent { parts: vec![posted("bot/i-1#1")] });
    assert_eq!(f.vendor.sent(), ["bot/i-1#1"]);
}

/// The intent `key` stands under now, settled or not.
async fn intent_of(f: &Fixture, key: &str) -> Intent<Words> {
    match f.stands(key).await {
        Stands::Settled(intent, _) | Stands::Unanswered(intent) => intent,
        other @ (Stands::Unknown | Stands::Dropped | Stands::AgedSettled(_)) => {
            panic!("{key} has an intent, not {other:?}")
        }
    }
}

// A target-state write settles by resending (CONNECTOR.md §1b, [a-target-state-write-settles-by-resending]; D m/100757).

/// Edit's options: it settles by resending, its target in the request's `message`.
fn resending() -> MethodOptions {
    use anemnez_extension::options::{Callers, Effect, Permission, Presence, ResultShape};
    let mut options = MethodOptions::new(
        "Edit a message",
        ResultShape::One,
        Effect::Act,
        Presence::Full,
        Permission::Ask,
        Callers::Agent,
    );
    options.target_from = Some("message".into());
    options.settle = Settle::Resend;
    options
}

/// An edit of message 42, as Telegram's `editMessageText`: no marker and no read, its retries at once.
fn edit(f: &Fixture, options: Option<MethodOptions>, message: Option<&str>) -> (Chat<Words, Posted>, Send) {
    let mut chat = f.chat(&Consent::allowing(), ReadBack::None);
    chat.policy.call.backoff.initial = Duration::ZERO;
    let send = Send { options, message: message.map(str::to_owned), ..f.send(&[("bot/e-1", "fixed")]) };
    (chat, send)
}

/// An unclear part of a method that resends, its target named, is sent again and settles landed. SEEN RED with the
/// loop never asking `resending`: it was refused `unsettleable`, sent once.
#[tokio::test]
async fn an_unclear_resend_part_is_sent_again_and_lands() {
    let f = Fixture::new();
    let (chat, send) = edit(&f, Some(resending()), Some("42"));
    f.vendor.queues("bot/e-1", Sent::Lost("connection reset".into()));
    let came = f.sends(&chat, &send).await;
    assert_eq!(came, Came::Sent { parts: vec![posted("bot/e-1")] });
    assert_eq!(f.vendor.sent(), ["bot/e-1", "bot/e-1"], "sent again once unclear");
    assert!(matches!(f.stands("bot/e-1").await, Stands::Settled(_, Outcome::Sent(_))));
}

/// A vendor's "not modified" (classified a conflict: the target state already stands) is landed, on a resend as on a
/// first send. SEEN RED with the machine's conflict arm for resends removed: it was refused `vendor-refused`.
#[tokio::test]
async fn not_modified_is_landed() {
    let f = Fixture::new();
    let (chat, send) = edit(&f, Some(resending()), Some("42"));
    f.vendor.queues("bot/e-1", Sent::Lost("connection reset".into()));
    f.vendor.queues("bot/e-1", Sent::Answered(Said::ClientError { code: 400, conflict: true }));
    let came = f.sends(&chat, &send).await;
    assert_eq!(came, Came::Sent { parts: vec![posted("bot/e-1")] });
    assert_eq!(f.vendor.sent(), ["bot/e-1", "bot/e-1"]);
}

/// [safe-default]: a send that declares no resend (no options, or no `target_from` and no `Resend`) settles an unclear
/// part unsettleable as before, sent once. SEEN RED with `settles` answering `Resend` for a method with no options: it
/// was sent again and landed.
#[tokio::test]
async fn a_send_that_declares_no_resend_is_still_unsettleable() {
    use anemnez_extension::options::{Callers, Effect, Permission, Presence, ResultShape};
    let send_options = MethodOptions::new(
        "Send a message",
        ResultShape::One,
        Effect::Act,
        Presence::Full,
        Permission::Ask,
        Callers::Agent,
    );
    for options in [None, Some(send_options)] {
        let f = Fixture::new();
        let (chat, send) = edit(&f, options.clone(), Some("42"));
        f.vendor.queues("bot/e-1", Sent::Lost("connection reset".into()));
        let came = f.sends(&chat, &send).await;
        assert_eq!(names(&came), [UNSETTLEABLE], "{options:?}");
        assert_eq!(f.vendor.sent(), ["bot/e-1"], "never sent again: {options:?}");
    }
}

/// [bound-is-the-call's]: a part unclear on every send is sent again until the send's one deadline passes, then refused
/// by name, `past-bound`. SEEN RED with the machine's whole-bound check skipped for a resending call: it was sent
/// again past the deadline until its attempts ran out, `gave-up`.
#[tokio::test]
async fn the_bound_ends_a_resend_loop() {
    let f = Fixture::new();
    let (mut chat, send) = edit(&f, Some(resending()), Some("42"));
    chat.policy.call.attempts = 1000;
    f.vendor.answers("bot/e-1", Sent::Lost("connection reset".into()));
    f.vendor.takes(&f.clock, SEC * 6);
    let came = f.sends(&chat, &send).await;
    assert_eq!(names(&came), ["past-bound"]);
    // The send's deadline is 29s on: sends at 0, 6, 12, 18 and 24 each leave, unclear, before it passes.
    assert_eq!(f.vendor.sent().len(), 5, "sent again only inside the bound");
}

/// [target-read-by-value]: a call whose target field is empty has its resend refused by name, `no-target`, and settles
/// unsettleable as its kind says, sent once. SEEN RED with `settles` reading the declared settle alone: the empty
/// target's part was sent again.
#[tokio::test]
async fn an_empty_target_refuses_the_resend_by_name_and_settles_unsettleable() {
    for message in [Some(""), None] {
        let f = Fixture::new();
        let (chat, send) = edit(&f, Some(resending()), message);
        assert_eq!(settles(&chat.policy.kind, &send).refused, Some(anemnez_extension::settle::NO_TARGET));
        f.vendor.queues("bot/e-1", Sent::Lost("connection reset".into()));
        let came = f.sends(&chat, &send).await;
        assert_eq!(names(&came), [UNSETTLEABLE], "{message:?}");
        let Came::Refused { unmet, .. } = &came else { unreachable!() };
        assert!(unmet[0].why.contains(anemnez_extension::settle::NO_TARGET), "{}", unmet[0].why);
        assert_eq!(f.vendor.sent(), ["bot/e-1"], "never sent again: {message:?}");
    }
}

/// A crashed part of a method that resends is sent again under a recovery's intent, never left unsettleable. SEEN RED
/// with `judge` sending it to `crashed`: it was refused `unsettleable`, never sent.
#[tokio::test]
async fn a_crashed_resend_part_is_sent_again() {
    let f = Fixture::new();
    let (chat, send) = edit(&f, Some(resending()), Some("42"));
    drop(f.written("bot/e-1", "fixed").await);
    let came = f.sends(&chat, &send).await;
    assert_eq!(came, Came::Sent { parts: vec![posted("bot/e-1")] });
    assert_eq!(f.vendor.sent(), ["bot/e-1"]);
    assert!(matches!(f.stands("bot/e-1").await, Stands::Settled(_, Outcome::Sent(_))));
}
