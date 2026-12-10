//! The calls log's rows: one intent is one call, an outcome is written once and only after an intent, a recovery's
//! intent supersedes an unanswered one, every record reads back after a restart, and a record Slack wrote before the
//! lift reads the same.

use anemnez_clock::ManualClock;

use super::*;

/// Slack's intent body, as Slack declares it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Post {
    channel: String,
    thread: Option<String>,
    text: String,
}

/// What a Slack post came to: its `ts`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Posted {
    ts: Option<String>,
}

type Log = CallsLog<Post, Posted>;

fn open(dir: &Path) -> Log {
    Log::open(dir, "slack.call", ManualClock::new().clock()).expect("opened").0
}

fn sent(ts: Option<&str>) -> Outcome<Posted> {
    Outcome::Sent(Posted { ts: ts.map(str::to_owned) })
}

fn intent(text: &str) -> Intent<Post> {
    Intent {
        method: "chat.postMessage".into(),
        body: Post { channel: "C1".into(), thread: None, text: text.into() },
        term: 7,
        wall_ms: 1_700_000_000_000,
        supersedes: false,
        grant: None,
    }
}

/// A grant is kept in its intent, and a record written before grants were kept reads as none: an older record is
/// never refused for what it lacks, and an older reader skips what it doesn't know.
#[test]
fn an_intent_keeps_its_grant_and_an_older_record_reads_as_none() {
    let granted = Record::<Post, Posted>::Intent(Intent { grant: Some("g-1".into()), ..intent("hi") });
    let json = serde_json::to_string(&granted).expect("written");
    assert!(json.contains(r#""grant":"g-1""#), "{json}");
    assert_eq!(serde_json::from_str::<Record<Post, Posted>>(&json).expect("read"), granted);
    let older = serde_json::to_string(&Record::<Post, Posted>::Intent(intent("hi"))).expect("written");
    assert!(!older.contains("grant"), "none is never written: {older}");
    assert_eq!(
        serde_json::from_str::<Record<Post, Posted>>(&older).expect("read"),
        Record::<Post, Posted>::Intent(intent("hi"))
    );
}

#[tokio::test]
async fn a_second_send_with_one_intent_is_the_first_call() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let calls = open(dir.path());
    assert_eq!(calls.intend("one-ybor/m/42", intent("hello")).await.expect("written"), Intended::New);
    assert_eq!(
        calls.intend("one-ybor/m/42", intent("hello again")).await.expect("read"),
        Intended::Already(Stands::Unanswered(intent("hello"))),
        "the same intent is the same call, never a second send"
    );
    let sent = sent(Some("1.000001"));
    calls.settle("one-ybor/m/42", sent.clone()).await.expect("settled");
    assert_eq!(
        calls.intend("one-ybor/m/42", intent("hello")).await.expect("read"),
        Intended::Already(Stands::Settled(intent("hello"), sent))
    );
    assert_eq!(calls.intend("two-ybor/m/42", intent("hello")).await.expect("written"), Intended::New);
}

#[tokio::test]
async fn an_outcome_is_written_once_and_only_after_an_intent() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let calls = open(dir.path());
    let refused = Outcome::Refused { why: "not_in_channel".into(), fix: "invite the bot".into() };
    assert!(calls.settle("one-ybor/m/1", refused.clone()).await.is_err(), "no intent, no outcome");
    calls.intend("one-ybor/m/1", intent("hi")).await.expect("written");
    calls.settle("one-ybor/m/1", refused.clone()).await.expect("settled");
    assert!(calls.settle("one-ybor/m/1", sent(None)).await.is_err(), "settled once");
    assert_eq!(calls.stands("one-ybor/m/1").await.expect("read"), Stands::Settled(intent("hi"), refused));
    assert_eq!(calls.stands("one-ybor/m/2").await.expect("read"), Stands::Unknown);
}

#[tokio::test]
async fn a_recovery_supersedes_an_unanswered_intent_and_survives_a_restart() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let before = open(dir.path());
    before.intend("one-ybor/m/9", intent("hi")).await.expect("written");
    before.close().await;
    let calls = open(dir.path());
    assert_eq!(calls.stands("one-ybor/m/9").await.expect("read"), Stands::Unanswered(intent("hi")));
    let again = Intent { term: 8, supersedes: true, ..intent("hi") };
    calls.supersede("one-ybor/m/9", again.clone()).await.expect("superseded");
    assert_eq!(calls.stands("one-ybor/m/9").await.expect("read"), Stands::Unanswered(again.clone()));
    let sent = sent(Some("1.000009"));
    calls.settle("one-ybor/m/9", sent.clone()).await.expect("one outcome closes both");
    assert_eq!(calls.stands("one-ybor/m/9").await.expect("read"), Stands::Settled(again, sent));
    assert!(calls.supersede("one-ybor/m/9", intent("hi")).await.is_err(), "a settled call is never recovered");
}

/// A record Slack wrote before the lift, byte for byte, reads as the same intent and outcome: the body's keys sit
/// beside the shared ones, and a sent outcome's beside its tag (rule 8: the on-disk shape didn't change). Red with the
/// body nested under a key of its own.
#[test]
fn a_record_slack_wrote_before_the_lift_reads_the_same() {
    let written = r#"{"record":"intent","method":"chat.postMessage","channel":"C1","thread":null,"text":"hi","term":7,"wall_ms":1700000000000,"supersedes":false}"#;
    let read: Record<Post, Posted> = serde_json::from_str(written).expect("read");
    assert_eq!(read, Record::Intent(intent("hi")));
    assert_eq!(serde_json::to_string(&read).expect("written"), written, "and writes the same bytes");
    let settled = r#"{"record":"outcome","came_to":"sent","ts":"1.000001"}"#;
    let read: Record<Post, Posted> = serde_json::from_str(settled).expect("read");
    assert_eq!(read, Record::Outcome(sent(Some("1.000001"))));
    assert_eq!(serde_json::to_string(&read).expect("written"), settled);
    let refused = r#"{"record":"outcome","came_to":"refused","why":"not_in_channel","fix":"invite the bot"}"#;
    assert!(matches!(
        serde_json::from_str::<Record<Post, Posted>>(refused).expect("read"),
        Record::Outcome(Outcome::Refused { .. })
    ));
}

/// A call retention dropped is never sent again (E's [retention-never-drops-unanswered]): its intent reads as dropped,
/// never unknown, so a second send with it finds the first. Red with a dropped stream read as Unknown: the same intent
/// is written New, and sent twice.
#[tokio::test]
async fn a_call_retention_dropped_is_never_sent_again() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let clock = ManualClock::new();
    let calls = short_kept(dir.path(), &clock);
    assert_eq!(calls.intend("one-ybor/m/1", intent("hi")).await.expect("written"), Intended::New);
    clock.advance(Duration::from_secs(5)).await;
    calls.intend("one-ybor/m/2", intent("later")).await.expect("written");
    calls.intend("one-ybor/m/3", intent("later still")).await.expect("written");
    assert_eq!(calls.stands("one-ybor/m/1").await.expect("read"), Stands::Dropped, "dropped, never unknown");
    assert_eq!(
        calls.intend("one-ybor/m/1", intent("hi")).await.expect("read"),
        Intended::Already(Stands::Dropped),
        "the same intent is the first call, never a second send"
    );
    assert!(calls.settle("one-ybor/m/1", sent(None)).await.is_err(), "nothing to settle");
    assert_eq!(calls.stands("one-ybor/m/9").await.expect("read"), Stands::Unknown, "a call never made is unknown");
}

/// A log whose every append is a segment of its own, kept a second: retention by age, in a row.
fn short_kept(dir: &Path, clock: &ManualClock) -> Log {
    let kept = Settings {
        segment_bytes: 1,
        retention: Retention { max_age_ms: Some(1_000), max_bytes: None, max_segments: None },
        ..Settings::default()
    };
    Log::open_under(dir, "slack.call", clock.clock(), kept).expect("opened").0
}

/// A call whose intent aged out while its outcome stayed is settled, with that outcome, never an error (J's
/// [aged-intent-out-of-turn]): stands, intend and the recovery scan all answer. Red with an outcome first read out of
/// turn: intend refuses that key for good, and one aged call fails every recovery scan.
#[tokio::test]
async fn a_call_whose_intent_aged_out_is_still_settled() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let clock = ManualClock::new();
    let calls = short_kept(dir.path(), &clock);
    calls.intend("one-ybor/m/1", intent("hi")).await.expect("written");
    clock.advance(Duration::from_secs(5)).await;
    calls.settle("one-ybor/m/1", sent(Some("1.000001"))).await.expect("settled, and the intent's segment aged out");
    let aged = Stands::AgedSettled(sent(Some("1.000001")));
    assert_eq!(calls.stands("one-ybor/m/1").await.expect("read"), aged);
    assert_eq!(calls.intend("one-ybor/m/1", intent("hi")).await.expect("read"), Intended::Already(aged));
    calls.intend("one-ybor/m/2", intent("open")).await.expect("written");
    let open = calls.unanswered("one-ybor").await.expect("the scan answers");
    assert_eq!(open.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["m/2"]);
}

/// Every ask of the log is bounded on the clock (J's [owned-with-unbounded]): a log thread that doesn't answer is
/// unclear at LOG_WITHIN, never a wait forever. Red with the ask unbounded: the row never ends.
#[tokio::test]
async fn an_ask_of_a_stalled_log_is_unclear_at_its_bound() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let clock = ManualClock::new();
    let calls = Log::open(dir.path(), "slack.call", clock.clock()).expect("opened").0;
    let (release, stalled) = std::sync::mpsc::channel::<()>();
    let (began, beginning) = tokio::sync::oneshot::channel::<()>();
    let owner = calls.log.clone();
    let held = tokio::spawn(async move {
        owner
            .with(move |_| {
                let _ = began.send(());
                let _ = stalled.recv();
            })
            .await
    });
    beginning.await.expect("the log thread is held");
    let (answer, _) =
        clock.run_until(calls.intend("one-ybor/m/1", intent("hi")), LOG_WITHIN * 2).await.expect("ends in its bound");
    let said = answer.expect_err("unclear");
    assert!(said.contains("unclear"), "{said}");
    release.send(()).expect("released");
    held.await.expect("joined").expect("ran");
}

/// A call retention dropped stays dropped across a restart (E's [dropped-survives-reopen]): the log keeps a stream's
/// next position when every record of it is gone, so a reopened log never reads it as unknown and sends it again.
#[tokio::test]
async fn a_dropped_call_stays_dropped_after_a_restart() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let clock = ManualClock::new();
    let calls = short_kept(dir.path(), &clock);
    calls.intend("one-ybor/m/1", intent("hi")).await.expect("written");
    clock.advance(Duration::from_secs(5)).await;
    calls.intend("one-ybor/m/2", intent("later")).await.expect("written");
    calls.intend("one-ybor/m/3", intent("later still")).await.expect("written");
    assert_eq!(calls.stands("one-ybor/m/1").await.expect("read"), Stands::Dropped);
    calls.close().await;
    let again = short_kept(dir.path(), &clock);
    assert_eq!(again.stands("one-ybor/m/1").await.expect("read"), Stands::Dropped, "dropped after a restart too");
}

/// The recovery scan reads the log a page of streams at a time, each page its own bounded ask, and finds every
/// unanswered call across the pages, none settled and none another binding's (J's [scan-under-one-bound]). Red with the
/// scan stopped after its first page.
#[tokio::test]
async fn the_recovery_scan_finds_every_unanswered_call_across_its_pages() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let calls = open(dir.path());
    let many = SCAN_PAGE + 3;
    for n in 0..many {
        calls.intend(&format!("one-ybor/m/{n}"), intent("hi")).await.expect("written");
    }
    calls.settle("one-ybor/m/0", sent(None)).await.expect("settled");
    calls.intend("two-ybor/m/1", intent("theirs")).await.expect("written");
    let open = calls.unanswered("one-ybor").await.expect("scanned");
    assert_eq!(open.len(), many - 1, "every page read, the settled call left out");
    assert!(open.iter().all(|(key, _)| key.starts_with("m/") && key != "m/0"), "keys are the intent alone");
}
