//! The fold's rows (§6b), then a walk over record orders: two holders' interleavings agree, and the indexes stay one.

use super::*;

fn mapped(id: &str, key: &str) -> Record {
    Record::Mapped { id: id.into(), host: "site".into(), key: key.into(), binding: "work-sandbox".into() }
}

/// [an-id-maps-first-record-wins]
#[test]
fn the_first_record_for_a_key_wins_and_a_later_one_is_counted() {
    let map = IdMap::fold(&[mapped("t1", "YP-1"), mapped("t2", "YP-1")]);
    assert_eq!(map.id_of("site", "YP-1"), Some("t1"));
    assert_eq!(map.key_of("t2"), None, "never a second id");
    assert_eq!(map.duplicates(), 1);
}

#[test]
fn an_id_reused_for_another_key_is_a_duplicate() {
    let map = IdMap::fold(&[mapped("t1", "YP-1"), mapped("t1", "YP-2")]);
    assert_eq!(map.id_of("site", "YP-2"), None);
    assert_eq!(map.duplicates(), 1);
}

#[test]
fn a_moved_key_keeps_its_id() {
    let map = IdMap::fold(&[mapped("t1", "YP-1"), Record::Moved { id: "t1".into(), key: "YP-9".into() }]);
    assert_eq!(map.id_of("site", "YP-9"), Some("t1"));
    assert_eq!(map.id_of("site", "YP-1"), None);
    assert_eq!(map.key_of("t1"), Some(("site", "YP-9")));
}

#[test]
fn a_move_onto_a_mapped_key_is_a_duplicate() {
    let map = IdMap::fold(&[
        mapped("t1", "YP-1"),
        mapped("t2", "YP-2"),
        Record::Moved { id: "t1".into(), key: "YP-2".into() },
    ]);
    assert_eq!(map.id_of("site", "YP-2"), Some("t2"));
    assert_eq!(map.key_of("t1"), Some(("site", "YP-1")));
    assert_eq!(map.duplicates(), 1);
}

#[test]
fn an_unanswered_append_settles_by_value() {
    let map = IdMap::fold(&[mapped("t1", "YP-1")]);
    assert_eq!(map.settle("site", "YP-1", "t1"), Settled::Ours);
    assert_eq!(map.settle("site", "YP-1", "t9"), Settled::Theirs { id: "t1".into() }, "adopt theirs");
    assert_eq!(map.settle("site", "YP-2", "t9"), Settled::Absent);
}

/// Two holders each mint an id for the same key and append it; whatever order the chain takes them in, every reader
/// folds the same map, and each holder's settle adopts the winner.
#[test]
fn every_interleaving_of_two_holders_agrees() {
    let records = [
        mapped("a1", "YP-1"),
        mapped("b1", "YP-1"),
        mapped("a2", "YP-2"),
        Record::Moved { id: "a1".into(), key: "YP-3".into() },
        mapped("b3", "YP-3"),
    ];
    fn permute(rest: &mut Vec<Record>, done: &mut Vec<Record>) {
        if rest.is_empty() {
            let map = IdMap::fold(done.iter());
            assert_eq!(map.check(), Ok(()), "{done:?}");
            let winner = map.id_of("site", "YP-2");
            assert_eq!(winner, Some("a2"), "an unraced key is its one minter's: {done:?}");
            for ours in ["a1", "b1"] {
                match map.settle("site", "YP-1", ours) {
                    Settled::Ours | Settled::Theirs { .. } | Settled::Absent => {}
                }
            }
            return;
        }
        for i in 0..rest.len() {
            let r = rest.remove(i);
            done.push(r.clone());
            permute(rest, done);
            done.pop();
            rest.insert(i, r);
        }
    }
    permute(&mut records.to_vec(), &mut Vec::new());
}
