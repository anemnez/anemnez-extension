//! The cursor calls (CONTRACT.md §2a step d), read the consumer's way (rule 10): against -serve's own CursorFace over
//! a Unix socket, its caller judged as the plane would judge Agora's near call.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anemnez_clock::Clock;
use anemnez_extension::cursor::wire::{Answer, CursorCommitRequest, CursorNextRequest};
use anemnez_extension::peer::{Code, Peer, Role};
use anemnez_extension_serve::cursor_face::{self, Commit, Mark, Pos};
use anemnez_extension_serve::cursor_host::{
    CommitFailed, Committing, CursorFace, CursorItems, CursorMarks, CursorService, Skip,
};
use anemnez_extension_serve::pb;
use hydramq_cursor::Marks;
use hydramq_events::{Event, Events, Face};

use super::{CursorUnread, commit, next};
use crate::test_socket::channel;

const WITHIN: Duration = Duration::from_secs(5);

/// Marks held in memory, decided by the face's own kernel and written by hydramq-cursor's: a leader of one.
struct Held {
    log: Arc<Events>,
    marks: Mutex<BTreeMap<String, Marks>>,
}

impl CursorMarks for Held {
    fn marks(&self, recipient: &str) -> Result<Marks, String> {
        Ok(self.marks.lock().expect("marks").get(recipient).cloned().unwrap_or_default())
    }

    fn commit<'a>(
        &'a self,
        recipient: &'a str,
        mark: Mark,
        through: Pos,
        _skip: Option<Skip>,
        judged_to: Pos,
    ) -> Committing<'a> {
        Box::pin(async move {
            let end = self.log.next_offset().unwrap_or(0);
            let mut held = self.marks.lock().expect("marks");
            let marks = held.entry(recipient.to_owned()).or_default();
            match cursor_face::commit_judged(marks, mark, through, end, judged_to) {
                Ok(Commit::Done(marked)) => Ok(marked),
                Ok(Commit::Write(change)) => {
                    for written in
                        marks.decide(change, None, None).map_err(|e| CommitFailed::Fenced(format!("{e:?}")))?
                    {
                        marks.take(&written);
                    }
                    Ok(cursor_face::marked(marks))
                }
                Err(cursor_face::CommitRefused::PastEnd { end }) => Err(CommitFailed::PastEnd { end }),
                Err(other) => Err(CommitFailed::Unclear(other.to_string())),
            }
        })
    }
}

/// An event is the recipient's whose subject starts with it.
struct ByPrefix;

impl CursorItems for ByPrefix {
    fn item(&self, event: &Event, recipient: &str) -> Result<Option<pb::CursorItem>, String> {
        Ok(event.subject.starts_with(&format!("{recipient}/")).then(|| pb::CursorItem {
            source_key: event.subject.clone(),
            kind: event.kind.clone(),
            ..pb::CursorItem::default()
        }))
    }
}

/// A product serving the cursor face on a socket, its callers judged as Agora's near, house-signed call, its log
/// holding `subjects`. What keeps it up, and a channel to it.
async fn served(subjects: &[&str]) -> (tonic::transport::Channel, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("a temp dir");
    let clock = Clock::system();
    let log = Arc::new(
        Events::open(&dir.path().join("log"), "stoad", "lanes", hydramq_events::Settings::default(), &clock)
            .expect("the log opens"),
    );
    for subject in subjects {
        let body = hydramq_events::body("stoa.posted", &[]).expect("encodes");
        log.publish_next(subject, "posted", &body, 1).expect("published");
    }
    let marks = Arc::new(Held { log: Arc::clone(&log), marks: Mutex::new(BTreeMap::new()) });
    let face = CursorFace::new(log as Arc<dyn Face>, marks, Arc::new(ByPrefix), vec!["ai.anemnez.agora".into()], clock);
    let code = Code { identifier: "ai.anemnez.agora".into(), team: anemnez_trust::ANEMNEZ_TEAM.into() };
    let peer = Peer::from_token([501, 501, 20, 501, 20, 41, 100_001, 7], Ok(code));
    let judged = anemnez_extension_serve::Accepted::new((), peer, Role::Agora).judged().clone();
    let socket = dir.path().join("p.sock");
    let incoming =
        tokio_stream::wrappers::UnixListenerStream::new(tokio::net::UnixListener::bind(&socket).expect("binds"));
    let as_the_plane_judges = tower::ServiceBuilder::new().map_request(move |mut request: http::Request<_>| {
        request.extensions_mut().insert(judged.clone());
        request
    });
    tokio::spawn(
        tonic::transport::Server::builder()
            .layer(as_the_plane_judges)
            .add_service(pb::cursor_server::CursorServer::new(CursorService::Served(face)))
            .serve_with_incoming(incoming),
    );
    (channel(socket).await, dir)
}

/// A Next request, built from Default as the wire's messages are (non_exhaustive).
fn asked(recipient: &str, after: u64) -> CursorNextRequest {
    let mut asked = CursorNextRequest::default();
    asked.recipient = recipient.into();
    asked.after = after;
    asked.max = 10;
    asked
}

/// An acked commit through `through`.
fn acked(recipient: &str, through: u64) -> CursorCommitRequest {
    let mut asked = CursorCommitRequest::default();
    asked.recipient = recipient.into();
    asked.mark = 1;
    asked.through = through;
    asked
}

/// §2a step d: a delivery client reads a recipient's items and marks through Cursor/Next, moves its mark through
/// Cursor/Commit, and the next Next reads it back, all through the client's two calls and the contract's wire. Red
/// with a wire field numbered apart from cursor.proto (the reply decodes with the field lost).
#[tokio::test(flavor = "multi_thread")]
async fn a_client_reads_items_moves_its_mark_and_reads_it_back() {
    let (channel, _dir) = served(&["h/1", "d/2", "h/3"]).await;
    let clock = Clock::system();
    let reply = next(channel.clone(), &clock, WITHIN, &asked("h", 0)).await.expect("answered");
    let Some(Answer::Items(items)) = reply.answer else { panic!("items: {reply:?}") };
    let keys: Vec<(u64, &str)> = items.items.iter().map(|i| (i.position, i.source_key.as_str())).collect();
    assert_eq!(keys, [(1, "h/1"), (3, "h/3")], "h's items, one-based, never d's");
    assert_eq!(reply.marks.map(|m| m.acked), Some(0));
    let marks = commit(channel.clone(), &clock, WITHIN, &acked("h", 3)).await.expect("committed");
    assert_eq!((marks.acked, marks.handed), (3, 3), "acked raises handed with it");
    let again = next(channel, &clock, WITHIN, &asked("h", 3)).await.expect("answered");
    assert_eq!(again.marks.map(|m| m.acked), Some(3), "read back");
}

/// A refusal comes back by its name, never as a mark or an Unanswered: commit-past-end (FailedPrecondition) and
/// cursor-mark-unspecified (InvalidArgument) are Refused, said with the face's own words. Red with every status read
/// as Unanswered.
#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_is_said_by_its_name() {
    let (channel, _dir) = served(&["h/1"]).await;
    let clock = Clock::system();
    match commit(channel.clone(), &clock, WITHIN, &acked("h", 9)).await {
        Err(CursorUnread::Refused(why)) => assert!(why.starts_with("commit-past-end"), "{why}"),
        other => panic!("past the end: {other:?}"),
    }
    let mut unnamed = acked("h", 1);
    unnamed.mark = 0;
    match commit(channel, &clock, WITHIN, &unnamed).await {
        Err(CursorUnread::Refused(why)) => assert!(why.starts_with("cursor-mark-unspecified"), "{why}"),
        other => panic!("no mark named: {other:?}"),
    }
}

/// A product that serves no face is refused cursor-face-unserved by name, never answered a mark. Red with an
/// Unimplemented status read as Unanswered.
#[tokio::test(flavor = "multi_thread")]
async fn an_unserved_face_is_refused_by_name() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let socket = dir.path().join("gone.sock");
    let incoming =
        tokio_stream::wrappers::UnixListenerStream::new(tokio::net::UnixListener::bind(&socket).expect("binds"));
    tokio::spawn(
        tonic::transport::Server::builder()
            .add_service(pb::cursor_server::CursorServer::new(CursorService::Unserved))
            .serve_with_incoming(incoming),
    );
    let clock = Clock::system();
    match next(channel(socket.clone()).await, &clock, WITHIN, &asked("h", 0)).await {
        Err(CursorUnread::Refused(why)) => assert!(why.starts_with("cursor-face-unserved"), "{why}"),
        other => panic!("an unserved face: {other:?}"),
    }
}
