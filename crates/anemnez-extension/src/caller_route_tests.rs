//! A route's call (D m/61800, m/62242): believed only from the target product itself, local or carried by the origin's
//! code, never the carrier's; judged as the route's, with no name; never raised past what was stamped.

use super::route::{Cause, ROUTE_STAMP_MALFORMED, ROUTE_STAMP_NOT_BELIEVED, RouteStamp, read_route};
use super::*;
use crate::carried::{CodeIdentity, Holder};

fn code(identifier: &str) -> Code {
    Code { identifier: identifier.into(), team: "HOUSE".into() }
}

fn name(said: &str) -> Name {
    Name::new(said).expect("a plain label")
}

fn stamp(proof: Proof) -> Vec<u8> {
    let cause = Cause::new("ergon:item/7#12", "item/7", 12);
    RouteStamp::new("themis-follows", 3, name("G"), proof, cause).to_metadata()
}

/// A product's own call, as the kernel judges it, from a peer whose code is `peer`.
fn local(peer: &Result<Code, String>) -> Caller {
    judge(Some(Accept { role: Role::Other, code: peer, carried: None }), Presented::default()).expect("a caller")
}

/// A carried call: its origin's code as the far aegisd's preface named it, over whatever carried it.
fn carried(origin: &str, carrier: &Result<Code, String>) -> Caller {
    let holder = Holder { unique_id: 7, boot: "1.1".into() };
    let preface = Preface::new("node-far", vec![0x30, 0x01], holder)
        .with_code(CodeIdentity { team: "HOUSE".into(), identifier: origin.into() });
    let accept = Accept { role: Role::Carried, code: carrier, carried: Some(&preface) };
    judge(Some(accept), Presented::default()).expect("a caller")
}

fn noted(caller: &Caller, what: &str) -> bool {
    caller.noted.iter().any(|(name, _)| *name == what)
}

/// The route's, never its publisher's: believed from the product itself, it is Acting with the stamp's route, version,
/// publisher and cause, and the caller's name stays none, so nothing granting by name grants it anything.
#[test]
fn a_route_stamp_from_the_product_itself_is_the_routes_and_names_nobody() {
    let themis = code("ai.anemnez.themisd");
    let mut caller = local(&Ok(themis.clone()));
    read_route(&mut caller, Some(&stamp(Proof::Placed)), Some(&themis));
    let acting = caller.route().expect("believed");
    assert_eq!((acting.route.as_str(), acting.version, acting.publisher.as_str()), ("themis-follows", 3, "G"));
    assert_eq!((acting.proof, acting.cause.offset), (Proof::Placed, 12));
    assert_eq!(caller.on_behalf.name, None, "never the publisher's name");
    assert_eq!(caller.name_at_least(Proof::Claimed), None, "a grant by name grants a route nothing");
}

/// D m/62242: a themis-signed route stamp on a call to nomos is not believed. A route calls only its own product.
#[test]
fn a_route_stamp_from_another_product_is_set_aside_and_noted() {
    let mut caller = local(&Ok(code("ai.anemnez.themisd")));
    read_route(&mut caller, Some(&stamp(Proof::Placed)), Some(&code("ai.anemnez.nomosd")));
    assert_eq!(caller.route(), None);
    assert!(noted(&caller, ROUTE_STAMP_NOT_BELIEVED), "{:?}", caller.noted);
    let mut unknown = local(&Ok(code("ai.anemnez.themisd")));
    read_route(&mut unknown, Some(&stamp(Proof::Placed)), None);
    assert_eq!(unknown.route(), None, "this product's own code unknown: nothing believed");
    let mut unread = local(&Err("no signature".into()));
    read_route(&mut unread, Some(&stamp(Proof::Placed)), Some(&code("ai.anemnez.themisd")));
    assert_eq!(unread.route(), None, "the peer's code unread: nothing believed");
}

/// D m/62242: carried, the origin's code is compared (the far aegisd's preface), never the carrier hop's. A carried
/// stamp from another product isn't believed though its carrier is the target's own signature; one from the target
/// itself is, whatever carried it.
#[test]
fn carried_the_origins_code_is_compared_never_the_carriers() {
    let themis = code("ai.anemnez.themisd");
    let mut theirs = carried("ai.anemnez.nomosd", &Ok(themis.clone()));
    read_route(&mut theirs, Some(&stamp(Proof::Placed)), Some(&themis));
    assert_eq!(theirs.route(), None, "the carrier is themis, the origin isn't");
    let mut ours = carried("ai.anemnez.themisd", &Ok(code("ai.anemnez.aegisd")));
    read_route(&mut ours, Some(&stamp(Proof::Placed)), Some(&themis));
    assert!(ours.route().is_some(), "the origin is themis, whatever carried it");
}

/// Never raised: a stamp says at most placed. One built from a token's strength is stamped placed, and a stamp that
/// says `token` on the wire is malformed, set aside.
#[test]
fn a_route_stamps_proof_never_rises_past_placed() {
    let themis = code("ai.anemnez.themisd");
    let mut caller = local(&Ok(themis.clone()));
    read_route(&mut caller, Some(&stamp(Proof::Token)), Some(&themis));
    assert_eq!(caller.route().map(|a| a.proof), Some(Proof::Placed));
    let forged = String::from_utf8(stamp(Proof::Placed)).expect("json").replace("\"placed\"", "\"token\"");
    let mut caller = local(&Ok(themis.clone()));
    read_route(&mut caller, Some(forged.as_bytes()), Some(&themis));
    assert_eq!(caller.route(), None);
    assert!(noted(&caller, ROUTE_STAMP_MALFORMED), "{:?}", caller.noted);
}

#[test]
fn no_route_stamp_reads_as_no_route_and_notes_nothing() {
    let themis = code("ai.anemnez.themisd");
    let mut caller = local(&Ok(themis.clone()));
    read_route(&mut caller, None, Some(&themis));
    assert_eq!((caller.route(), caller.noted.len()), (None, 0));
}

/// A stamp round-trips by value.
#[test]
fn a_route_stamp_reads_back_as_written() {
    let written = RouteStamp::new("r", 1, name("G"), Proof::Claimed, Cause::new("p:s#1", "s", 1));
    assert_eq!(RouteStamp::from_metadata(&written.to_metadata()), Ok(written));
    assert!(RouteStamp::from_metadata(b"{\"route\":\"\"}").is_err());
}

/// ergon:M/route-stamp-hops: a stamp's hops are written only when set, read back as written, believed with the rest,
/// and a stamp written before them (no hops) still reads, as `None`. Rule 8's first step: readers take the field
/// before any router writes it.
#[test]
fn a_stamps_hops_are_read_with_the_rest_and_an_older_stamp_still_reads() {
    let cause = Cause::new("ergon:item/7#12", "item/7", 12);
    let plain = RouteStamp::new("themis-follows", 3, name("G"), Proof::Placed, cause);
    assert!(!String::from_utf8_lossy(&plain.to_metadata()).contains("hops"), "unset, never written");
    let hopped = plain.clone().with_hops(4);
    assert_eq!(RouteStamp::from_metadata(&hopped.to_metadata()).map(|s| s.hops), Ok(Some(4)));
    let older = br#"{"route":"r","version":1,"publisher":"G","proof":"placed","cause":{"address":"p:s#1","subject":"s","offset":1}}"#;
    assert_eq!(RouteStamp::from_metadata(older).map(|s| s.hops), Ok(None), "a stamp from before hops still reads");
    let themis = code("ai.anemnez.themisd");
    let mut caller = local(&Ok(themis.clone()));
    read_route(&mut caller, Some(&hopped.to_metadata()), Some(&themis));
    assert_eq!(caller.route().map(|a| a.hops), Some(Some(4)), "believed with the rest");
}

/// D m/91867 readers-first: a route stamp from a newer publisher saying `vouched`, or a word this reader doesn't know,
/// reads at Placed, never refused; `token` stays malformed. Red with the reader closed.
#[test]
fn a_route_stamp_saying_a_newer_proof_reads_at_placed() {
    let at = |word: &str| {
        let stamp = format!(
            r#"{{"route":"r","version":1,"publisher":"G","proof":"{word}","cause":{{"address":"p:s#1","subject":"s","offset":1}}}}"#
        );
        RouteStamp::from_metadata(stamp.as_bytes()).map(|s| s.proof)
    };
    assert_eq!(at("vouched"), Ok(Proof::Placed));
    assert_eq!(at("witnessed"), Ok(Proof::Placed));
    assert_eq!(at("claimed"), Ok(Proof::Claimed));
    assert!(at("token").is_err(), "a token's word stays malformed");
}

/// D m/91901: a route stamp's publisher, proven at Vouched where the route was published, is stamped at Placed, and a
/// believed route stamp sets no principal and no name.
#[test]
fn a_route_stamp_never_carries_a_vouch() {
    let cause = Cause::new("ergon:item/7#12", "item/7", 12);
    let vouched = RouteStamp::new("themis-follows", 3, name("G"), Proof::Vouched, cause);
    assert_eq!(vouched.proof, Proof::Placed);
    assert_eq!(RouteStamp::from_metadata(&vouched.to_metadata()).map(|s| s.proof), Ok(Proof::Placed));
    let themis = code("ai.anemnez.themisd");
    let mut caller = local(&Ok(themis.clone()));
    read_route(&mut caller, Some(&vouched.to_metadata()), Some(&themis));
    assert_eq!(caller.route().map(|a| a.proof), Some(Proof::Placed));
    assert_eq!((caller.on_behalf.name.clone(), caller.on_behalf.principal.clone()), (None, None));
    assert_eq!(caller.on_behalf.vouched, None);
}
