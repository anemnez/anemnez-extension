//! A member's replica-group view read by value: never whole on a doubt (J m/39914, M m/39916).

use super::{GroupView, Whole, group_whole, groups_of, wire};

fn view(term: u64, leader: &str, whole: i32, behind: &[&str]) -> wire::GroupView {
    wire::GroupView {
        group: "rooms/1".into(),
        member: "mb14".into(),
        term,
        leader: leader.into(),
        whole,
        behind: behind.iter().map(|b| (*b).to_owned()).collect(),
    }
}

/// M m/39916: unset (proto3's 0) reads Unknown; and WHOLE with members behind, BEHIND with none, or a number this build
/// doesn't know, read Unknown too, never Whole.
#[test]
fn a_doubtful_view_is_never_whole() {
    let read = |w: wire::GroupView| GroupView::from(w).whole;
    assert_eq!(read(view(7, "studio", group_whole::WHOLE, &[])), Whole::Whole);
    assert_eq!(read(view(7, "studio", group_whole::BEHIND, &["mb16"])), Whole::Behind(vec!["mb16".into()]));
    assert_eq!(read(view(7, "studio", group_whole::UNSPECIFIED, &[])), Whole::Unknown, "unset");
    assert_eq!(read(view(7, "studio", group_whole::UNKNOWN, &[])), Whole::Unknown);
    assert_eq!(read(view(7, "studio", group_whole::WHOLE, &["mb16"])), Whole::Unknown, "whole, with members behind");
    assert_eq!(read(view(7, "studio", group_whole::BEHIND, &[])), Whole::Unknown, "behind, naming none");
    assert_eq!(read(view(7, "studio", 9, &[])), Whole::Unknown, "a newer number");
}

/// A leader is known only with both its term and its name: term 0 or an empty name is none.
#[test]
fn a_leader_is_known_only_with_its_term_and_name() {
    let leader = |w: wire::GroupView| GroupView::from(w).leader;
    assert_eq!(leader(view(7, "studio", group_whole::WHOLE, &[])), Some((7, "studio".to_owned())));
    assert_eq!(leader(view(0, "studio", group_whole::WHOLE, &[])), None, "term 0");
    assert_eq!(leader(view(7, "", group_whole::WHOLE, &[])), None, "no name");
}

/// Each typed view goes to the wire and back as it was; and a reply without groups (an older product's) reads none.
#[test]
fn a_view_round_trips_and_an_older_reply_says_none() {
    use prost::Message;
    let views = [
        GroupView::new("rooms/1", "mb14", Some((7, "studio".to_owned())), Whole::Whole),
        GroupView::new("rooms/2", "mb14", Some((3, "mb14".to_owned())), Whole::Behind(vec!["mb16".into()])),
        GroupView::new("rooms/3", "mb14", None, Whole::Unknown),
    ];
    for v in &views {
        assert_eq!(&GroupView::from(wire::GroupView::from(v)), v);
    }
    let reply = wire::HealthGroups { groups: views.iter().map(wire::GroupView::from).collect() }.encode_to_vec();
    assert_eq!(groups_of(&reply).expect("decodes"), views);
    let older = wire::HealthReply {
        state: 2,
        parts: Vec::new(),
        as_of: "c:1".into(),
        detail: String::new(),
        restart_cost: None,
    };
    assert_eq!(groups_of(&older.encode_to_vec()).expect("decodes"), Vec::new());
}
