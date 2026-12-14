//! A hop (D m/83072; ergon:M/caller-hop): what a served call forwards, believed only from a house product's instance,
//! never above Placed, never a token, bounded, and refused by name where a token or a person's card is needed.

use super::hop::{
    HOP_BESIDE_A_NAME, HOP_LOOP, HOP_MALFORMED, HOP_NOT_BELIEVED, HOP_PRINCIPAL_NOTED, HOP_TOO_DEEP,
    HOPPED_NOT_PRESENTED, Hop, MAX_HOPS, Source, presented, read_hop,
};
use super::*;

fn code(identifier: &str) -> Code {
    Code { identifier: identifier.into(), team: "HOUSE".into() }
}

fn name(said: &str) -> Name {
    Name::new(said).expect("a plain label")
}

/// A call from a peer whose code is `peer`, calling as itself (a product's instance names nobody).
fn from(peer: &str) -> Caller {
    let code = Ok(code(peer));
    judge(Some(Accept { role: Role::Other, code: &code, carried: None }), Presented::default()).expect("a caller")
}

/// What lane G's call, placed, forwards from the first product, with `chain` already passed.
fn hop(proof: Proof, chain: &[&str]) -> Vec<u8> {
    Hop { name: name("G"), proof, principal: None, chain: chain.iter().map(|c| code(c)).collect() }.to_metadata()
}

fn noted(caller: &Caller, what: &str) -> bool {
    caller.noted.iter().any(|(name, _)| *name == what)
}

/// Believed from a house product: the call names G at the hop's proof, the peer stays via and joins the chain.
#[test]
fn a_hop_from_a_house_product_names_its_caller_and_keeps_the_peer_as_via() {
    let mut caller = from("ai.anemnez.ergond");
    read_hop(&mut caller, Some(&hop(Proof::Placed, &[])), &Source::HouseProduct, None);
    assert_eq!(caller.on_behalf.name, Some((name("G"), Proof::Placed)));
    assert_eq!(caller.via.code, Ok(code("ai.anemnez.ergond")), "the peer is still who presented it");
    assert_eq!(caller.hops, [code("ai.anemnez.ergond")]);
    assert_eq!(caller.name_at_least(Proof::Placed), Some(&name("G")));
    assert_eq!(caller.name_at_least(Proof::Token), None, "never a token's strength");
    assert!(caller.noted.is_empty(), "{:?}", caller.noted);

    let mut claimed = from("ai.anemnez.ergond");
    read_hop(&mut claimed, Some(&hop(Proof::Claimed, &[])), &Source::HouseProduct, None);
    assert_eq!(claimed.on_behalf.name, Some((name("G"), Proof::Claimed)), "claimed stays claimed");
}

/// must hop-house-only: from anything but a house product's instance (another team, a CLI, a code unread), the hop is
/// set aside and noted, and the call stays the peer's own.
#[test]
fn a_hop_from_anything_but_a_house_product_is_set_aside() {
    let mut cli = from("ai.anemnez.ergon");
    read_hop(&mut cli, Some(&hop(Proof::Placed, &[])), &Source::Other("a CLI, not a product's instance".into()), None);
    assert_eq!(cli.on_behalf.name, None);
    assert!(cli.hops.is_empty());
    assert!(noted(&cli, HOP_NOT_BELIEVED));

    let unread = Err("no audit token".to_owned());
    let mut unread =
        judge(Some(Accept { role: Role::Other, code: &unread, carried: None }), Presented::default()).expect("one");
    read_hop(&mut unread, Some(&hop(Proof::Placed, &[])), &Source::HouseProduct, None);
    assert_eq!(unread.on_behalf.name, None, "a code unread believes nothing");
    assert!(noted(&unread, HOP_NOT_BELIEVED));
}

/// must hop-placed-cap: a hop never says more than Placed, whatever its bytes or its caller's proof; a token's
/// principal is noted, never carried.
#[test]
fn a_hop_is_never_above_placed_and_its_principal_is_only_noted() {
    let principal = Principal::new("prosopon", "s-1").expect("a principal");
    let mut served = from("ai.anemnez.agora");
    served.on_behalf =
        Subject { name: Some((name("G"), Proof::Token)), principal: Some(principal), vouched: None, route: None };
    let forwarded = Hop::of(&served).expect("it names G");
    assert_eq!(forwarded.proof, Proof::Placed, "a token's strength is held to placed");
    assert_eq!(forwarded.principal.as_deref(), Some("prosopon s-1"));

    let mut caller = from("ai.anemnez.ergond");
    read_hop(&mut caller, Some(&forwarded.to_metadata()), &Source::HouseProduct, None);
    assert_eq!(caller.on_behalf.name, Some((name("G"), Proof::Placed)));
    assert_eq!(caller.on_behalf.principal, None, "never carried");
    assert!(noted(&caller, HOP_PRINCIPAL_NOTED));

    let token = br#"{"name":"G","proof":"token","chain":[]}"#;
    let mut raised = from("ai.anemnez.ergond");
    read_hop(&mut raised, Some(token), &Source::HouseProduct, None);
    assert_eq!(raised.on_behalf.name, None, "a token's strength on the wire is malformed");
    assert!(noted(&raised, HOP_MALFORMED));
}

/// D m/91867 readers-first: a hop from a newer sender saying `vouched`, or a word this reader doesn't know, is believed
/// at Placed, the most a hop's name carries, never refused; `claimed` stays claimed and `token` stays malformed. Red
/// with the reader closed (an unknown word refused), or with an unknown word read above Placed.
#[test]
fn a_hop_saying_a_newer_proof_is_read_at_placed_never_refused() {
    for word in ["vouched", "witnessed"] {
        let newer = format!(r#"{{"name":"G","proof":"{word}","chain":[]}}"#);
        let mut caller = from("ai.anemnez.ergond");
        read_hop(&mut caller, Some(newer.as_bytes()), &Source::HouseProduct, None);
        assert_eq!(caller.on_behalf.name, Some((name("G"), Proof::Placed)), "{word}");
        assert!(!noted(&caller, HOP_MALFORMED), "{word}");
    }
    let claimed = Hop::from_metadata(br#"{"name":"G","proof":"claimed","chain":[]}"#).map(|h| h.proof);
    assert_eq!(claimed, Ok(Proof::Claimed));
    assert!(
        Hop::from_metadata(br#"{"name":"G","proof":"token","chain":[]}"#).is_err(),
        "a token's word stays malformed"
    );
}

/// A call made for nobody (a product's own, or a route's) forwards nothing: a call it makes is its own.
#[test]
fn a_call_for_nobody_forwards_no_hop() {
    assert_eq!(Hop::of(&from("ai.anemnez.ergond")), None);
}

/// must hop-bound: past MAX_HOPS products the hop is set aside, hop-too-deep; a product met twice, hop-loop. At the
/// bound itself it is believed.
#[test]
fn a_hop_past_its_bound_or_through_a_loop_is_set_aside() {
    let three = ["ai.anemnez.a", "ai.anemnez.b", "ai.anemnez.c"];
    let mut fourth = from("ai.anemnez.d");
    read_hop(&mut fourth, Some(&hop(Proof::Placed, &three)), &Source::HouseProduct, None);
    assert_eq!(fourth.hops.len(), MAX_HOPS, "four products: at the bound, believed");
    assert_eq!(fourth.on_behalf.name, Some((name("G"), Proof::Placed)));

    let four = ["ai.anemnez.a", "ai.anemnez.b", "ai.anemnez.c", "ai.anemnez.d"];
    let mut fifth = from("ai.anemnez.e");
    read_hop(&mut fifth, Some(&hop(Proof::Placed, &four)), &Source::HouseProduct, None);
    assert_eq!(fifth.on_behalf.name, None);
    assert!(noted(&fifth, HOP_TOO_DEEP));

    let mut looped = from("ai.anemnez.a");
    read_hop(&mut looped, Some(&hop(Proof::Placed, &["ai.anemnez.a", "ai.anemnez.b"])), &Source::HouseProduct, None);
    assert_eq!(looped.on_behalf.name, None);
    assert!(noted(&looped, HOP_LOOP));

    // E m/83099 should [hop-loop-misses-the-receiver]: A to B to A is met twice at A, the receiver, not a hop later.
    // SEEN RED with the sender alone checked.
    let a = code("ai.anemnez.a");
    let mut back = from("ai.anemnez.b");
    read_hop(&mut back, Some(&hop(Proof::Placed, &["ai.anemnez.a"])), &Source::HouseProduct, Some(&a));
    assert_eq!(back.on_behalf.name, None);
    assert!(noted(&back, HOP_LOOP));
    let mut onward = from("ai.anemnez.b");
    read_hop(&mut onward, Some(&hop(Proof::Placed, &["ai.anemnez.c"])), &Source::HouseProduct, Some(&a));
    assert_eq!(onward.hops, [code("ai.anemnez.c"), code("ai.anemnez.b")], "not met twice: believed");
}

/// A hop never overrides a name the call already has: the hop is noted, and the name kept.
#[test]
fn a_hop_beside_a_name_is_set_aside() {
    let mut named = from("ai.anemnez.ergond");
    named.on_behalf.name = Some((name("O"), Proof::Placed));
    read_hop(&mut named, Some(&hop(Proof::Placed, &[])), &Source::HouseProduct, None);
    assert_eq!(named.on_behalf.name, Some((name("O"), Proof::Placed)));
    assert!(noted(&named, HOP_BESIDE_A_NAME));
}

/// must hop-never-a-persons-act: what needs a token or a person's card refuses a hopped name by name, with the products
/// it came through and its fix; a call that came as itself passes.
#[test]
fn a_hopped_name_is_refused_where_only_the_caller_itself_may_present() {
    let mut hopped = from("ai.anemnez.ergond");
    read_hop(&mut hopped, Some(&hop(Proof::Placed, &[])), &Source::HouseProduct, None);
    let refused = presented(&hopped).expect_err("hopped");
    assert_eq!(refused.name(), HOPPED_NOT_PRESENTED);
    assert_eq!(
        refused.to_string(),
        "hopped-not-presented: G reached this call through ai.anemnez.ergond, and a token or a person's card is read \
         only from the caller itself: make this call from G's own session"
    );
    assert_eq!(presented(&from("ai.anemnez.ergond")), Ok(()), "as itself");
}

/// The wire: a hop reads back as written, a chain included; an unknown field, a missing one or a bad name is
/// malformed, noted, and believes nothing.
#[test]
fn a_hop_reads_back_as_written_and_a_misshapen_one_is_malformed() {
    let written =
        Hop { name: name("G"), proof: Proof::Placed, principal: Some("iss sub".into()), chain: vec![code("x")] };
    assert_eq!(Hop::from_metadata(&written.to_metadata()), Ok(written));
    for bad in [
        &br#"{"name":"G","proof":"placed","chain":[],"extra":1}"#[..],
        br#"{"proof":"placed","chain":[]}"#,
        "{\"name\":\"G\\u0007\",\"proof\":\"placed\",\"chain\":[]}".as_bytes(),
        b"not json",
    ] {
        let mut caller = from("ai.anemnez.ergond");
        read_hop(&mut caller, Some(bad), &Source::HouseProduct, None);
        assert_eq!(caller.on_behalf.name, None, "{}", String::from_utf8_lossy(bad));
        assert!(noted(&caller, HOP_MALFORMED));
    }
}

/// D m/91901 hop cap (b): a caller the near Agora vouched for forwards its name at Placed at most and its principal only
/// to be noted; the receiver names it at Placed, holds no principal, and notes the vouched one. A vouch ends at the
/// first product that receives it.
#[test]
fn a_vouched_caller_hops_at_placed_and_its_principal_is_only_noted() {
    let agora = Ok(code("ai.anemnez.agora"));
    let token = crate::mcp::StampToken::new("swarm", "lane:G", crate::mcp::NEAR_VERIFIED, Some(1_000));
    let stamp =
        crate::mcp::Stamp::new(Some("G".into()), Some("/repo".into()), Some(crate::mcp::StampLease::new(7, false)))
            .with_token(token);
    let presented = Presented { vouched: Some(stamp), seat: Seat::Is(name("G")), ..Presented::default() };
    let vouched =
        judge_at(Some(Accept { role: Role::Agora, code: &agora, carried: None }), presented, 999).expect("a caller");
    assert_eq!(vouched.on_behalf.name, Some((name("G"), Proof::Vouched)), "vouched where it was received");
    assert_eq!(vouched.on_behalf.principal, None, "a vouch sits apart from the token's principal");

    let forwarded = Hop::of(&vouched).expect("it names G");
    assert_eq!(forwarded.proof, Proof::Placed, "never above Placed");
    assert_eq!(forwarded.principal.as_deref(), Some("swarm lane:G"), "said for noting only");
    let mut caller = from("ai.anemnez.ergond");
    read_hop(&mut caller, Some(&forwarded.to_metadata()), &Source::HouseProduct, None);
    assert_eq!(caller.on_behalf.name, Some((name("G"), Proof::Placed)));
    assert_eq!(caller.on_behalf.principal, None, "a hop carries no principal");
    assert_eq!(caller.on_behalf.vouched, None, "nor a vouch");
    assert_eq!(caller.name_at_least(Proof::Vouched), None);
    assert!(noted(&caller, HOP_PRINCIPAL_NOTED));
}
