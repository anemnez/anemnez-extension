//! [`RoutedItems`]'s rows: whose an event is, how soon, and its key, from the event's own route alone.

use hydramq_events::{Event, Route};

use super::{ROUTE_URGENCY_UNKNOWN, RoutedItems};
use crate::cursor_host::CursorItems;
use crate::pb;

fn routed(to: &[&str], cc: &[&str], urgency: &str) -> Event {
    Event {
        producer: "irisd".to_owned(),
        subject: "card/card-01/answered".to_owned(),
        kind: "card.answered".to_owned(),
        seq: 3,
        wall_ms: 0,
        body: vec![],
        route: Route {
            to: to.iter().map(|s| (*s).to_owned()).collect(),
            cc: cc.iter().map(|s| (*s).to_owned()).collect(),
            urgency: urgency.to_owned(),
            asks: None,
        },
    }
}

#[test]
fn an_event_is_the_item_of_whom_its_route_names_in_to_or_cc_and_no_one_else() {
    let event = routed(&["K"], &["H"], "soon");
    let item = RoutedItems.item(&event, "K").expect("readable").expect("K's");
    assert_eq!(item.source_key, "irisd/card/card-01/answered@3");
    assert_eq!(item.kind, "card.answered");
    assert_eq!(item.subject, "card/card-01/answered");
    assert_eq!(item.sender, "irisd");
    assert_eq!(item.urgency, pb::CursorUrgency::Soon as i32);
    assert!(RoutedItems.item(&event, "H").expect("readable").is_some(), "cc'd is told too");
    assert_eq!(RoutedItems.item(&event, "I").expect("readable"), None, "a lane the route doesn't name");
}

#[test]
fn a_route_naming_no_one_is_no_ones_item_never_everyones() {
    let event = routed(&[], &[], "soon");
    for recipient in ["K", "I", ""] {
        assert_eq!(RoutedItems.item(&event, recipient).expect("readable"), None, "{recipient:?}");
    }
}

#[test]
fn a_routes_urgency_is_carried_and_one_it_cant_hold_is_unreadable_by_name() {
    for (said, carried) in [
        ("", pb::CursorUrgency::Unspecified),
        ("later", pb::CursorUrgency::Later),
        ("soon", pb::CursorUrgency::Soon),
        ("now", pb::CursorUrgency::Now),
    ] {
        let item = RoutedItems.item(&routed(&["K"], &[], said), "K").expect("readable").expect("K's");
        assert_eq!(item.urgency, carried as i32, "{said:?}");
    }
    let refused = RoutedItems.item(&routed(&["K"], &[], "urgent"), "K").expect_err("unreadable");
    assert!(refused.starts_with(ROUTE_URGENCY_UNKNOWN), "{refused}");
}

/// E's must rebased-it-does-not-build: a routed item tells nothing (CursorItem.told), since a route carries no words and
/// the body is content, never told. A body that reads as words is never put in `told`. Red with told taken from the
/// body.
#[test]
fn a_routed_item_tells_nothing_and_never_its_body() {
    let mut event = routed(&["K"], &[], "now");
    event.body = b"the card's content, never told".to_vec();
    let item = RoutedItems.item(&event, "K").expect("readable").expect("K's");
    assert_eq!(item.told, "", "a route says no words; the body is content");
}
