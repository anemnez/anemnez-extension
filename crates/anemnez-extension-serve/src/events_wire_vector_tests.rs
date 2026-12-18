//! The Events wire's shared vector (testdata/events-wire.json): a Latest reply and each watch frame exactly as
//! hydramq-events' `wire` serves them to a face, so AnemnezEventsCodec's Swift rows read a real producer's bytes through
//! the released codec, never bytes of their own making (ergon:K/swift-events). Red when the file and the wire disagree;
//! `UPDATE_EVENTS_WIRE=1` writes it again after a change that means to move it.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use hydramq_events::{Event, EventsError, Face, Field, Position, Read, Refused, Route, body, wire};

const LOG: &str = "items/vector";

fn at(offset: u64) -> Position {
    Position { log: LOG.into(), offset }
}

/// One book's `moved` fact, as ergond publishes it: its body's `at` is the position the move was judged at.
fn moved(owner: &str, seq: u64, judged_at: i64) -> Event {
    Event {
        producer: "ergon".into(),
        subject: format!("book/{owner}"),
        kind: "moved".into(),
        seq,
        wall_ms: 1_797_588_000_000,
        body: body("ergon.book.moved", &[("at", Field::Int(judged_at))]).expect("a body"),
        route: Route::default(),
    }
}

/// A log that answers Latest with two books' facts, and every read with one scripted answer.
struct Scripted(fn() -> Result<Read, EventsError>);

impl Face for Scripted {
    /// Nothing waits here: every read answers at once.
    fn wake(&self) {}

    fn name(&self) -> &str {
        LOG
    }

    fn read(&self, _: &Position, _: usize) -> Result<Read, EventsError> {
        (self.0)()
    }

    fn read_until(&self, _: &Position, _: usize, _: Duration, _: Option<&AtomicBool>) -> Result<Read, EventsError> {
        (self.0)()
    }

    fn latest_all(&self, _: &str) -> Result<(Vec<Event>, Position), EventsError> {
        Ok((vec![moved("K", 4, 41), moved("O", 9, 81)], at(120)))
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn frame(answer: fn() -> Result<Read, EventsError>) -> String {
    let ask = wire::watch_request(&at(120), 64, Duration::from_secs(10)).expect("a request");
    let face = Scripted(answer);
    hex(&wire::watch(&face, &ask).expect("a watch").next().expect("a frame"))
}

#[test]
fn the_events_wire_vector_is_what_a_producer_serves() {
    let ask = wire::latest_request("book/").expect("a request");
    let read = wire::read_request(&at(120), 64, Duration::ZERO).expect("a request");
    let trimmed = || Err(EventsError::Refused(Refused::Trimmed { from: at(120), to: at(300) }));
    let served = [
        ("latest_hex", hex(&wire::serve(&Scripted(|| Ok(Read::Compacted { floor: at(0) })), &ask))),
        ("events_hex", frame(|| Ok(Read::Events { events: vec![(at(120), moved("K", 5, 42))], next: at(121) }))),
        ("beat_hex", frame(|| Ok(Read::Events { events: Vec::new(), next: at(121) }))),
        ("compacted_hex", frame(|| Ok(Read::Compacted { floor: at(200) }))),
        // Through the read path, which types a trim: the watch's doesn't yet (hydramq-events' Watching, asked of J), and
        // a face reads both with the one frame_reply.
        ("trimmed_hex", hex(&wire::serve(&Scripted(trimmed), &read))),
        (
            "foreign_hex",
            frame(|| Err(EventsError::Refused(Refused::ForeignLog { asked: "items/other".into(), ours: LOG.into() }))),
        ),
    ];
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/events-wire.json");
    if std::env::var_os("UPDATE_EVENTS_WIRE").is_some() {
        let mut vector = serde_json::Map::new();
        vector.insert("about".into(), "The Events wire as hydramq-events serves it, one vector both sides read: the Rust row holds these bytes to the producer's, and AnemnezEventsCodec's Swift rows read them through the released codec (ergon:K/swift-events).".into());
        vector.extend(served.iter().map(|(key, bytes)| ((*key).to_owned(), bytes.clone().into())));
        let text = serde_json::to_string_pretty(&vector).expect("json") + "\n";
        std::fs::write(path, text).expect("the vector written");
    }
    let text = std::fs::read_to_string(path).expect("the shared vector");
    let vector: serde_json::Value = serde_json::from_str(&text).expect("json");
    for (key, bytes) in served {
        assert_eq!(vector[key].as_str(), Some(bytes.as_str()), "{key} is what the producer serves");
    }
}
