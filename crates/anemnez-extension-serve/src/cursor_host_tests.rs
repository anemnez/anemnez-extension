//! The cursor face host's rows (CONTRACT.md §2a), over a real hydramq-events log and a marks port that decides with the
//! kernel's own `cursor_face::commit`, as a leader does.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use anemnez_clock::ManualClock;
use anemnez_extension::refusal::{
    COMMIT_PAST_END, CURSOR_FACE_UNSERVED, CURSOR_ITEM_UNREADABLE, CURSOR_MARK_UNSPECIFIED, CURSOR_MARKS_UNREAD,
    CURSOR_NOT_YOURS, CURSOR_RANGE_UNREAD, CURSOR_SKIP_NOT_UNREADABLE, CURSOR_SKIP_UNNAMED, LOG_MOVED,
};
use hydramq_cursor::Marks;
use hydramq_events::{Event, Events, Face};

use super::{CommitFailed, Committing, CursorFace, CursorItems, CursorMarks, Skip};
use crate::cursor_face::{self, Commit, Mark, Pos};
use crate::pb;

/// How long a row waits, in real time, on a call to park or answer: a guard against a hang, never a product timer.
const PARK: std::time::Duration = std::time::Duration::from_secs(30);

/// A product whose events' subject is `<recipient>/<n>`, and whose kind `bad` is one it can't read as an item.
struct ByPrefix;

impl CursorItems for ByPrefix {
    fn item(&self, event: &Event, recipient: &str) -> Result<Option<pb::CursorItem>, String> {
        if event.kind == "bad" {
            return Err("its body doesn't decode".to_owned());
        }
        let whose = event.subject.split('/').next().unwrap_or_default();
        Ok((whose == recipient).then(|| pb::CursorItem {
            source_key: event.subject.clone(),
            kind: event.kind.clone(),
            sender: event.producer.clone(),
            ..pb::CursorItem::default()
        }))
    }
}

/// A leader's marks in memory: decided by the kernel's own commit against the log's end, the skips it recorded kept.
struct Leader {
    log: Arc<Events>,
    held: Mutex<BTreeMap<String, Marks>>,
    skips: Mutex<Vec<(String, Skip)>>,
    unread: AtomicBool,
}

impl CursorMarks for Leader {
    fn marks(&self, recipient: &str) -> Result<Marks, String> {
        if self.unread.load(Ordering::SeqCst) {
            return Err("the store didn't answer".to_owned());
        }
        Ok(self.held.lock().expect("held").get(recipient).cloned().unwrap_or_default())
    }

    fn commit<'a>(
        &'a self,
        recipient: &'a str,
        mark: Mark,
        through: Pos,
        skip: Option<Skip>,
        judged_to: Pos,
    ) -> Committing<'a> {
        Box::pin(async move {
            let end = self.log.next_offset().unwrap_or(0);
            let mut held = self.held.lock().expect("held");
            let marks = held.entry(recipient.to_owned()).or_default();
            match cursor_face::commit_judged(marks, mark, through, end, judged_to) {
                Err(cursor_face::CommitRefused::PastEnd { end }) => Err(CommitFailed::PastEnd { end }),
                Err(cursor_face::CommitRefused::RangeUnread { read_to }) => Err(CommitFailed::RangeUnread { read_to }),
                Ok(Commit::Done(now)) => Ok(now),
                Ok(Commit::Write(change)) => {
                    // The record first, then the mark (M m/58584).
                    if let Some(skip) = skip {
                        self.skips.lock().expect("skips").push((recipient.to_owned(), skip));
                    }
                    marks.apply(&change);
                    Ok(cursor_face::marked(marks))
                }
            }
        })
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    log: Arc<Events>,
    leader: Arc<Leader>,
    face: CursorFace,
}

/// A log of `kinds`, each `(subject, kind)`, under `dir`.
fn log_of(dir: &std::path::Path, kinds: &[(&str, &str)]) -> Arc<Events> {
    let log_clock = ManualClock::new();
    let log = Arc::new(
        Events::open(dir, "stoad", "lanes", hydramq_events::Settings::default(), &log_clock.clock()).expect("opens"),
    );
    drop(log_clock);
    for (subject, kind) in kinds {
        let body = hydramq_events::body("stoa.posted", &[]).expect("encodes");
        log.publish_next(subject, kind, &body, 1).expect("published");
    }
    log
}

/// M m/59538: the face on a follower whose log holds `here`, and the leader's marks over a log that holds `there`.
fn lagging(here: &[(&str, &str)], there: &[(&str, &str)]) -> (tempfile::TempDir, Arc<Leader>, CursorFace) {
    let dir = tempfile::tempdir().expect("a temp dir");
    let follower = log_of(&dir.path().join("follower"), here);
    let leader = Arc::new(Leader {
        log: log_of(&dir.path().join("leader"), there),
        held: Mutex::new(BTreeMap::new()),
        skips: Mutex::new(Vec::new()),
        unread: AtomicBool::new(false),
    });
    let face = CursorFace::new(
        follower as Arc<dyn Face>,
        Arc::clone(&leader) as Arc<dyn CursorMarks>,
        Arc::new(ByPrefix),
        vec!["agora".to_owned()],
        ManualClock::new().clock(),
    );
    (dir, leader, face)
}

/// A log of `kinds`, each `(subject, kind)`, served for products `agora` only.
fn fixture(kinds: &[(&str, &str)]) -> Fixture {
    let dir = tempfile::tempdir().expect("a temp dir");
    let log_clock = ManualClock::new();
    let log = Arc::new(
        Events::open(
            &dir.path().join("log"),
            "stoad",
            "lanes",
            hydramq_events::Settings::default(),
            &log_clock.clock(),
        )
        .expect("the log opens"),
    );
    drop(log_clock);
    for (subject, kind) in kinds {
        let body = hydramq_events::body("stoa.posted", &[]).expect("encodes");
        log.publish_next(subject, kind, &body, 1).expect("published");
    }
    let leader = Arc::new(Leader {
        log: Arc::clone(&log),
        held: Mutex::new(BTreeMap::new()),
        skips: Mutex::new(Vec::new()),
        unread: AtomicBool::new(false),
    });
    let face = CursorFace::new(
        Arc::clone(&log) as Arc<dyn Face>,
        Arc::clone(&leader) as Arc<dyn CursorMarks>,
        Arc::new(ByPrefix),
        vec!["agora".to_owned()],
        ManualClock::new().clock(),
    );
    Fixture { _dir: dir, log, leader, face }
}

/// A request from a proven listed product: a local peer the plane judged as Agora, signed by the house's team as
/// `agora`, which this face lists (D m/60067: the face's only caller until the Caller host lands). `_recipient` names
/// whose marks the row asks for, as the old carried rows did; the product calls for any recipient.
fn carried<T>(_recipient: &str, message: T) -> tonic::Request<T> {
    product("agora", message)
}

/// A request from a local peer the plane judged as Agora, signed by the house's team as `identifier`.
fn product<T>(identifier: &str, message: T) -> tonic::Request<T> {
    let code =
        Ok(anemnez_extension::peer::Code { identifier: identifier.into(), team: anemnez_trust::ANEMNEZ_TEAM.into() });
    let peer = anemnez_extension::peer::Peer::from_token([501, 501, 20, 501, 20, 41, 100_001, 7], code);
    let judged = crate::accepted::Accepted::new((), peer, anemnez_extension::peer::Role::Agora).judged().clone();
    let mut request = tonic::Request::new(message);
    request.extensions_mut().insert(judged);
    request
}

/// A recipient's own carried call, bound and claiming its lane, as the plane would leave it.
fn recipients_own<T>(lane: &str, message: T) -> tonic::Request<T> {
    let mut request = tonic::Request::new(message);
    request.extensions_mut().insert(crate::plane::CarriedBound::minted_by_the_sdks_carried_verify(
        format!("sub-0f3a-{lane}"),
        "mb16".to_owned(),
    ));
    request.extensions_mut().insert(crate::plane::Claimed { lane: lane.to_owned(), via: "mb16".to_owned() });
    request
}

fn next(recipient: &str, after: u64, max: u32) -> pb::CursorNextRequest {
    pb::CursorNextRequest { recipient: recipient.into(), after, max }
}

fn commit(recipient: &str, through: u64, skip: Option<(u64, &str)>) -> pb::CursorCommitRequest {
    pb::CursorCommitRequest {
        recipient: recipient.into(),
        mark: pb::CursorMark::Acked as i32,
        through,
        session: String::new(),
        skip: skip.map(|(position, why)| pb::CursorSkip { position, why: why.into() }),
        log: String::new(),
    }
}

fn items(reply: &pb::CursorNextReply) -> Vec<(u64, String)> {
    match reply.answer.as_ref().expect("an answer") {
        pb::cursor_next_reply::Answer::Items(found) => {
            found.items.iter().map(|i| (i.position, i.source_key.clone())).collect()
        }
        pb::cursor_next_reply::Answer::Trimmed(t) => panic!("trimmed {t:?}"),
    }
}

fn refused<T: std::fmt::Debug>(answer: Result<T, tonic::Status>, name: &str) -> String {
    let status = answer.expect_err("refused");
    assert!(status.message().starts_with(name), "{name}: {}", status.message());
    status.message().to_owned()
}

/// `Next` answers the recipient's own items, one-based, with its marks and a Wall stamp, filtered by the product's item
/// function; a commit moves the mark, and the next `Next` reads on past it. Another's call is `cursor-not-yours`.
#[tokio::test]
async fn next_answers_the_recipients_items_and_a_commit_moves_its_mark() {
    let f = fixture(&[("h/1", "posted"), ("d/1", "posted"), ("h/2", "posted")]);
    let reply = f.face.next_for(&carried("H", ()), &next("h", 0, 10)).await.expect("answered");
    assert_eq!(items(&reply), vec![(1, "h/1".to_owned()), (3, "h/2".to_owned())]);
    assert_eq!(reply.marks, Some(pb::CursorMarks { acked: 0, handed: 0 }));

    let committed = f.face.commit_for(&carried("H", ()), &commit("h", 3, None)).await.expect("committed");
    assert_eq!(committed.marks, Some(pb::CursorMarks { acked: 3, handed: 3 }));
    let after = f.face.next_for(&carried("H", ()), &next("h", 3, 10)).await.expect("answered");
    assert!(items(&after).is_empty(), "caught up");

    refused(f.face.next_for(&product("ai.anemnez.typhond", ()), &next("h", 0, 10)).await, CURSOR_NOT_YOURS);
    refused(f.face.commit_for(&product("ai.anemnez.typhond", ()), &commit("h", 1, None)).await, CURSOR_NOT_YOURS);
}

/// M m/58308: marks the store can't read are refused by name, never read as a fresh recipient's (which would hand
/// every item again). Red with an unread store answered as Marks::default().
#[tokio::test]
async fn marks_the_store_cant_read_are_refused_never_fresh() {
    let f = fixture(&[("h/1", "posted")]);
    f.leader.unread.store(true, Ordering::SeqCst);
    refused(f.face.next_for(&carried("H", ()), &next("h", 0, 10)).await, CURSOR_MARKS_UNREAD);
    refused(f.face.commit_for(&carried("H", ()), &commit("h", 1, None)).await, CURSOR_MARKS_UNREAD);
}

/// M m/58308: an event the product can't read ends the page before it, and with nothing found is refused by name,
/// naming its position, never skipped.
#[tokio::test]
async fn an_unreadable_event_is_refused_by_position_never_skipped() {
    let f = fixture(&[("h/1", "posted"), ("h/2", "bad"), ("h/3", "posted")]);
    let reply = f.face.next_for(&carried("H", ()), &next("h", 0, 10)).await.expect("answered");
    assert_eq!(items(&reply), vec![(1, "h/1".to_owned())], "the page ends before it");
    let message = refused(f.face.next_for(&carried("H", ()), &next("h", 1, 10)).await, CURSOR_ITEM_UNREADABLE);
    assert!(message.contains("position 2"), "{message}");
}

/// D m/58574, M m/58584: a rising acked commit across an unreadable position is refused unless it names it, nothing
/// written; named, it commits and the leader records the skip first. A second unreadable in the range is refused at it.
/// Red with the range not read (the commit admitted across the loss).
#[tokio::test]
async fn a_commit_across_an_unreadable_position_must_name_it() {
    let f = fixture(&[("h/1", "posted"), ("h/2", "bad"), ("h/3", "posted"), ("h/4", "bad"), ("h/5", "posted")]);
    let message = refused(f.face.commit_for(&carried("H", ()), &commit("h", 3, None)).await, CURSOR_SKIP_UNNAMED);
    assert!(message.contains("position 2"), "{message}");
    assert_eq!(f.leader.marks("h").map(|m| cursor_face::marked(&m).acked), Ok(0), "nothing written");

    let committed =
        f.face.commit_for(&carried("H", ()), &commit("h", 3, Some((2, "a body this build can't read")))).await;
    assert_eq!(committed.expect("committed").marks.map(|m| m.acked), Some(3));
    let recorded = f.leader.skips.lock().expect("skips").clone();
    let by = "product agora".to_owned();
    assert_eq!(
        recorded,
        vec![("h".to_owned(), Skip { position: 2, why: "a body this build can't read".to_owned(), by })]
    );

    // One skip names one position: from 3, the range to 5 crosses 4, named by nothing, refused at it.
    let message = refused(f.face.commit_for(&carried("H", ()), &commit("h", 5, None)).await, CURSOR_SKIP_UNNAMED);
    assert!(message.contains("position 4"), "{message}");
}

/// M m/58594 and m/58440: a skip with no why, a skip on a handed commit, a skip past through, and a commit naming no
/// mark are each refused by name; a skip at or below the mark is the repeat of one that landed, and passes.
#[tokio::test]
async fn a_skip_or_a_mark_that_says_nothing_is_refused() {
    let f = fixture(&[("h/1", "posted"), ("h/2", "bad"), ("h/3", "posted")]);
    refused(f.face.commit_for(&carried("H", ()), &commit("h", 3, Some((2, " ")))).await, CURSOR_SKIP_UNNAMED);
    let mut handed = commit("h", 3, Some((2, "why")));
    handed.mark = pb::CursorMark::Handed as i32;
    refused(f.face.commit_for(&carried("H", ()), &handed).await, CURSOR_SKIP_UNNAMED);
    refused(f.face.commit_for(&carried("H", ()), &commit("h", 1, Some((2, "why")))).await, CURSOR_SKIP_NOT_UNREADABLE);
    // A skip naming a position that reads fine is refused, so the record only ever names a real loss.
    let readable = fixture(&[("h/1", "posted"), ("h/2", "posted")]);
    let message = refused(
        readable.face.commit_for(&carried("H", ()), &commit("h", 2, Some((2, "why")))).await,
        CURSOR_SKIP_NOT_UNREADABLE,
    );
    assert!(message.contains("position 2"), "{message}");
    let mut unnamed = commit("h", 1, None);
    unnamed.mark = pb::CursorMark::Unspecified as i32;
    refused(f.face.commit_for(&carried("H", ()), &unnamed).await, CURSOR_MARK_UNSPECIFIED);

    f.face.commit_for(&carried("H", ()), &commit("h", 3, Some((2, "why")))).await.expect("committed");
    // Its retry after a lost answer: at the mark, Done, the skip not judged again.
    let again = f.face.commit_for(&carried("H", ()), &commit("h", 3, Some((2, "why")))).await;
    assert_eq!(again.expect("done").marks.map(|m| m.acked), Some(3));
    assert_eq!(f.leader.skips.lock().expect("skips").len(), 1, "recorded once");
}

/// §2a: a commit past the log's end is refused by the deciding writer, naming the end.
#[tokio::test]
async fn a_commit_past_the_end_is_refused_naming_it() {
    let f = fixture(&[("h/1", "posted")]);
    let message = refused(f.face.commit_for(&carried("H", ()), &commit("h", 5, None)).await, COMMIT_PAST_END);
    assert!(message.contains("ends at 1"), "{message}");
    assert_eq!(f.log.next_offset(), Some(1));
}

/// D m/59578, and D's must stamped-is-never-its-own (ergon:H/cursor-face-caller-port-shape): an agent's call Agora relays
/// is never Agora's own at the face, near or carried, its stamp naming a lane, naming none, or not decoding, so no agent
/// reads or moves another's marks as Agora. Agora's own call, unstamped, is served near, and carried when its Agora says
/// it marks every call it relays (`anemnez-marks`); carried with marking unsaid, it may be an older Agora's relay of a
/// laneless agent, and is refused (ergon:H/presenter-declares-marking, J's should m/87806). Red with the stamp unread,
/// with a carried call refused whatever it carries, and with marking unread.
#[tokio::test]
async fn a_call_agora_relays_is_never_served_as_agoras_own() {
    use anemnez_extension::mcp::{STAMP_METADATA_KEY, Stamp};
    use anemnez_extension::peer::{Code, Peer, Role};

    let f = fixture(&[("h/1", "posted")]);
    let face = CursorFace { products: vec!["ai.anemnez.agora".into()], ..f.face.clone() };
    let request = |far: bool, stamp: Option<&[u8]>, marks: bool| {
        let code = Code { identifier: "ai.anemnez.agora".into(), team: anemnez_trust::ANEMNEZ_TEAM.into() };
        let role = if far { Role::Carried } else { Role::Agora };
        let peer = Peer::from_token([501, 501, 20, 501, 20, 41, 100_001, 7], Ok(code.clone()));
        let mut judged = crate::accepted::Accepted::new((), peer, role).judged().clone();
        if far {
            let holder = anemnez_extension::carried::Holder { unique_id: 7, boot: "1795300000.1".into() };
            let mut preface = anemnez_extension::carried::Preface::new("node-b", vec![1, 2, 3], holder);
            preface.code =
                Some(anemnez_extension::carried::CodeIdentity { team: code.team, identifier: code.identifier });
            judged.carried = Some(preface);
        }
        let mut request = tonic::Request::new(());
        request.extensions_mut().insert(judged);
        if let Some(stamp) = stamp {
            let value = tonic::metadata::MetadataValue::from_bytes(stamp);
            request.metadata_mut().insert_bin(STAMP_METADATA_KEY, value);
        }
        if marks {
            let value = anemnez_extension::mcp::MARKS.parse().expect("header text");
            request.metadata_mut().insert(anemnez_extension::mcp::MARKS_METADATA_KEY, value);
        }
        request
    };
    let lane = Stamp::new(Some("K".into()), None, None).to_metadata();
    let laneless = Stamp::new(None, None, None).to_metadata();
    for far in [false, true] {
        for stamp in [&lane[..], &laneless[..], b"junk"] {
            for marks in [false, true] {
                let asked = request(far, Some(stamp), marks);
                refused(face.next_for(&asked, &next("h", 0, 10)).await, CURSOR_NOT_YOURS);
                refused(face.commit_for(&asked, &commit("h", 1, None)).await, CURSOR_NOT_YOURS);
            }
        }
    }
    for (far, marks) in [(false, false), (false, true), (true, true)] {
        let own = face.next_for(&request(far, None, marks), &next("h", 0, 10)).await.expect("Agora's own");
        assert_eq!(items(&own), [(1, "h/1".to_owned())], "far: {far}, marks: {marks}");
        assert_eq!(own.marks.map(|m| m.acked), Some(0), "no refused commit moved it");
    }
    let unsaid = request(true, None, false);
    refused(face.next_for(&unsaid, &next("h", 0, 10)).await, CURSOR_NOT_YOURS);
}

/// M m/59538, M's two probes: a replica whose log lags reads less of the range than the leader holds. It answers how
/// far it judged, and the leader's commit refuses a rise past that as cursor-range-unread, never admitting a loss it
/// never read. A skip past what was read here is unread, never "reads fine". Red with the full `through` judged.
#[tokio::test]
async fn a_lagging_replica_never_commits_past_what_it_read() {
    let here = [("h/1", "posted")];
    let there = [("h/1", "posted"), ("h/2", "bad"), ("h/3", "posted")];
    let (_dir, leader, face) = lagging(&here, &there);
    let message = refused(face.commit_for(&carried("H", ()), &commit("h", 3, None)).await, CURSOR_RANGE_UNREAD);
    assert!(message.contains("through 1"), "{message}");
    assert_eq!(leader.marks("h").map(|m| cursor_face::marked(&m).acked), Ok(0), "nothing committed past the loss");
    assert!(leader.skips.lock().expect("skips").is_empty(), "and no skip recorded for it");

    let (_dir, _leader, face) = lagging(&here, &there);
    let message =
        refused(face.commit_for(&carried("H", ()), &commit("h", 3, Some((2, "why")))).await, CURSOR_RANGE_UNREAD);
    assert!(message.contains("through 1"), "the leader judges it, never 'reads fine': {message}");
    // Past the leader's end, the leader's own answer wins: commit-past-end, never range-unread for ever (M m/59811).
    let (_dir, _leader, face) = lagging(&here, &there);
    refused(face.commit_for(&carried("H", ()), &commit("h", 9, Some((9, "why")))).await, COMMIT_PAST_END);
}

/// A port that never answers its commit.
struct Hangs;

impl CursorMarks for Hangs {
    fn marks(&self, _recipient: &str) -> Result<Marks, String> {
        Ok(Marks::default())
    }

    fn commit<'a>(
        &'a self,
        _recipient: &'a str,
        _mark: Mark,
        _through: Pos,
        _skip: Option<Skip>,
        _judged_to: Pos,
    ) -> Committing<'a> {
        Box::pin(std::future::pending())
    }
}

/// D m/59535, M m/59811 (rule 4): a port whose commit never answers never hangs the call. Past COMMIT_WITHIN on the
/// face's own clock it is answered Unclear, "asking again is safe". Red with the port's commit awaited unbounded.
#[tokio::test]
async fn a_port_that_never_answers_is_unclear_within_its_bound() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let log = log_of(&dir.path().join("log"), &[("h/1", "posted")]);
    let manual = ManualClock::new();
    let face = CursorFace::new(
        log as Arc<dyn Face>,
        Arc::new(Hangs),
        Arc::new(ByPrefix),
        vec!["agora".to_owned()],
        manual.clock(),
    );
    // A handed commit reads no range, so the only wait is the port's.
    let mut handed = commit("h", 1, None);
    handed.mark = pb::CursorMark::Handed as i32;
    let call = tokio::spawn(async move { face.commit_for(&carried("H", ()), &handed).await });
    // Wait on the state, never a count of turns (K m/72149): the call's one bound is armed, then the clock moves by
    // exactly that bound, and the call must answer with no more time passing on its clock. Its join needs no clock of
    // its own: a call that never answers is ended by the suite's hang guard (.prova/nextest.toml slow-timeout).
    assert!(manual.until_waiting(1, PARK).await, "the commit's bound is armed");
    manual.advance(super::COMMIT_WITHIN).await;
    let status = call.await.expect("joins").expect_err("unclear");
    assert!(status.message().contains("no answer within"), "{}", status.message());
    assert!(status.message().contains("asking again is safe"), "{}", status.message());
}

/// CONTRACT.md §2a: a product that mounts no cursor face serves the contract's Cursor service anyway, refusing both
/// calls cursor-face-unserved by name (as events-call-unserved is), and one that mounts a face serves it. Red with the
/// unserved arm answering as if served.
#[tokio::test]
async fn a_product_with_no_cursor_face_refuses_it_by_name() {
    use pb::cursor_server::Cursor as _;
    let unserved = super::CursorService::Unserved;
    let refused = unserved.next(carried("H", next("h", 0, 10))).await.expect_err("refused");
    assert_eq!(refused.code(), tonic::Code::Unimplemented);
    assert!(refused.message().starts_with(anemnez_extension::refusal::CURSOR_FACE_UNSERVED), "{}", refused.message());
    let refused = unserved.commit(carried("H", commit("h", 1, None))).await.expect_err("refused");
    assert!(refused.message().starts_with(anemnez_extension::refusal::CURSOR_FACE_UNSERVED), "{}", refused.message());

    let f = fixture(&[("h/1", "posted")]);
    let served = super::CursorService::Served(f.face.clone());
    let answered = served.next(carried("H", next("h", 0, 10))).await.expect("served").into_inner();
    assert_eq!(items(&answered), vec![(1, "h/1".to_owned())]);
}

/// D m/60067, interim: the face admits only a proven listed product. A recipient's own carried call is refused by name,
/// bound and claiming its lane, or either alone, since a bound principal proves some principal and not that the lane
/// is theirs ("never lent"). A product not on the list is refused too. Red with a bound call claiming the recipient's
/// lane admitted as its recipient.
#[tokio::test]
async fn only_a_proven_listed_product_reads_or_moves_marks_for_now() {
    let f = fixture(&[("h/1", "posted")]);
    assert!(f.face.next_for(&product("agora", ()), &next("h", 0, 10)).await.is_ok(), "the listed product");
    refused(f.face.next_for(&recipients_own("H", ()), &next("h", 0, 10)).await, CURSOR_NOT_YOURS);
    refused(f.face.commit_for(&recipients_own("H", ()), &commit("h", 1, None)).await, CURSOR_NOT_YOURS);
    let mut bound_only = tonic::Request::new(());
    bound_only
        .extensions_mut()
        .insert(crate::plane::CarriedBound::minted_by_the_sdks_carried_verify("h".to_owned(), "mb16".to_owned()));
    refused(f.face.next_for(&bound_only, &next("h", 0, 10)).await, CURSOR_NOT_YOURS);
    refused(f.face.next_for(&product("ai.anemnez.typhond", ()), &next("h", 0, 10)).await, CURSOR_NOT_YOURS);
}

/// D's ruling on ergon:H/cursor-face-caller-port-shape (ending D m/60192's near-only interim): a carried call from a
/// product the plane proves (the house's code, on this face's list) reads and moves marks as that product, as a near one
/// does, so another host's Agora reaches a producer here. A carried product not on the list, or not the house's, is
/// cursor-not-yours. Red with the carried refusal back.
#[tokio::test]
async fn a_carried_listed_product_is_served_as_a_near_one_is() {
    let f = fixture(&[("h/1", "posted")]);
    let carried = |team: &str, identifier: &str| {
        let mut request = tonic::Request::new(());
        request.extensions_mut().insert(crate::plane_tests::carried_signed(team, identifier));
        request
    };
    let house = anemnez_trust::ANEMNEZ_TEAM;
    let reply = f.face.next_for(&carried(house, "agora"), &next("h", 0, 10)).await.expect("served, carried");
    assert_eq!(items(&reply), [(1, "h/1".to_owned())]);
    let committed =
        f.face.commit_for(&carried(house, "agora"), &commit("h", 1, None)).await.expect("committed, carried");
    assert_eq!(committed.marks.map(|m| m.acked), Some(1));
    refused(f.face.next_for(&carried(house, "ai.anemnez.typhond"), &next("h", 0, 10)).await, CURSOR_NOT_YOURS);
    refused(f.face.commit_for(&carried("ABCDE12345", "agora"), &commit("h", 2, None)).await, CURSOR_NOT_YOURS);
}

/// One served plane through `serve`, over a socket, each connection a near peer judged as Agora and signed by the
/// house's team as `ai.anemnez.agora`, with `faces` as built: a channel to it and what keeps it up.
async fn served(
    faces: impl FnOnce(crate::serve::ApiFaces) -> crate::serve::ApiFaces,
) -> (tonic::transport::Channel, ManualClock, tokio::sync::oneshot::Sender<()>, tempfile::TempDir) {
    use anemnez_extension::peer::{Code, Peer, Role};
    let manual = ManualClock::new();
    let built = faces(crate::serve_fn_tests::faces(&manual));
    let peer = || {
        let code = Code { identifier: "ai.anemnez.agora".into(), team: anemnez_trust::ANEMNEZ_TEAM.into() };
        Peer::from_token([501, 501, 20, 501, 20, 41, 100_001, 7], Ok(code))
    };
    let (dir, socket, incoming) =
        crate::serve_tests::listen_as(move |io| crate::Accepted::new(io, peer(), Role::Agora));
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let signal = async move {
        drop(stopped.await);
    };
    let stop_on = crate::serve::Stop { signal, within: std::time::Duration::from_secs(30), clock: manual.clock() };
    tokio::spawn(crate::serve::serve(built, crate::serve::ProductRoutes::new(), &[], incoming, stop_on));
    (crate::serve_tests::channel_to(socket).await, manual, stop, dir)
}

/// M m/60590 (rule 10, through the reader's path): `serve` serves the cursor face. A product that mounts none answers
/// Cursor/Next and Cursor/Commit cursor-face-unserved (Unimplemented, by name, never the router's unnamed one), and
/// one built with ApiFaces::cursor answers Next to a near listed product and refuses that product's stamped call.
/// Red with serve's CursorServer line removed.
#[tokio::test(flavor = "multi_thread")]
async fn serve_serves_the_cursor_face_and_refuses_it_by_name_when_none_is_mounted() {
    use anemnez_extension::mcp::{STAMP_METADATA_KEY, Stamp};
    use pb::cursor_client::CursorClient;

    let (channel, _manual, _stop, _dir) = served(|faces| faces).await;
    let mut client = CursorClient::new(channel);
    let refused = client.next(next("h", 0, 10)).await.expect_err("no face");
    assert_eq!(refused.code(), tonic::Code::Unimplemented, "{refused:?}");
    assert!(refused.message().starts_with(CURSOR_FACE_UNSERVED), "{}", refused.message());
    let refused = client.commit(commit("h", 1, None)).await.expect_err("no face");
    assert!(refused.message().starts_with(CURSOR_FACE_UNSERVED), "{}", refused.message());

    let f = fixture(&[("h/1", "posted")]);
    let face = CursorFace { products: vec!["ai.anemnez.agora".into()], ..f.face.clone() };
    let (channel, _manual, _stop, _dir) = served(move |faces| faces.cursor(face)).await;
    let mut client = CursorClient::new(channel);
    let answered = client.next(next("h", 0, 10)).await.expect("served to a near listed product").into_inner();
    assert_eq!(items(&answered), [(1, "h/1".to_owned())]);

    let mut stamped = tonic::Request::new(next("h", 0, 10));
    let lane = Stamp::new(Some("K".into()), None, None).to_metadata();
    stamped.metadata_mut().insert_bin(STAMP_METADATA_KEY, tonic::metadata::MetadataValue::from_bytes(&lane));
    let refused = client.next(stamped).await.expect_err("a relayed call is never Agora's own");
    assert_eq!(refused.code(), tonic::Code::PermissionDenied, "{refused:?}");
    assert!(refused.message().starts_with(CURSOR_NOT_YOURS), "the face's own refusal: {}", refused.message());
}

/// A port whose marks() blocks on an async read, as the SDK's default does over `Cursors::refresh`.
struct BlocksOnRefresh(Leader);

impl CursorMarks for BlocksOnRefresh {
    fn marks(&self, recipient: &str) -> Result<Marks, String> {
        // As a port over an async store: legal only on a blocking thread, a panic on a runtime's own.
        tokio::runtime::Handle::current().block_on(async { self.0.marks(recipient) })
    }

    fn commit<'a>(
        &'a self,
        recipient: &'a str,
        mark: Mark,
        through: Pos,
        skip: Option<Skip>,
        judged_to: Pos,
    ) -> Committing<'a> {
        self.0.commit(recipient, mark, through, skip, judged_to)
    }
}

/// CursorMarks::marks is called on a blocking thread for Commit as for Next, so a port over an async store (the SDK's
/// default over Cursors::refresh) may block on its read. Red with Commit reading the marks on the runtime's thread
/// (block_on there panics, "Cannot start a runtime from within a runtime").
#[tokio::test(flavor = "multi_thread")]
async fn a_port_may_block_on_its_store_for_next_and_commit_alike() {
    let f = fixture(&[("h/1", "posted"), ("h/2", "posted")]);
    let leader = Leader {
        log: Arc::clone(&f.log),
        held: Mutex::new(BTreeMap::new()),
        skips: Mutex::new(Vec::new()),
        unread: AtomicBool::new(false),
    };
    let face = CursorFace { marks: Arc::new(BlocksOnRefresh(leader)), ..f.face.clone() };
    let answered = face.next_for(&carried("H", ()), &next("h", 0, 10)).await.expect("Next reads it");
    assert_eq!(items(&answered).len(), 2);
    let moved = face.commit_for(&carried("H", ()), &commit("h", 2, None)).await.expect("Commit reads it");
    assert_eq!(moved.marks.map(|m| m.acked), Some(2));
}

/// A port whose marks() blocks until the row lets it go: one that doesn't keep its own bound.
struct MarksHang(Mutex<std::sync::mpsc::Receiver<()>>);

impl CursorMarks for MarksHang {
    fn marks(&self, _recipient: &str) -> Result<Marks, String> {
        let _released = self.0.lock().expect("held").recv();
        Err("let go".into())
    }

    fn commit<'a>(
        &'a self,
        _recipient: &'a str,
        _mark: Mark,
        _through: Pos,
        _skip: Option<Skip>,
        _judged_to: Pos,
    ) -> Committing<'a> {
        Box::pin(std::future::pending())
    }
}

/// D m/61735 (rule 4, the outer bound the host's): a port whose marks() never returns never hangs the call. Past
/// MARKS_READ_WITHIN on the face's own clock, Commit and Next each answer cursor-marks-unread, its thread let finish.
/// Red with the marks' read awaited unbounded.
#[tokio::test(flavor = "multi_thread")]
async fn a_port_whose_marks_never_answer_is_unread_at_the_hosts_bound() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let log = log_of(&dir.path().join("log"), &[("h/1", "posted")]);
    let (release, held) = std::sync::mpsc::channel::<()>();
    let manual = ManualClock::new();
    let port = Arc::new(MarksHang(Mutex::new(held)));
    let face =
        CursorFace::new(log as Arc<dyn Face>, port, Arc::new(ByPrefix), vec!["agora".to_owned()], manual.clock());
    for next_call in [false, true] {
        let face = face.clone();
        let call = tokio::spawn(async move {
            if next_call {
                face.next_for(&carried("H", ()), &next("h", 0, 10)).await.map(drop)
            } else {
                face.commit_for(&carried("H", ()), &commit("h", 1, None)).await.map(drop)
            }
        });
        // Once the call has parked on the face's clock (the host's marks bound), move exactly past that bound.
        manual.parked(1).await;
        manual.advance(super::MARKS_READ_WITHIN).await;
        let status = call.await.expect("joins").expect_err("unread at the host's bound");
        assert!(status.message().starts_with(CURSOR_MARKS_UNREAD), "{}", status.message());
    }
    drop(release);
}

/// A port that refuses every commit for certain, by name.
struct RefusesSurely;

impl CursorMarks for RefusesSurely {
    fn marks(&self, _recipient: &str) -> Result<Marks, String> {
        Ok(Marks::default())
    }

    fn commit<'a>(
        &'a self,
        _recipient: &'a str,
        _mark: Mark,
        _through: Pos,
        _skip: Option<Skip>,
        _judged_to: Pos,
    ) -> Committing<'a> {
        Box::pin(async { Err(CommitFailed::Refused("cursor-skip-unrecorded: no skip is recorded yet".into())) })
    }
}

/// K m/61764: a port's sure refusal is said as one, FailedPrecondition by its name and "asking again won't", never as
/// Unclear's "asking again is safe", which would have a client retry it for ever. Red with Refused said as Unclear.
#[tokio::test]
async fn a_ports_sure_refusal_is_never_said_as_unclear() {
    let f = fixture(&[("h/1", "posted")]);
    let face = CursorFace { marks: Arc::new(RefusesSurely), ..f.face.clone() };
    let mut handed = commit("h", 1, None);
    handed.mark = pb::CursorMark::Handed as i32;
    let refused = face.commit_for(&carried("H", ()), &handed).await.expect_err("refused");
    assert_eq!(refused.code(), tonic::Code::FailedPrecondition, "{refused:?}");
    assert!(refused.message().starts_with("cursor-skip-unrecorded"), "{}", refused.message());
    assert!(!refused.message().contains("asking again is safe"), "{}", refused.message());
}

/// The cursor face's hand-written wire (anemnez_extension::cursor::wire, what a client with no generated types
/// decodes) is held to this crate's generated types, field for field, both ways, every field set apart, as Health's
/// wire is. It's the gate for any change to cursor.proto (D m/61994): each generated message goes through the wire and
/// back and must come out whole, so a field cursor.proto gains with no wire twin is lost on the way and goes red. Red
/// with any field numbered apart, or one missing from the wire.
#[test]
fn the_cursor_wire_is_cursor_protos_field_for_field() {
    use anemnez_extension::cursor::wire;
    use prost::Message;
    /// `message`, through the wire type `W` and back: whole, or a field the wire doesn't carry.
    fn through<M: Message + Default + PartialEq + std::fmt::Debug, W: Message + Default>(message: &M) -> W {
        let read = W::decode(message.encode_to_vec().as_slice()).expect("the wire decodes it");
        let back = M::decode(read.encode_to_vec().as_slice()).expect("and it decodes back");
        assert_eq!(&back, message, "every field through the wire and back");
        read
    }
    let item = pb::CursorItem {
        position: 7,
        source_key: "h/7".into(),
        kind: "posted".into(),
        urgency: pb::CursorUrgency::Soon as i32,
        subject: "thread".into(),
        re: 3,
        sender: "stoad".into(),
        told: "answered: allowed".into(),
    };
    let reply = pb::CursorNextReply {
        marks: Some(pb::CursorMarks { acked: 2, handed: 5 }),
        read_at_ms: 1_767_225_600_123,
        answer: Some(pb::cursor_next_reply::Answer::Items(pb::CursorItems { items: vec![item], scanned_to: 9 })),
        log: "log-a".into(),
    };
    let read: wire::CursorNextReply = through(&reply);
    let marks = read.marks.expect("marks");
    assert_eq!((marks.acked, marks.handed, read.read_at_ms), (2, 5, 1_767_225_600_123));
    assert_eq!(read.log, "log-a", "the log's id rides the wire twin");
    let Some(wire::Answer::Items(items)) = read.answer else { panic!("items") };
    assert_eq!(items.scanned_to, 9);
    let one = &items.items[0];
    assert_eq!(
        (one.position, one.source_key.as_str(), one.kind.as_str(), one.urgency, one.subject.as_str(), one.re),
        (7, "h/7", "posted", 2, "thread", 3)
    );
    assert_eq!((one.sender.as_str(), one.told.as_str()), ("stoad", "answered: allowed"));
    let trimmed = pb::CursorNextReply {
        answer: Some(pb::cursor_next_reply::Answer::Trimmed(pb::CursorTrimmed { from: 1, to: 4 })),
        ..pb::CursorNextReply::default()
    };
    let read: wire::CursorNextReply = through(&trimmed);
    let Some(wire::Answer::Trimmed(cut)) = read.answer else { panic!("trimmed") };
    assert_eq!((cut.from, cut.to), (1, 4));
    let commit = pb::CursorCommitRequest {
        recipient: "h".into(),
        mark: pb::CursorMark::Acked as i32,
        through: 6,
        session: "s-1".into(),
        skip: Some(pb::CursorSkip { position: 4, why: "unreadable".into() }),
        log: "log-a".into(),
    };
    let _: wire::CursorCommitRequest = through(&commit);
    let _: wire::CursorNextRequest = through(&pb::CursorNextRequest { recipient: "h".into(), after: 2, max: 10 });
    let _: wire::CursorCommitReply =
        through(&pb::CursorCommitReply { marks: Some(pb::CursorMarks { acked: 6, handed: 6 }) });
    // The client builds its requests from Default (they're non_exhaustive), as the face reads them.
    let mut asked = wire::CursorCommitRequest::default();
    asked.recipient = "h".into();
    asked.mark = 1;
    asked.through = 6;
    asked.session = "s-1".into();
    let mut skip = wire::CursorSkip::default();
    skip.position = 4;
    skip.why = "unreadable".into();
    asked.skip = Some(skip);
    asked.log = "log-a".into();
    assert_eq!(pb::CursorCommitRequest::decode(asked.encode_to_vec().as_slice()).expect("decodes"), commit);
}

/// ergon:H/cursor-log-id (I m/96140, D's must a-source-is-its-data m/95927): a face given its log's id says it on every
/// Next, and a commit naming another log is refused `log-moved`, naming this one, with nothing moved, so marks read
/// from a wiped or restored log never move against the new one. A commit naming this log, or none (an older client),
/// moves the mark. Red with the id unsaid, or the check left out.
#[tokio::test]
async fn a_face_says_its_log_and_a_commit_from_another_log_moves_nothing() {
    let mut f = fixture(&[("h/1", "posted"), ("h/2", "posted"), ("h/3", "posted")]);
    f.face = f.face.with_log("log-b");
    let reply = f.face.next_for(&carried("H", ()), &next("h", 0, 10)).await.expect("answered");
    assert_eq!(reply.log, "log-b", "every Next says the log its positions are in");
    let old = pb::CursorCommitRequest { log: "log-a".into(), ..commit("h", 2, None) };
    let said = refused(f.face.commit_for(&carried("H", ()), &old).await, LOG_MOVED);
    assert!(said.contains("log-b") && said.contains("log-a"), "names both: {said}");
    let after = f.face.next_for(&carried("H", ()), &next("h", 0, 10)).await.expect("answered");
    assert_eq!(after.marks, Some(pb::CursorMarks { acked: 0, handed: 0 }), "nothing moved");
    let same = pb::CursorCommitRequest { log: "log-b".into(), ..commit("h", 1, None) };
    let moved = f.face.commit_for(&carried("H", ()), &same).await.expect("this log's commit");
    assert_eq!(moved.marks, Some(pb::CursorMarks { acked: 1, handed: 1 }));
    let unsaid = f.face.commit_for(&carried("H", ()), &commit("h", 2, None)).await.expect("an older client's");
    assert_eq!(unsaid.marks, Some(pb::CursorMarks { acked: 2, handed: 2 }), "no log named: unchecked");
}

/// A face given no log id says none (unknown: the client keys by instance) and checks nothing a commit names, so a
/// producer that keeps no id is served as before. Red with an empty id compared as a log.
#[tokio::test]
async fn a_face_with_no_log_id_says_none_and_checks_nothing() {
    let f = fixture(&[("h/1", "posted")]);
    let reply = f.face.next_for(&carried("H", ()), &next("h", 0, 10)).await.expect("answered");
    assert_eq!(reply.log, "", "unknown");
    let named = pb::CursorCommitRequest { log: "log-a".into(), ..commit("h", 1, None) };
    let moved = f.face.commit_for(&carried("H", ()), &named).await.expect("unchecked");
    assert_eq!(moved.marks, Some(pb::CursorMarks { acked: 1, handed: 1 }));
}
