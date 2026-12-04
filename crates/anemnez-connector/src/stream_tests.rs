//! One row per transition of CONNECTOR.md §5a, each by value; then a walk of event orders checking the invariants, and
//! that every ack goes on a socket open at that moment, after its envelope was kept or found in the seen cache.

use super::*;

const SEC: Duration = Duration::from_secs(1);

fn at(secs: u64) -> Host {
    Host::from_wire_nanos(1_000_000_000_000 + secs * 1_000_000_000)
}

fn policy() -> StreamPolicy {
    StreamPolicy {
        ask_bound: SEC * 10,
        open_bound: SEC * 10,
        silence: SEC * 120,
        keep_bound: SEC * 10,
        backoff: Backoff { initial: SEC * 2, factor: 2, max: SEC * 60, jitter_permille: 0 },
        seen: 3,
    }
}

fn ask(attempt: u64) -> Action {
    Action::Ask { bound: SEC * 10, attempt }
}

fn open(url: &str, socket: u64) -> Action {
    Action::Open { url: url.into(), bound: SEC * 10, socket }
}

fn envelope(socket: u64, envelope: &str, key: &str) -> Event {
    Event::Envelope { socket, envelope: envelope.into(), key: key.into() }
}

fn kept(socket: u64, envelope: &str) -> Event {
    Event::Kept { socket, envelope: envelope.into(), held: Held::New }
}

fn ack(socket: u64, envelope: &str) -> Action {
    Action::Ack { socket, envelope: envelope.into() }
}

fn keep(socket: u64, envelope: &str, key: &str) -> Action {
    Action::Keep { socket, envelope: envelope.into(), key: key.into(), bound: SEC * 10 }
}

/// A stream open on socket 1 at 2 s.
fn open_stream() -> Stream {
    let mut s = Stream::new(policy(), at(0));
    assert_eq!(s.step(at(0), 0, Event::Tick), vec![ask(1)]);
    assert_eq!(s.step(at(1), 0, Event::Asked { attempt: 1, url: "wss://one".into() }), vec![open("wss://one", 1)]);
    assert_eq!(s.step(at(2), 0, Event::Opened { socket: 1 }), vec![]);
    assert_eq!(s.phase(), &Phase::Steady);
    assert_eq!(s.live(), Some(Live { socket: 1, silent_at: at(122) }));
    s
}

#[test]
fn a_stream_asks_then_opens_then_is_steady_until_its_silence() {
    let mut s = open_stream();
    assert_eq!(s.deadline(), Some(at(122)));
    s.step(at(60), 0, Event::Progress { socket: 1 });
    assert_eq!(s.deadline(), Some(at(180)), "progress moves the silence on");
    assert_eq!(s.step(at(179), 0, Event::Tick), vec![], "not yet silent");
    assert_eq!(s.step(at(180), 0, Event::Tick), vec![Action::Close { socket: 1 }]);
    assert_eq!(s.phase(), &Phase::Idle { next: at(182) }, "closed, and asked again on Backoff");
    assert_eq!(s.live(), None);
}

#[test]
fn only_the_ask_in_flight_opens_a_socket() {
    let mut s = Stream::new(policy(), at(0));
    s.step(at(0), 0, Event::Tick);
    // The ask passes its bound: asked again on Backoff, then a second ask.
    assert_eq!(s.step(at(10), 0, Event::Tick), vec![]);
    assert_eq!(s.step(at(12), 0, Event::Tick), vec![ask(2)]);
    // Ask 1's late URL opens nothing.
    assert_eq!(s.step(at(13), 0, Event::Asked { attempt: 1, url: "wss://late".into() }), vec![]);
    assert_eq!(s.step(at(13), 0, Event::Asked { attempt: 2, url: "wss://two".into() }), vec![open("wss://two", 2)]);
    // A socket from an open the machine never asked for, or gave up on, is closed and never used.
    assert_eq!(s.step(at(14), 0, Event::Opened { socket: 1 }), vec![Action::Close { socket: 1 }]);
    assert_eq!(s.step(at(14), 0, Event::Opened { socket: 2 }), vec![]);
    assert_eq!(s.live().map(|l| l.socket), Some(2));
    // A repeat for the socket in use changes nothing: never closed under the machine.
    assert_eq!(s.step(at(15), 0, Event::Opened { socket: 2 }), vec![]);
    assert_eq!(s.live().map(|l| l.socket), Some(2));
}

#[test]
fn an_open_past_its_bound_is_closed_and_asked_again_on_backoff() {
    let mut s = Stream::new(policy(), at(0));
    s.step(at(0), 0, Event::Tick);
    s.step(at(1), 0, Event::Asked { attempt: 1, url: "wss://one".into() });
    assert_eq!(s.step(at(11), 0, Event::Tick), vec![Action::Close { socket: 1 }]);
    assert_eq!(s.phase(), &Phase::Idle { next: at(13) });
    // It opens after all: closed, never used.
    assert_eq!(s.step(at(12), 0, Event::Opened { socket: 1 }), vec![Action::Close { socket: 1 }]);
    assert_eq!(s.live(), None);
}

#[test]
fn failures_in_a_row_back_off_and_an_open_resets_it() {
    let mut s = Stream::new(policy(), at(0));
    s.step(at(0), 0, Event::Tick);
    s.step(at(1), 0, Event::AskFailed { attempt: 1, why: "502".into(), failure: Failure::Transient });
    assert_eq!(s.phase(), &Phase::Idle { next: at(3) });
    s.step(at(3), 0, Event::Tick);
    s.step(at(4), 0, Event::Asked { attempt: 2, url: "wss://two".into() });
    s.step(at(5), 0, Event::OpenFailed { socket: 2, why: "reset".into(), failure: Failure::Transient });
    assert_eq!(s.phase(), &Phase::Idle { next: at(9) }, "the second wait is twice the first");
    s.step(at(9), 0, Event::Tick);
    s.step(at(9), 0, Event::Asked { attempt: 3, url: "wss://three".into() });
    s.step(at(9), 0, Event::Opened { socket: 3 });
    s.step(at(10), 0, Event::Closed { socket: 3, why: "dropped".into() });
    assert_eq!(s.phase(), &Phase::Idle { next: at(12) }, "an open started the count again");
}

#[test]
fn a_refusal_is_said_and_asks_nothing_until_cleared() {
    let mut s = Stream::new(policy(), at(0));
    s.step(at(0), 0, Event::Tick);
    let said = s.step(at(1), 0, Event::AskFailed { attempt: 1, why: "invalid_auth".into(), failure: Failure::Refused });
    let [Action::Say { why }] = said.as_slice() else { panic!("said once: {said:?}") };
    assert!(why.starts_with("invalid_auth: "), "{why}");
    assert!(why.contains("new Ladon version") && why.contains("clear"), "both ways out: {why}");
    assert_eq!(s.deadline(), None);
    assert_eq!(s.step(at(1000), 0, Event::Tick), vec![], "nothing asked");
    s.step(at(1001), 0, Event::Cleared);
    assert_eq!(s.step(at(1001), 0, Event::Tick), vec![ask(2)]);
}

#[test]
fn a_host_off_the_list_closes_the_open_socket_and_is_refused() {
    let mut s = open_stream();
    s.step(at(10), 0, Event::Retiring { socket: 1 });
    s.step(at(11), 0, Event::Asked { attempt: 2, url: "wss://elsewhere".into() });
    let said = s.step(
        at(11),
        0,
        Event::OpenFailed { socket: 2, why: "egress-unlisted: elsewhere".into(), failure: Failure::Refused },
    );
    assert_eq!(said[0], Action::Close { socket: 1 });
    assert!(matches!(said[1], Action::Say { .. }));
    assert!(matches!(s.phase(), Phase::Refused { .. }));
    assert_eq!(s.live(), None);
}

#[test]
fn an_envelope_is_kept_then_acked_on_its_socket() {
    let mut s = open_stream();
    assert_eq!(s.step(at(3), 0, envelope(1, "e1", "Ev1")), vec![keep(1, "e1", "Ev1")]);
    // A redelivery while the append is in flight asks no second append.
    assert_eq!(s.step(at(3), 0, envelope(1, "e1", "Ev1")), vec![]);
    assert_eq!(s.step(at(4), 0, kept(1, "e1")), vec![ack(1, "e1")]);
    // A second answer to the same append acks nothing more.
    assert_eq!(s.step(at(4), 0, kept(1, "e1")), vec![]);
}

#[test]
fn the_inbox_is_the_dedupe_and_the_seen_set_only_saves_an_append() {
    let mut s = open_stream();
    s.step(at(3), 0, envelope(1, "e1", "Ev1"));
    s.step(at(3), 0, kept(1, "e1"));
    // Redelivered under a new envelope id, same event: the cache acks it with no append.
    assert_eq!(s.step(at(4), 0, envelope(1, "e2", "Ev1")), vec![ack(1, "e2")]);
    // After a restart the cache is empty: the redelivery goes to the log, which answers it already held, and is acked.
    let mut restarted = open_stream();
    assert_eq!(restarted.step(at(5), 0, envelope(1, "e3", "Ev1")), vec![keep(1, "e3", "Ev1")]);
    assert_eq!(
        restarted.step(at(5), 0, Event::Kept { socket: 1, envelope: "e3".into(), held: Held::AlreadyHeld }),
        vec![ack(1, "e3")]
    );
}

#[test]
fn an_append_unanswered_past_its_bound_is_dropped_said_once_and_never_acked() {
    let mut s = open_stream();
    s.step(at(3), 0, envelope(1, "e1", "Ev1"));
    assert_eq!(s.deadline(), Some(at(13)), "the append's bound is the nearest deadline");
    assert_eq!(s.step(at(12), 0, Event::Tick), vec![], "not yet");
    let said = s.step(at(13), 0, Event::Tick);
    let [Action::Say { why }] = said.as_slice() else { panic!("said once: {said:?}") };
    assert!(why.contains("e1") && why.contains("not acked"), "{why}");
    assert_eq!(s.step(at(14), 0, Event::Tick), vec![], "said once");
    assert_eq!(s.deadline(), Some(at(123)), "the entry is gone: the silence is next");
    // Its late answer acks nothing; the vendor's redelivery is kept afresh.
    assert_eq!(s.step(at(15), 0, kept(1, "e1")), vec![]);
    assert_eq!(s.step(at(16), 0, envelope(1, "e1", "Ev1")), vec![keep(1, "e1", "Ev1")]);
}

#[test]
fn a_failed_append_is_not_acked() {
    let mut s = open_stream();
    s.step(at(3), 0, envelope(1, "e1", "Ev1"));
    let said = s.step(at(4), 0, Event::KeepFailed { socket: 1, envelope: "e1".into(), why: "disk full".into() });
    assert!(matches!(said.as_slice(), [Action::Say { .. }]), "{said:?}");
    // Redelivered: kept afresh, never from the cache.
    assert_eq!(s.step(at(5), 0, envelope(1, "e1", "Ev1")), vec![keep(1, "e1", "Ev1")]);
}

#[test]
fn an_ack_goes_on_its_socket_or_nowhere() {
    let mut s = open_stream();
    s.step(at(3), 0, envelope(1, "e1", "Ev1"));
    // A handover: the new socket opens, the old is closed, then the old envelope's append answers.
    s.step(at(4), 0, Event::Retiring { socket: 1 });
    s.step(at(5), 0, Event::Asked { attempt: 2, url: "wss://two".into() });
    assert_eq!(s.step(at(6), 0, Event::Opened { socket: 2 }), vec![Action::Close { socket: 1 }]);
    let said = s.step(at(7), 0, kept(1, "e1"));
    let [Action::Say { why }] = said.as_slice() else { panic!("not acked, said: {said:?}") };
    assert!(why.contains("not acked"), "{why}");
    // The vendor redelivers it on the open socket, where the cache (or the log) answers.
    assert_eq!(s.step(at(8), 0, envelope(2, "e1b", "Ev1")), vec![ack(2, "e1b")]);
    // An envelope on a socket not open is not kept.
    assert_eq!(s.step(at(8), 0, envelope(1, "e9", "Ev9")), vec![]);
}

#[test]
fn a_retiring_socket_stays_in_use_until_its_successor_opens() {
    let mut s = open_stream();
    assert_eq!(s.step(at(10), 0, Event::Retiring { socket: 1 }), vec![ask(2)]);
    // Said again while the handover is in flight: one ask at a time, never a second.
    assert_eq!(s.step(at(10), 0, Event::Retiring { socket: 1 }), vec![]);
    assert_eq!(s.step(at(11), 0, envelope(1, "e1", "Ev1")), vec![keep(1, "e1", "Ev1")]);
    assert_eq!(s.step(at(11), 0, kept(1, "e1")), vec![ack(1, "e1")]);
    s.step(at(12), 0, Event::Asked { attempt: 2, url: "wss://two".into() });
    // The handover's open fails: the retiring socket stays in use and the ask goes again on Backoff.
    s.step(at(13), 0, Event::OpenFailed { socket: 2, why: "reset".into(), failure: Failure::Transient });
    assert_eq!(s.live().map(|l| l.socket), Some(1));
    assert_eq!(s.phase(), &Phase::Idle { next: at(15) });
    assert_eq!(s.step(at(15), 0, Event::Tick), vec![ask(3)]);
}

#[test]
fn stop_closes_everything_and_asks_nothing_more() {
    let mut s = open_stream();
    s.step(at(10), 0, Event::Retiring { socket: 1 });
    s.step(at(11), 0, Event::Asked { attempt: 2, url: "wss://two".into() });
    assert_eq!(s.step(at(12), 0, Event::Stop), vec![Action::Close { socket: 2 }, Action::Close { socket: 1 }]);
    assert_eq!(s.deadline(), None);
    assert_eq!(s.step(at(500), 0, Event::Tick), vec![]);
    assert_eq!(s.step(at(500), 0, Event::Cleared), vec![]);
    assert_eq!(s.phase(), &Phase::Stopped, "a clear restarts only a refused stream");
}

#[test]
fn a_clear_moves_only_a_refused_stream() {
    let mut s = open_stream();
    s.step(at(3), 0, Event::Cleared);
    assert_eq!(s.phase(), &Phase::Steady);
    assert_eq!(s.deadline(), Some(at(122)), "no ask is armed");
}

#[test]
fn the_seen_cache_holds_only_the_newest_keys() {
    let mut s = open_stream();
    for (i, key) in ["A", "B", "C", "D"].iter().enumerate() {
        let e = format!("e{i}");
        s.step(at(3), 0, envelope(1, &e, key));
        s.step(at(3), 0, kept(1, &e));
    }
    s.check().expect("bounded");
    // A, the oldest, left the cache: its redelivery is appended again, and the log answers.
    assert_eq!(s.step(at(4), 0, envelope(1, "x", "A")), vec![keep(1, "x", "A")]);
    assert_eq!(s.step(at(4), 0, envelope(1, "y", "D")), vec![ack(1, "y")]);
}

/// Every order of events up to a depth keeps the invariants, and every ack goes on a socket open when it is said,
/// for an envelope kept (answered Kept) or found in the cache, never twice for one delivery.
#[test]
fn every_order_of_events_keeps_the_invariants_and_acks_only_what_was_kept() {
    fn events(s: &Stream) -> Vec<Event> {
        let a = s.attempt;
        let mut all = vec![
            Event::Tick,
            Event::Asked { attempt: a, url: "wss://u".into() },
            Event::Asked { attempt: a.saturating_sub(1), url: "wss://late".into() },
            Event::AskFailed { attempt: a, why: "t".into(), failure: Failure::Transient },
            Event::AskFailed { attempt: a, why: "r".into(), failure: Failure::Refused },
            Event::Opened { socket: a },
            Event::OpenFailed { socket: a, why: "t".into(), failure: Failure::Transient },
            Event::Cleared,
            Event::Stop,
        ];
        for socket in [a.saturating_sub(1), a] {
            all.extend([
                Event::Progress { socket },
                envelope(socket, "e", "K"),
                envelope(socket, "f", "K"),
                kept(socket, "e"),
                Event::KeepFailed { socket, envelope: "f".into(), why: "x".into() },
                Event::Retiring { socket },
                Event::Closed { socket, why: "c".into() },
            ]);
        }
        all
    }
    /// What the host knows: the sockets open (by Opened, until Close or Closed), and each delivery's state.
    #[derive(Clone, Default)]
    struct Seen {
        open: BTreeSet<u64>,
        /// (socket, envelope) delivered, not yet acked.
        pending: BTreeSet<(u64, String)>,
        /// (socket, envelope) answered Kept, or delivered while the cache held its key.
        ackable: BTreeSet<(u64, String)>,
    }
    fn walk(s: &Stream, host: &Seen, now: u64, depth: u32) {
        if depth == 0 {
            return;
        }
        for event in events(s) {
            // Time moves only on a tick: far enough to pass every bound.
            let laters: &[u64] = if event == Event::Tick { &[0, 150] } else { &[0] };
            for &later in laters {
                let mut s = s.clone();
                let mut host = host.clone();
                let cached = if let Event::Envelope { key, .. } = &event { s.seen.contains(key) } else { false };
                match &event {
                    Event::Opened { socket } => {
                        host.open.insert(*socket);
                    }
                    Event::Closed { socket, .. } => {
                        host.open.remove(socket);
                    }
                    Event::Envelope { socket, envelope, .. } if host.open.contains(socket) => {
                        host.pending.insert((*socket, envelope.clone()));
                        if cached {
                            host.ackable.insert((*socket, envelope.clone()));
                        }
                    }
                    Event::Kept { socket, envelope, .. } if s.keeping.contains_key(&(*socket, envelope.clone())) => {
                        host.ackable.insert((*socket, envelope.clone()));
                    }
                    Event::Envelope { .. }
                    | Event::Kept { .. }
                    | Event::Tick
                    | Event::Asked { .. }
                    | Event::AskFailed { .. }
                    | Event::OpenFailed { .. }
                    | Event::Progress { .. }
                    | Event::KeepFailed { .. }
                    | Event::Retiring { .. }
                    | Event::Cleared
                    | Event::Stop => {}
                }
                let t = now + later;
                let before = s.phase.clone();
                for action in s.step(at(t), 0, event.clone()) {
                    match action {
                        Action::Ack { socket, envelope } => {
                            let delivery = (socket, envelope);
                            assert!(host.open.contains(&socket), "acked on socket {socket}, not open: {event:?}");
                            assert!(host.ackable.remove(&delivery), "acked unkept {delivery:?} on {event:?}");
                            assert!(host.pending.remove(&delivery), "acked twice {delivery:?}");
                        }
                        Action::Close { socket } => {
                            host.open.remove(&socket);
                        }
                        Action::Ask { .. } => {
                            // One ask in flight: never from Asking or Opening (rule: one URL per bot at a time).
                            assert!(
                                matches!(before, Phase::Idle { .. } | Phase::Steady),
                                "asked from {before:?} on {event:?}"
                            );
                        }
                        Action::Open { .. } | Action::Keep { .. } | Action::Say { .. } => {}
                    }
                }
                s.check().unwrap_or_else(|e| panic!("{e} after {event:?}"));
                if let Some(live) = s.live {
                    assert!(host.open.contains(&live.socket), "in use socket {} the host closed", live.socket);
                }
                walk(&s, &host, t, depth - 1);
            }
        }
    }
    let s = Stream::new(policy(), at(0));
    walk(&s, &Seen::default(), 0, 4);
}
