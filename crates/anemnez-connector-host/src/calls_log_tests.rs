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
