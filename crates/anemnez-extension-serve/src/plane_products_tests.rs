//! A product caller through the plane's layer: admitted when proven and listed, and when confined (O m/67787), lent
//! the methods naming it and nothing else.

use crate::accepted::Judged;
use crate::journal::EVENTS_METHOD;
use crate::pb;
use crate::plane::ProductCallers;
use crate::plane_tests::{FUNCTIONAL, carried, carried_signed, judged, stamp, through};
use crate::serve_tests::land_descriptor_with;
use anemnez_extension::peer::CARRIED_WRITE_UNBOUND;
use anemnez_extension::peer::Role;

const DESCRIBE: &str = "/anemnez.extension.v1.Describe/Get";
const LAND: &str = "/h.v1.H/Land";
/// O m/67787 (D's `one-verb-each`): a confined product caller reaches only the methods whose allow-list names it. A
/// carried irisd lent one method can't follow the log's events or read Describe, as any other carried house caller
/// can; this host's own irisd is confined alike; and an unconfined caller is untouched. Built through the row
/// constructors a product's own row uses. Red with the confinement unread.
#[tokio::test]
async fn a_confined_product_caller_reaches_only_the_methods_naming_it() {
    let house = anemnez_trust::ANEMNEZ_TEAM;
    let send = |judged: Judged, path: &'static str| async move {
        let products = ProductCallers::of(&land_descriptor_with(pb::Effect::Write), &[(LAND, &["ai.anemnez.irisd"])])
            .expect("Land is PRODUCT")
            .confined(&["ai.anemnez.irisd"]);
        through::<()>(products, judged, path, None).await.0
    };
    let confined = |said: Option<String>| said.is_some_and(|m| m.starts_with("product-caller-confined"));
    let irisd = || Judged::carried_from("node-b", house, "ai.anemnez.irisd");

    assert_eq!(send(irisd(), LAND).await, None, "the method naming it: served");
    assert!(confined(send(irisd(), EVENTS_METHOD).await), "never the log's events");
    assert!(confined(send(irisd(), DESCRIBE).await), "nor Describe");
    let local = Judged::signed(Role::Other, house, "ai.anemnez.irisd");
    assert!(confined(send(local, EVENTS_METHOD).await), "this host's irisd alike");
    let stoad = Judged::carried_from("node-b", house, "ai.anemnez.stoad");
    assert_eq!(send(stoad, EVENTS_METHOD).await, None, "an unconfined house caller reads the events as before");
    let other_team = Judged::carried_from("node-b", "ABCDE12345", "ai.anemnez.irisd");
    let unproven = send(other_team, EVENTS_METHOD).await;
    assert!(!confined(unproven), "confinement is by a proven identity: another team's is judged by the other rules");
}

/// End to end through the layer: a proven product's carried call reaches the handler with its ProductCaller; an
/// unproven one is refused before it; a code identity never opens a method products don't call (an agent's write
/// still needs its bound token); and a direct call carries no ProductCaller (its code is the local accept's).
#[tokio::test]
async fn the_layer_admits_a_proven_product_and_hands_its_caller_to_the_service() {
    use crate::plane::{ProductCaller, ProductCallers};

    let send = |judged: Judged, path: &'static str| {
        let products = ProductCallers::of(&land_descriptor_with(pb::Effect::Write), &[(LAND, &["ai.anemnez.stoad"])])
            .expect("Land is PRODUCT");
        through::<ProductCaller>(products, judged, path, None)
    };
    let (said, seen) = send(carried_signed(anemnez_trust::ANEMNEZ_TEAM, "ai.anemnez.stoad"), LAND).await;
    assert_eq!(said, None, "served");
    assert_eq!(seen.flatten().map(|c| c.node), Some("node-b".to_owned()), "its caller, on the request");

    let (said, seen) = send(carried(Some("node-b")), LAND).await;
    assert!(said.is_some_and(|m| m.starts_with("product-caller-unproven")), "refused before the handler");
    assert!(seen.is_none(), "the handler never ran");

    let (said, seen) = send(carried_signed(anemnez_trust::ANEMNEZ_TEAM, "ai.anemnez.ergon"), LAND).await;
    assert!(said.is_some_and(|m| m.starts_with("product-caller-not-allowed")), "a house CLI, refused at the plane");
    assert!(seen.is_none());

    let (said, _) = send(carried_signed(anemnez_trust::ANEMNEZ_TEAM, "ai.anemnez.stoad"), FUNCTIONAL).await;
    assert!(said.is_some_and(|m| m.starts_with(CARRIED_WRITE_UNBOUND)), "a code identity opens only PRODUCT methods");

    // A local peer is judged as a carried one is (N m/41747 (3)): by its own accept's code identity, never a preface,
    // where the method's product named its list (LAND's names stoad).
    let (said, seen) = send(judged(Role::Other), LAND).await;
    assert!(said.is_some_and(|m| m.starts_with("product-caller-untrusted")), "another team's local peer, refused");
    assert!(seen.is_none(), "the handler never judges a caller itself");
    let (said, seen) = send(Judged::signed(Role::Other, anemnez_trust::ANEMNEZ_TEAM, "ai.anemnez.stoad"), LAND).await;
    assert_eq!(said, None, "a local proven product is served");
    assert_eq!(seen.flatten().map(|c| c.node), Some(crate::plane::LOCAL_NODE.to_owned()), "its caller, named local");
}

/// Two steps (N m/41747 (3)): a `callers = PRODUCT` method whose product has named no list keeps today's local path, so
/// no local caller in service (stoa's rooms, typhon's PRODUCT methods name none yet) is cut off when this lands. A
/// carried call to it is still refused `product-callers-unnamed`, as before. Naming the list is the step that judges the
/// local caller.
#[tokio::test]
async fn a_local_caller_to_a_method_with_no_list_keeps_todays_path() {
    use crate::plane::{ProductCaller, ProductCallers};
    let send = |judged: Judged| {
        let unnamed = ProductCallers::of(&land_descriptor_with(pb::Effect::Write), &[]).expect("Land is PRODUCT");
        through::<ProductCaller>(unnamed, judged, LAND, None)
    };
    let (said, seen) = send(judged(Role::Other)).await;
    assert_eq!((said, seen), (None, Some(None)), "a local caller, unnamed method: today's path, no ProductCaller");
    let (said, _) = send(carried_signed(anemnez_trust::ANEMNEZ_TEAM, "ai.anemnez.stoad")).await;
    assert!(said.is_some_and(|m| m.starts_with("product-callers-unnamed")), "a carried one: refused, as before");
}

/// N m/43758: Agora relays agents' calls, so a stamped call from Agora to a `callers = PRODUCT` method is an agent's,
/// never Agora's own, and is refused `product-caller-stamped` by name, even where the method's list names Agora's
/// identifier: else any agent would reach it as Agora. Agora's own call, unstamped, is judged as a product caller.
#[tokio::test]
async fn a_stamped_agora_call_is_never_agoras_own() {
    use crate::plane::{ProductCaller, ProductCallers};
    let send = |lane: Option<&str>| {
        let listed = ProductCallers::of(&land_descriptor_with(pb::Effect::Write), &[(LAND, &["ai.anemnez.agora"])])
            .expect("Land is PRODUCT");
        let agora = Judged::signed(Role::Agora, anemnez_trust::ANEMNEZ_TEAM, "ai.anemnez.agora");
        let stamped = lane.map(|lane| stamp(Some(lane)));
        async move { through::<ProductCaller>(listed, agora, LAND, stamped.as_deref()).await }
    };
    let (said, seen) = send(None).await;
    assert_eq!(said, None, "Agora's own delivery, unstamped: a product caller on the list");
    assert_eq!(seen.flatten().map(|c| c.identity.identifier), Some("ai.anemnez.agora".to_owned()));
    let (said, seen) = send(Some("K")).await;
    assert!(said.is_some_and(|m| m.starts_with("product-caller-stamped")), "an agent's call through Agora, refused");
    assert!(seen.is_none(), "never reaches the handler as Agora");
}

/// D m/59578: a presenter's relayed call is never its own, on any role. Stamped Agora is refused near and carried; its
/// own call, unstamped, is served near and carried alike, since every relayed call is marked (Agora cef3a8c; D's ruling
/// on ergon:H/cursor-face-caller-port-shape, must stamped-is-never-its-own). A product's stamp on its own call is its
/// own: themisd stamps the Import it carries to another host's leader, and is served near and far. The list naming
/// Agora never helps. Carried, an unstamped call is its own only from an Agora that says it marks every call it relays
/// (`anemnez-marks`; ergon:H/presenter-declares-marking). Red with the stamp unread, with either role skipped, with any
/// stamp refused, with carried unstamped refused even when marking is said, and with marking unread.
#[test]
fn a_presenters_relayed_call_is_never_its_own_and_a_products_stamp_is() {
    use crate::plane::product_admits;
    use anemnez_extension::peer::{PRODUCT_CALLER_NOT_ALLOWED, PRODUCT_CALLER_STAMPED, PRODUCT_CALLER_UNTRUSTED};
    let house = anemnez_trust::ANEMNEZ_TEAM;
    let listed = ["ai.anemnez.agora".to_owned(), "ai.anemnez.themisd".to_owned()];
    let judge =
        |judged: &Judged, stamped| product_admits(judged, stamped, Some(&listed)).map(|c| c.identity.identifier);
    let agora = "ai.anemnez.agora";
    for role in [Role::Agora, Role::Other] {
        let near = Judged::signed(role, house, agora);
        assert_eq!(judge(&near, true), Err(PRODUCT_CALLER_STAMPED), "{role:?}: relayed");
        assert_eq!(judge(&near, false), Ok(agora.to_owned()), "{role:?}: its own");
    }
    let far = carried_signed(house, agora);
    assert_eq!(judge(&far, true), Err(PRODUCT_CALLER_STAMPED), "carried, relayed");
    let marks = |stamped| crate::plane::Said { stamped, marks: true };
    let judge_said = |judged: &Judged, said| product_admits(judged, said, Some(&listed)).map(|c| c.identity.identifier);
    assert_eq!(judge_said(&far, marks(false)), Ok(agora.to_owned()), "carried, its own: it says it marks every relay");
    assert_eq!(judge_said(&far, marks(true)), Err(PRODUCT_CALLER_STAMPED), "carried, relayed, marking or not");
    // ergon:H/presenter-declares-marking (J's should m/87806): an Agora that doesn't say it marks (an older one, pinned
    // or rolled back on the far host, relays a laneless agent unstamped) is never taken at its unstamped word, carried.
    assert_eq!(judge(&far, false), Err(PRODUCT_CALLER_STAMPED), "carried, unstamped, marking unsaid: maybe relayed");
    let near = Judged::signed(Role::Agora, house, agora);
    assert_eq!(judge(&near, false), Ok(agora.to_owned()), "near, unstamped: its own as before, marking unsaid");
    let themisd = "ai.anemnez.themisd";
    for stamped in [true, false] {
        assert_eq!(judge(&carried_signed(house, themisd), stamped), Ok(themisd.to_owned()), "its own name, carried");
        assert_eq!(judge(&Judged::signed(Role::Other, house, themisd), stamped), Ok(themisd.to_owned()), "and near");
    }
    assert_eq!(judge(&carried_signed("ABCDE12345", agora), true), Err(PRODUCT_CALLER_UNTRUSTED), "proven first");
    assert_eq!(judge(&carried_signed(house, "ai.anemnez.x"), true), Err(PRODUCT_CALLER_NOT_ALLOWED), "not a presenter");
}
