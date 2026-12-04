use std::collections::HashMap;

use super::*;

type Fl = Flights<&'static str, u64>;

#[test]
fn a_second_lookup_joins_with_the_flights_deadline() {
    let mut f = Fl::new(8);
    let Step::Fly(id) = f.lookup(&"k", 0, 10) else { panic!("the first flies") };
    assert_eq!(
        f.lookup(&"k", 3, 50),
        Step::Join { flight: id, by: 10 },
        "the joiner's own later bound never stretches it"
    );
    assert_eq!(f.len(), 1);
}

#[test]
fn the_live_flights_answer_is_taken_once() {
    let mut f = Fl::new(8);
    let Step::Fly(id) = f.lookup(&"k", 2, 10) else { panic!() };
    assert_eq!(f.settle(&"k", id), Some(2), "taken, with when it was asked");
    assert_eq!(f.settle(&"k", id), None, "a second answer is dropped");
    assert!(f.is_empty());
}

#[test]
fn a_flight_nobody_drives_ends_at_its_deadline() {
    let mut f = Fl::new(8);
    let Step::Fly(old) = f.lookup(&"k", 0, 10) else { panic!() };
    assert_eq!(f.next_deadline(), Some(10));
    assert_eq!(f.expire(9), vec![]);
    assert_eq!(f.expire(10), vec![("k", old)]);
    assert_eq!(f.next_deadline(), None);
    let Step::Fly(new) = f.lookup(&"k", 11, 20) else { panic!("a new flight after the old one's end") };
    assert_eq!(f.settle(&"k", old), None, "a late answer for the gone flight is dropped");
    assert_eq!(f.live(&"k"), Some((new, 20)), "and never ends the new one");
}

#[test]
fn a_lookup_past_the_deadline_replaces_the_flight_without_an_expire() {
    let mut f = Fl::new(8);
    let Step::Fly(old) = f.lookup(&"k", 0, 10) else { panic!() };
    let Step::Fly(new) = f.lookup(&"k", 10, 20) else { panic!("a flight at its deadline is gone") };
    assert_ne!(old, new);
    assert_eq!(f.settle(&"k", old), None);
}

#[test]
fn past_the_cap_a_lookup_is_full_never_queued() {
    let mut f = Fl::new(1);
    assert!(matches!(f.lookup(&"a", 0, 10), Step::Fly(_)));
    assert_eq!(f.lookup(&"b", 0, 10), Step::Full);
    assert!(matches!(f.lookup(&"a", 1, 10), Step::Join { .. }), "a join costs no flight");
}

/// Seeded walk over two keys: lookups, settles (of the live id, a stale one, or a never-seen one) and expiries in
/// every order. At most one flight per key; a settle is taken only for the key's live id; ids never repeat.
#[test]
fn every_order_keeps_one_flight_per_key_and_drops_stale_answers() {
    for seed in 1..=500u64 {
        let mut s = seed;
        let mut next = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        };
        let mut f = Flights::<u8, u64>::new(4);
        let mut now = 0u64;
        let mut live: HashMap<u8, (FlightId, u64)> = HashMap::new();
        let mut seen: Vec<FlightId> = Vec::new();
        for _ in 0..60 {
            let key = u8::try_from(next() % 2).expect("small");
            now += next() % 4;
            match next() % 4 {
                0 | 1 => match f.lookup(&key, now, now + 1 + next() % 8) {
                    Step::Fly(id) => {
                        assert!(!seen.contains(&id), "seed {seed}: an id reused");
                        seen.push(id);
                        live.insert(key, (id, f.live(&key).expect("live").1));
                    }
                    Step::Join { flight, by } => {
                        assert_eq!(live.get(&key), Some(&(flight, by)), "seed {seed}");
                        assert!(now < by, "seed {seed}: joined a dead flight");
                    }
                    Step::Full => panic!("seed {seed}: two keys never fill four"),
                },
                2 => {
                    let pick = seen.get(usize::try_from(next()).expect("fits") % seen.len().max(1)).copied();
                    let Some(id) = pick else { continue };
                    let taken = f.settle(&key, id).is_some();
                    let current = live.get(&key).is_some_and(|(l, _)| *l == id);
                    assert_eq!(taken, current, "seed {seed}: taken only for the live id");
                    if taken {
                        live.remove(&key);
                    }
                }
                _ => {
                    let mut order = Vec::new();
                    for (k, id) in f.expire(now) {
                        let (l, by) = live.remove(&k).expect("a gone flight was live");
                        assert_eq!(l, id, "seed {seed}");
                        order.push((by, id));
                    }
                    assert!(order.is_sorted(), "seed {seed}: expire in a stated order, by deadline then id");
                    assert!(live.values().all(|(_, by)| now < *by), "seed {seed}: a dead flight survived expire");
                }
            }
            // A lookup that replaced a dead flight dropped it from the model too.
            live.retain(|k, (id, _)| f.live(k).is_some_and(|(l, _)| l == *id));
            assert!(f.len() <= 2, "seed {seed}: one flight per key");
        }
    }
}
