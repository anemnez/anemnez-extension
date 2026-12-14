//! One row per path of the identity census (prosopon IDENTITY-CENSUS.md, A to O), each by value; then what no caller may
//! raise, and what is said of what was set aside.

use super::*;
use crate::carried::{CodeIdentity, Holder};
use crate::mcp::{NEAR_VERIFIED, StampLease, StampToken};

fn code(identifier: &str) -> Result<Code, String> {
    Ok(Code { identifier: identifier.into(), team: "HOUSE".into() })
}

fn name(said: &str) -> Name {
    Name::new(said).expect("a plain label")
}

fn local(role: Role, code: &Result<Code, String>) -> Option<Accept<'_>> {
    Some(Accept { role, code, carried: None })
}

fn preface(code: Option<&str>) -> Preface {
    let preface = Preface::new("node-far", vec![0x30, 0x01], Holder { unique_id: 7, boot: "1.1".into() });
    match code {
        None => preface,
        Some(identifier) => preface.with_code(CodeIdentity { team: "HOUSE".into(), identifier: identifier.into() }),
    }
}

fn said(lane: Option<&str>, cwd: Option<&str>, lease: Option<StampLease>) -> Stamp {
    Stamp::new(lane.map(str::to_owned), cwd.map(str::to_owned), lease)
}

/// A stamp's bytes, as a peer that nothing vouches for sends them.
fn stamp(lane: Option<&str>, cwd: Option<&str>, lease: Option<StampLease>) -> Vec<u8> {
    said(lane, cwd, lease).to_metadata()
}

fn live() -> Option<StampLease> {
    Some(StampLease::new(7, false))
}

fn someone() -> Principal {
    let principal = Principal::new("ybor", "0198-opaque").expect("well formed");
    principal.workload(Some("user:0198".into())).expect("well formed")
}

fn named(caller: &Caller) -> Option<(&str, Proof)> {
    caller.on_behalf.name.as_ref().map(|(name, proof)| (name.as_str(), *proof))
}

/// A, B: an MCP client through Agora. Placed when Agora's stamp has a kernel-proven place and a live lease; a claim
/// without either; nobody with no lane, or when the stamp doesn't parse. The session's own claim and placement aren't
/// the peer's (the peer is agorad), so neither is read.
#[test]
fn a_b_an_agent_through_agora_is_placed_only_by_a_proven_place_and_a_live_lease() {
    let agora = code("ai.anemnez.agora");
    let cases = [
        (Some(said(Some("M"), Some("/repo"), live())), Some(("M", Proof::Placed))),
        (Some(said(Some("M"), Some("/repo"), Some(StampLease::new(7, true)))), Some(("M", Proof::Claimed))),
        (Some(said(Some("M"), None, live())), Some(("M", Proof::Claimed))),
        (Some(said(Some("M"), Some("/repo"), None)), Some(("M", Proof::Claimed))),
        (Some(said(None, Some("/repo"), None)), None),
        (Some(Stamp::unvouched()), None),
        (None, None),
    ];
    let bytes = stamp(Some("Z"), Some("/repo"), live());
    for (vouched, want) in cases {
        let presented = Presented {
            stamp: Some(&bytes),
            vouched: vouched.clone(),
            claim: Some(name("X")),
            placement: Placement::Bound(name("Y")),
            ..Presented::default()
        };
        let caller = judge(local(Role::Agora, &agora), presented).expect("a caller");
        assert_eq!(named(&caller), want, "{vouched:?}: the bytes themselves are believed for nothing");
        assert_eq!(caller.via, Via { at: At::Local, code: agora.clone() });
    }
}

/// C, D: Agora's own tools and its own calls carry no stamp: Agora for itself, on nobody's behalf, and never confused
/// with Agora for a lane, which is stamped.
#[test]
fn c_d_agora_for_itself_is_on_nobodys_behalf() {
    let agora = code("ai.anemnez.agora");
    let caller = judge(local(Role::Agora, &agora), Presented::default()).expect("a caller");
    assert!(caller.on_behalf.is_nobody());
    assert_eq!(caller.via.code, agora);
}

/// E, F: a house CLI or a hook calls as itself. Agora's placement of its process names it, over its own claim; unasked,
/// unread or unplaced, its claim is a claim; in no session, or a Fabric instance, it is no agent, whatever it claims.
#[test]
fn e_f_a_cli_or_a_hook_is_named_by_its_placement_never_raised_by_its_claim() {
    let cli = code("ai.anemnez.ergon");
    let cases: [Case; 9] = [
        (Placement::Bound(name("M")), Some("M"), Some(("M", Proof::Placed)), &[]),
        (Placement::Bound(name("M")), None, Some(("M", Proof::Placed)), &[]),
        (Placement::Bound(name("M")), Some("K"), Some(("M", Proof::Placed)), &[CLAIM_NOT_PLACED]),
        (Placement::Unasked, Some("M"), Some(("M", Proof::Claimed)), &[]),
        (
            Placement::Unread("agora silent".into()),
            Some("M"),
            Some(("M", Proof::Claimed)),
            &["caller-placement-unread"],
        ),
        (Placement::Unplaced, Some("M"), Some(("M", Proof::Claimed)), &[]),
        (Placement::NoSession, Some("M"), None, &[CLAIM_NOT_PLACED]),
        (Placement::NoSession, None, None, &[]),
        (Placement::Instance("ergond".into()), Some("M"), None, &[CLAIM_NOT_PLACED]),
    ];
    judged_as(&cli, &cases, |_, _| {});
}

/// G, H: a launched session's near token, verified and bound to its process, proves its principal; its name only
/// through its seat. With no mapping read, the name stays at its own proof beside the principal.
#[test]
fn g_h_a_near_token_proves_the_principal_and_a_name_only_by_its_seat() {
    let cli = code("ai.anemnez.stoa");
    let cases = [
        (Seat::Unread, Some("M"), Some(("M", Proof::Placed))),
        (Seat::Is(name("M")), Some("M"), Some(("M", Proof::Token))),
        (Seat::Is(name("M")), None, Some(("M", Proof::Token))),
        (Seat::None, Some("M"), None),
        (Seat::None, None, None),
    ];
    for (seat, bound, want) in cases {
        let presented = Presented {
            token: Token::Verified(someone()),
            placement: bound.map_or(Placement::Unasked, |b| Placement::Bound(name(b))),
            seat: seat.clone(),
            ..Presented::default()
        };
        let caller = judge(local(Role::Other, &cli), presented).expect("a caller");
        assert_eq!(caller.on_behalf.principal, Some(someone()), "{seat:?}: the principal stands by itself");
        assert_eq!(named(&caller), want, "{seat:?} {bound:?}");
        let set_aside = seat == Seat::None && bound.is_some();
        assert_eq!(caller.noted.iter().any(|(n, _)| *n == NAME_NOT_SEATED), set_aside, "{seat:?} {bound:?}");
    }
}

/// I, K: across hosts. Via is the far caller's code, from the preface, never aegisd's own; a stamp is a claim whatever
/// its place and lease say; only a far token raises a carried call; a preface or a code identity missing is said.
#[test]
fn i_k_a_carried_call_is_claimed_at_most_unless_a_far_token_proves_it() {
    let aegisd = code("ai.anemnez.aegisd");
    let bytes = stamp(Some("M"), Some("/repo"), live());
    let (full, bare) = (preface(Some("ai.anemnez.ergon")), preface(None));
    for (carried, far) in [(Some(&full), true), (Some(&bare), false), (None, false)] {
        let accept = || Some(Accept { role: Role::Carried, code: &aegisd, carried });
        let presented = Presented {
            stamp: Some(&bytes),
            claim: Some(name("X")),
            placement: Placement::Bound(name("Y")),
            ..Presented::default()
        };
        let caller = judge(accept(), presented.clone()).expect("a caller");
        assert_eq!(named(&caller), Some(("M", Proof::Claimed)));
        assert_eq!(caller.via.at, At::Carried(carried.map(|p| p.node.clone())));
        assert_eq!(caller.via.code.as_ref().map(|c| c.identifier.as_str()).ok(), far.then_some("ai.anemnez.ergon"));
        let proven = Presented { token: Token::Verified(someone()), seat: Seat::Is(name("M")), ..presented };
        let caller = judge(accept(), proven).expect("a caller");
        assert_eq!(named(&caller), Some(("M", Proof::Token)));
    }
    let unstamped =
        judge(Some(Accept { role: Role::Carried, code: &aegisd, carried: Some(&full) }), Presented::default());
    assert!(unstamped.expect("a caller").on_behalf.is_nobody());
}

/// J, L, O: a product calling as itself, on this host or through Fabric's dial, is its code and nobody's; an unreadable
/// code identity is a fact with its why, never a default.
#[test]
fn j_l_o_a_product_for_itself_is_its_code_and_nobodys() {
    let unreadable = Err("its audit token cannot be read".to_owned());
    for (role, code) in [
        (Role::Other, code("ai.anemnez.ergond")),
        (Role::HouseReader, code("ai.anemnez.themisd")),
        (Role::Fabricd, code("ai.anemnez.fabricd")),
        (Role::Other, unreadable),
    ] {
        let placed = Placement::Instance("ergond".into());
        let caller =
            judge(local(role, &code), Presented { placement: placed, ..Presented::default() }).expect("a caller");
        assert!(caller.on_behalf.is_nobody(), "{role:?}");
        assert_eq!(caller.via, Via { at: At::Local, code: code.clone() });
    }
}

/// M, N: substrated isn't a presenter yet (step (iv)): a stamp it sends names no one, noted; its agent's token, once
/// minted into the vocabulary, proves the agent.
#[test]
fn m_n_substrated_names_its_agent_by_a_token_never_by_a_stamp() {
    let substrated = code("ai.anemnez.substrated");
    let bytes = stamp(Some("M"), Some("/repo"), live());
    let vouched = Some(said(Some("M"), Some("/repo"), live()));
    let stamped = Presented { stamp: Some(&bytes), vouched, ..Presented::default() };
    let caller = judge(local(Role::Other, &substrated), stamped).expect("a caller");
    assert!(caller.on_behalf.is_nobody());
    assert_eq!(caller.noted.first().map(|(n, _)| *n), Some(STAMP_NOT_FROM_A_PRESENTER));
    let token = Presented { token: Token::Verified(someone()), ..Presented::default() };
    let caller = judge(local(Role::Other, &substrated), token).expect("a caller");
    assert_eq!(caller.on_behalf.principal, Some(someone()));
}

/// A token judged bad refuses the call, whatever else it presents; one that couldn't be judged is noted and raises
/// nothing, and its seat is never read.
#[test]
fn a_refused_token_refuses_and_an_unread_one_raises_nothing() {
    let agora = code("ai.anemnez.agora");
    let vouched = || Some(said(Some("M"), Some("/repo"), live()));
    let presented = |token| Presented { vouched: vouched(), token, seat: Seat::Is(name("Z")), ..Presented::default() };
    let refused = judge(local(Role::Agora, &agora), presented(Token::Refused("bad-signature".into()))).unwrap_err();
    assert_eq!(refused.to_string(), "caller-token-refused: bad-signature");
    for (token, notes) in [(Token::Unread("unknown-key".into()), 1), (Token::Absent, 0)] {
        let caller = judge(local(Role::Agora, &agora), presented(token.clone())).expect("a caller");
        assert_eq!(named(&caller), Some(("M", Proof::Placed)), "{token:?}");
        assert_eq!(caller.on_behalf.principal, None);
        assert_eq!(caller.noted.len(), notes, "{token:?}");
    }
}

/// A token seated as one name beside a call that presents another is refused by name, whichever way the other was
/// presented; a connection no accept judged has no caller.
#[test]
fn a_seat_that_names_another_and_an_unjudged_connection_are_refused() {
    let (agora, cli) = (code("ai.anemnez.agora"), code("ai.anemnez.ergon"));
    let bytes = stamp(Some("M"), Some("/repo"), live());
    let seated = || Presented { token: Token::Verified(someone()), seat: Seat::Is(name("K")), ..Presented::default() };
    let vouched = Some(said(Some("M"), Some("/repo"), live()));
    let by_stamp = judge(local(Role::Agora, &agora), Presented { vouched, ..seated() });
    let by_place = judge(local(Role::Other, &cli), Presented { placement: Placement::Bound(name("M")), ..seated() });
    let by_claim = judge(local(Role::Other, &cli), Presented { claim: Some(name("M")), ..seated() });
    for refused in [by_stamp, by_place, by_claim] {
        let refused = refused.unwrap_err();
        assert_eq!(refused, Refusal::Disagrees { seat: name("K"), presented: name("M") });
        assert!(refused.to_string().starts_with("caller-disagrees: "), "{refused}");
    }
    assert_eq!(judge(None, Presented { stamp: Some(&bytes), ..seated() }).unwrap_err().name(), NOT_JUDGED);
}

/// The same sub at two issuers is two principals, and a name is asked for by its least proof.
#[test]
fn a_principal_is_its_issuer_and_sub_and_a_name_is_asked_by_its_least_proof() {
    let at = |iss: &str| Principal::new(iss, "7").expect("well formed");
    assert_ne!(at("ybor"), at("acme"));
    assert_eq!(at("ybor"), at("ybor").workload(Some("user:1".into())).expect("well formed"), "an owner learned later");
    for (iss, sub, what) in
        [("", "7", "iss"), ("a\nb", "7", "iss"), ("ybor", "", "sub"), ("ybor", &"s".repeat(257), "sub")]
    {
        assert_eq!(Principal::new(iss, sub).unwrap_err().what, what, "{iss:?}");
    }
    assert_eq!(at("ybor").workload(Some(String::new())).unwrap_err().what, "owner");
    assert!(Proof::Token > Proof::Placed && Proof::Placed > Proof::Claimed);
    let cli = code("ai.anemnez.ergon");
    let claimed = Presented { claim: Some(name("M")), ..Presented::default() };
    let caller = judge(local(Role::Other, &cli), claimed).expect("a caller");
    assert_eq!(caller.name_at_least(Proof::Claimed).map(Name::as_str), Some("M"));
    assert_eq!(caller.name_at_least(Proof::Placed), None);
    assert!(Name::new("").is_err() && Name::new("M\n").is_err());
}

/// Every combination, against the rules: nothing is Placed but by Agora's live stamp or placement, nothing is Token but
/// by a seat, a principal is there exactly when a token verified, and a carried name is never Placed; with no stamp
/// token, `judge_at` answers as `judge`.
#[test]
fn no_combination_raises_what_it_wasnt_proven() {
    let peer = code("ai.anemnez.x");
    let far = preface(Some("ai.anemnez.y"));
    let stamps = [None, Some(said(Some("M"), Some("/r"), live())), Some(said(Some("M"), None, None))];
    let tokens = [Token::Absent, Token::Verified(someone()), Token::Unread("u".into())];
    let placements = [
        Placement::Unasked,
        Placement::Unread("u".into()),
        Placement::Bound(name("M")),
        Placement::NoSession,
        Placement::Instance("i".into()),
        Placement::Unplaced,
        Placement::Leased(name("M")),
        Placement::AgentUnleased,
    ];
    let seats = [Seat::Unread, Seat::None, Seat::Is(name("M")), Seat::Is(name("K"))];
    let mut walked = 0;
    for role in [Role::Fabricd, Role::Agora, Role::Other, Role::Carried, Role::HouseReader] {
        for stamp in &stamps {
            for claim in [None, Some(name("M"))] {
                for token in &tokens {
                    for placement in &placements {
                        for seat in &seats {
                            walked += 1;
                            let accept = Accept { role, code: &peer, carried: (role == Role::Carried).then_some(&far) };
                            let bytes = stamp.as_ref().map(Stamp::to_metadata);
                            let presented = Presented {
                                stamp: bytes.as_deref(),
                                vouched: stamp.clone(),
                                claim: claim.clone(),
                                token: token.clone(),
                                placement: placement.clone(),
                                seat: seat.clone(),
                            };
                            let case = format!("{role:?} {presented:?}");
                            let verified = matches!(token, Token::Verified(_));
                            let judged = judge(Some(accept), presented.clone());
                            // No stamp here carries a token, so the clock changes nothing.
                            assert_eq!(judge_at(Some(accept), presented, NOW), judged, "{case}");
                            match judged {
                                Err(refused) => {
                                    assert!(verified && *seat == Seat::Is(name("K")), "{case}: {refused}");
                                }
                                Ok(caller) => {
                                    assert_eq!(caller.on_behalf.principal.is_some(), verified, "{case}");
                                    let by_stamp = role == Role::Agora && stamp.as_ref() == stamps[1].as_ref();
                                    let own = matches!(role, Role::Fabricd | Role::Other | Role::HouseReader);
                                    let by_place = own && matches!(placement, Placement::Bound(_));
                                    match named(&caller).map(|(_, proof)| proof) {
                                        Some(Proof::Token) => {
                                            assert!(verified && matches!(seat, Seat::Is(_)), "{case}")
                                        }
                                        Some(Proof::Placed) => assert!(by_stamp || by_place, "{case}"),
                                        // Only a stamp's token vouches, and none of these carries one.
                                        Some(Proof::Vouched) => panic!("{case}: vouched with no stamp token"),
                                        Some(Proof::Claimed) | None => {}
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(walked, 5 * 3 * 2 * 3 * 8 * 4);
}

/// A placement, the claim beside it, the name and proof it should judge to, and the notes it should say.
type Case = (Placement, Option<&'static str>, Option<(&'static str, Proof)>, &'static [&'static str]);

/// Judges each case as a local caller of code `cli`, in each role that reads a placement, and checks it named and
/// noted as the case says, then `also`.
fn judged_as(cli: &Result<Code, String>, cases: &[Case], also: impl Fn(&Caller, &Placement)) {
    for role in [Role::Other, Role::HouseReader] {
        for (placement, claim, want, notes) in cases.iter().cloned() {
            let presented = Presented { claim: claim.map(name), placement: placement.clone(), ..Presented::default() };
            let caller = judge(local(role, cli), presented).expect("a caller");
            assert_eq!(named(&caller), want, "{role:?} {placement:?} {claim:?}");
            assert_eq!(caller.noted.iter().map(|(n, _)| *n).collect::<Vec<_>>(), notes, "{placement:?} {claim:?}");
            also(&caller, &placement);
        }
    }
}

/// i' (D m/63979 claimed-strength, m/64029 agent-tree-is-never-the-person): Agora's LEASED names the lane at Claimed,
/// never Placed, over any other claim; an agent harness with no live lease is never a person's terminal: unplaced, its
/// claim a claim, said with the fix. A lease is still never Placed, whatever else is present.
#[test]
fn i_prime_a_leased_tree_is_claimed_and_an_unleased_agent_is_never_the_person() {
    let cli = code("ai.anemnez.ergon");
    let cases: [Case; 5] = [
        (Placement::Leased(name("M")), Some("M"), Some(("M", Proof::Claimed)), &[]),
        (Placement::Leased(name("M")), None, Some(("M", Proof::Claimed)), &[]),
        (Placement::Leased(name("M")), Some("K"), Some(("M", Proof::Claimed)), &[CLAIM_NOT_LEASED]),
        (Placement::AgentUnleased, Some("M"), Some(("M", Proof::Claimed)), &[AGENT_UNLEASED]),
        (Placement::AgentUnleased, None, None, &[AGENT_UNLEASED]),
    ];
    judged_as(&cli, &cases, |caller, placement| {
        assert!(caller.name_at_least(Proof::Placed).is_none(), "a lease is never Placed: {placement:?}");
    });
    let unleased =
        judge(local(Role::Other, &cli), Presented { placement: Placement::AgentUnleased, ..Presented::default() });
    let why = &unleased.expect("a caller").noted[0].1;
    assert!(why.contains("relaunch it from its card") && why.contains("lease"), "said with its fix: {why}");
}

/// D m/64029 (1): the own-scope rule, the SDK's one. A write into the caller's own scope admits its name at any proof,
/// Claimed included, recorded with the proof it had (`claimed:O`); into another's scope, this rule admits nothing, so
/// the method's own least proof decides, and a Claimed name there is refused needs-placed, by name.
#[test]
fn own_scope_admits_its_own_name_at_claimed_and_never_anothers() {
    use super::policy::{NEEDS_PLACED, Own, own_scope_admits_claimed};
    let cli = code("ai.anemnez.ergon");
    let as_placed = |placement: Placement, claim: Option<&str>| {
        judge(local(Role::Other, &cli), Presented { claim: claim.map(name), placement, ..Presented::default() })
            .expect("a caller")
    };
    let claimed = as_placed(Placement::Unasked, Some("O"));
    let leased = as_placed(Placement::Leased(name("O")), None);
    let placed = as_placed(Placement::Bound(name("O")), None);
    let nobody = as_placed(Placement::NoSession, None);

    let admitted = own_scope_admits_claimed(&claimed, &name("O")).expect("its own book");
    assert_eq!(admitted.to_string(), "claimed:O");
    assert_eq!(own_scope_admits_claimed(&leased, &name("O")).expect("leased").to_string(), "claimed:O");
    assert_eq!(own_scope_admits_claimed(&placed, &name("O")).expect("placed").to_string(), "placed:O");
    assert!(matches!(admitted, Own { proof: Proof::Claimed, .. }));

    let another = own_scope_admits_claimed(&claimed, &name("K")).expect_err("another's book");
    assert_eq!(another.name(), NEEDS_PLACED);
    assert!(another.to_string().contains("O") && another.to_string().contains("K"), "{another}");
    let none = own_scope_admits_claimed(&nobody, &name("O")).expect_err("no name");
    assert_eq!(none.name(), NEEDS_PLACED);
}

/// D m/91867: the ladder is Token > Vouched > Placed > Claimed, by the enum's own order, so a floor of Placed admits a
/// vouched caller and a floor of Token refuses it; each says its one word.
#[test]
fn vouched_sits_between_placed_and_token() {
    assert!(Proof::Claimed < Proof::Placed && Proof::Placed < Proof::Vouched && Proof::Vouched < Proof::Token);
    assert!(Proof::Vouched >= Proof::Placed, "meets any floor of Placed");
    assert!(Proof::Vouched < Proof::Token, "never meets a floor of Token");
    let words: Vec<&str> =
        [Proof::Claimed, Proof::Placed, Proof::Vouched, Proof::Token].iter().map(|p| p.as_str()).collect();
    assert_eq!(words, ["claimed", "placed", "vouched", "token"]);
}

/// The clock a vouch is judged on, unix seconds.
const NOW: i64 = 1_797_000_000;

/// The token Agora verified for lane I, as its stamp says it, ending `exp`.
fn near(exp: Option<i64>) -> StampToken {
    StampToken::new("swarm", "lane:I", NEAR_VERIFIED, exp)
}

/// Agora's placed stamp for lane `lane`, carrying `token`.
fn vouching(lane: &str, token: StampToken) -> Stamp {
    said(Some(lane), Some("/repo"), live()).with_token(token)
}

/// The near Agora's call carrying `vouched`, with its own `token` and the standing principal's `seat`.
fn through_agora(vouched: Stamp, token: Token, seat: Seat) -> Result<Caller, Refusal> {
    let agora = code("ai.anemnez.agora");
    let bytes = vouched.to_metadata();
    let presented = Presented { stamp: Some(&bytes), vouched: Some(vouched), token, seat, ..Presented::default() };
    judge_at(local(Role::Agora, &agora), presented, NOW)
}

/// How the principal that stands is known: the token's, at Token, else the vouch's own proof.
fn proof_of(caller: &Caller) -> Option<Proof> {
    let Subject { principal, vouched, .. } = &caller.on_behalf;
    principal.as_ref().map(|_| Proof::Token).or(vouched.as_ref().map(|(_, proof)| *proof))
}

/// D m/91867 vouched-is-a-principal: the near Agora's stamp, in the shape Agora writes it (agora near.rs `Near::stamp`,
/// 4452ab3), gives the caller its principal (iss, sub) at Vouched, and its seat's name at Vouched: a floor of Placed or
/// Vouched admits it, a floor of Token refuses it. With no seat read the name stays as stamped; with no `exp` the vouch
/// is Placed (M m/91890); with no clock it isn't read at all.
#[test]
fn vouch_a_near_agoras_stamped_token_is_the_principal_at_vouched() {
    // Agora's wire, read as itself: mcp::tests::a_stamps_token_is_read_in_agoras_shape_and_kept_as_why_when_not.
    let stamp = vouching("I", near(Some(NOW + 600)));

    let caller = through_agora(stamp.clone(), Token::Absent, Seat::Is(name("I"))).expect("a caller");
    let (principal, proof) = caller.on_behalf.vouched.clone().expect("the vouched principal");
    assert_eq!((principal.iss(), principal.sub(), principal.owner()), ("swarm", "lane:I", None));
    assert_eq!(proof, Proof::Vouched);
    assert_eq!(named(&caller), Some(("I", Proof::Vouched)), "its seat, at the vouch's strength");
    assert_eq!(caller.name_at_least(Proof::Placed), Some(&name("I")));
    assert_eq!(caller.name_at_least(Proof::Vouched), Some(&name("I")));
    assert_eq!(caller.name_at_least(Proof::Token), None, "a floor of Token refuses a vouch");
    assert_eq!(caller.principal_at_least(Proof::Vouched), Some(&principal));
    assert_eq!(caller.principal_at_least(Proof::Token), None, "a floor of Token refuses a vouched principal");
    assert!(caller.noted.is_empty(), "{:?}", caller.noted);

    let unseated = through_agora(stamp.clone(), Token::Absent, Seat::Unread).expect("a caller");
    assert_eq!(proof_of(&unseated), Some(Proof::Vouched));
    assert_eq!(named(&unseated), Some(("I", Proof::Placed)), "no seat read: the name stays as stamped");

    let endless = through_agora(vouching("I", near(None)), Token::Absent, Seat::Is(name("I"))).expect("a caller");
    assert_eq!(proof_of(&endless), Some(Proof::Placed), "no exp: placed, never vouched");
    assert_eq!(named(&endless), Some(("I", Proof::Placed)));
    assert_eq!(endless.noted.iter().map(|(n, _)| *n).collect::<Vec<_>>(), [STAMP_TOKEN_WITHOUT_END]);

    let agora = code("ai.anemnez.agora");
    let presented = Presented { vouched: Some(stamp), seat: Seat::Is(name("I")), ..Presented::default() };
    let unclocked = judge(local(Role::Agora, &agora), presented).expect("a caller");
    assert_eq!((&unclocked.on_behalf.principal, &unclocked.on_behalf.vouched), (&None, &None), "no clock, no vouch");
    assert_eq!(named(&unclocked), Some(("I", Proof::Placed)));
    assert_eq!(unclocked.noted.iter().map(|(n, _)| *n).collect::<Vec<_>>(), [STAMP_TOKEN_UNREAD]);
}

/// D m/91867 a-vouch-is-never-raised-or-passed-up: the same stamp from any peer not judged the near Agora is read for no
/// token: a product's, a CLI's or fabricd's is set aside whole, a carried one is a claim with its token noted, and the
/// raw bytes beside Agora's believed stamp are believed for nothing.
#[test]
fn vouch_only_the_near_agoras_stamp_is_read_for_a_token() {
    let stamp = vouching("I", near(Some(NOW + 600)));
    let bytes = stamp.to_metadata();
    let peer = code("ai.anemnez.agora");
    let far = preface(Some("ai.anemnez.agora"));
    for role in [Role::Other, Role::HouseReader, Role::Fabricd, Role::Carried] {
        let accept = Accept { role, code: &peer, carried: (role == Role::Carried).then_some(&far) };
        let presented = Presented {
            stamp: Some(&bytes),
            vouched: Some(stamp.clone()),
            seat: Seat::Is(name("I")),
            ..Presented::default()
        };
        let caller = judge_at(Some(accept), presented, NOW).expect("a caller");
        assert_eq!((&caller.on_behalf.principal, &caller.on_behalf.vouched), (&None, &None), "{role:?}");
        assert!(caller.name_at_least(Proof::Placed).is_none(), "{role:?}: never raised");
        let said = if role == Role::Carried { STAMP_TOKEN_NOT_BELIEVED } else { STAMP_NOT_FROM_A_PRESENTER };
        assert!(caller.noted.iter().any(|(n, _)| *n == said), "{role:?}: {:?}", caller.noted);
    }
    let unbelieved = Presented { stamp: Some(&bytes), seat: Seat::Is(name("I")), ..Presented::default() };
    let caller = judge_at(local(Role::Agora, &peer), unbelieved, NOW).expect("a caller");
    assert!(caller.on_behalf.is_nobody(), "only the stamp peer::caller believed is read");
}

/// Agora's proof word says what it verified: any word but NEAR_VERIFIED vouches for nothing, noted, and raises nothing.
#[test]
fn vouch_a_stamp_token_agora_didnt_say_it_verified_is_set_aside() {
    for word in ["token unchecked", "", "token verified"] {
        let token = StampToken::new("swarm", "lane:I", word, Some(NOW + 600));
        let caller = through_agora(vouching("I", token), Token::Absent, Seat::Is(name("I"))).expect("a caller");
        assert_eq!((&caller.on_behalf.principal, &caller.on_behalf.vouched), (&None, &None), "{word:?}");
        assert_eq!(named(&caller), Some(("I", Proof::Placed)), "{word:?}: the stamp's name, never raised");
        assert_eq!(caller.noted.iter().map(|(n, _)| *n).collect::<Vec<_>>(), [STAMP_TOKEN_NOT_VERIFIED], "{word:?}");
    }
}

/// A stamp token read and found bad refuses by name (D m/91867 a-vouch-ends-with-its-token): its words by
/// `Principal::new`'s own checks, its end against the clock, its shape as Agora writes it.
#[test]
fn vouch_a_malformed_or_ended_stamp_token_is_refused_by_name() {
    let refused = |stamp: Stamp| through_agora(stamp, Token::Absent, Seat::Unread).expect_err("refused");
    let at = |iss: &str, sub: &str, exp| vouching("I", StampToken::new(iss, sub, NEAR_VERIFIED, Some(exp)));
    for (stamp, why) in [
        (at("a\nb", "lane:I", NOW + 1), "iss"),
        (at("swarm", &"s".repeat(SUB_MAX + 1), NOW + 1), "sub"),
        (at("swarm", "", NOW + 1), "sub"),
        (at("swarm", "lane:I", NOW), "ended at"),
        (at("swarm", "lane:I", NOW - 1), "ended at"),
    ] {
        let refusal = refused(stamp);
        assert_eq!(refusal.name(), STAMP_TOKEN_REFUSED, "{why}");
        assert!(refusal.to_string().contains(why), "{refusal}");
    }
    // Not Agora's shape, as mcp's reader keeps it (its row reads each shape).
    let misshapen =
        Stamp { token: Some(Err("exp: \"soon\" is not whole seconds".into())), ..said(Some("I"), None, None) };
    let refusal = refused(misshapen);
    assert_eq!(refusal.name(), STAMP_TOKEN_REFUSED);
    assert!(refusal.to_string().contains("malformed: the token exp"), "{refusal}");
}

/// The call's own token, verified by the serving host, stands over Agora's word: Token, its seat's name at Token; a
/// different vouched principal is noted, never dropped and never refused; the same one says nothing.
#[test]
fn vouch_the_calls_own_token_stands_over_a_stamp_token() {
    let stamp = vouching("M", near(Some(NOW + 600)));
    let caller = through_agora(stamp, Token::Verified(someone()), Seat::Is(name("M"))).expect("a caller");
    assert_eq!(caller.on_behalf.principal, Some(someone()));
    assert_eq!(caller.on_behalf.vouched, None, "the token stands, the vouch is only noted");
    assert_eq!(proof_of(&caller), Some(Proof::Token));
    assert_eq!(named(&caller), Some(("M", Proof::Token)));
    assert_eq!(caller.noted, [(VOUCH_BESIDE_A_TOKEN, "swarm lane:I".to_owned())]);

    let same = Principal::new("swarm", "lane:I").expect("well formed");
    let stamp = vouching("M", near(Some(NOW + 600)));
    let caller = through_agora(stamp, Token::Verified(same.clone()), Seat::Unread).expect("a caller");
    assert_eq!(proof_of(&caller), Some(Proof::Token));
    assert_eq!(caller.on_behalf.principal, Some(same));
    assert_eq!(caller.on_behalf.vouched, None);
    assert!(caller.noted.is_empty(), "{:?}", caller.noted);
}

/// E m/93161 a-vouch-sits-apart (K m/93163): a vouch is never in `on_behalf.principal`, which every reader was compiled
/// against as the serving host's own verification, so a reader that wasn't moved sees None and fails closed.
/// `principal_at_least` is the one door that answers either: the token first, then the vouch at its own proof.
#[test]
fn vouch_sits_apart_from_the_principal_a_token_proved() {
    for token in [Token::Absent, Token::Unread("u".into())] {
        let stamp = vouching("I", near(Some(NOW + 600)));
        let caller = through_agora(stamp, token.clone(), Seat::Is(name("I"))).expect("a caller");
        let vouched = Principal::new("swarm", "lane:I").expect("well formed");
        assert_eq!(caller.on_behalf.principal, None, "{token:?}: never in the token's place");
        assert_eq!(caller.on_behalf.vouched, Some((vouched.clone(), Proof::Vouched)), "{token:?}");
        assert_eq!(caller.principal_at_least(Proof::Vouched), Some(&vouched), "{token:?}");
        assert_eq!(caller.principal_at_least(Proof::Placed), Some(&vouched), "{token:?}");
        assert_eq!(caller.principal_at_least(Proof::Token), None, "{token:?}");
        assert!(!caller.on_behalf.is_nobody(), "{token:?}");
    }
    // A stamp naming no end: its vouch at Placed, below a floor of Vouched.
    let endless = through_agora(vouching("I", near(None)), Token::Absent, Seat::Unread).expect("a caller");
    assert_eq!(endless.on_behalf.principal, None);
    assert!(endless.principal_at_least(Proof::Placed).is_some());
    assert_eq!(endless.principal_at_least(Proof::Vouched), None, "no exp: placed, never vouched");
    // The token first: it answers every floor, and no vouch stands beside it.
    let stamp = vouching("I", near(Some(NOW + 600)));
    let caller = through_agora(stamp, Token::Verified(someone()), Seat::Unread).expect("a caller");
    assert_eq!(caller.principal_at_least(Proof::Token), Some(&someone()));
    assert_eq!(caller.principal_at_least(Proof::Claimed), Some(&someone()));
}

/// With no stamp token, judge_at is today's judge, by value: a seat is never read without a principal, and nothing
/// is noted that wasn't before.
#[test]
fn vouch_no_stamp_token_is_todays_caller() {
    let agora = code("ai.anemnez.agora");
    let stamp = said(Some("M"), Some("/repo"), live());
    for (token, seat) in [(Token::Absent, Seat::Is(name("K"))), (Token::Unread("u".into()), Seat::Is(name("K")))] {
        let presented = Presented { vouched: Some(stamp.clone()), token: token.clone(), seat, ..Presented::default() };
        let caller = judge_at(local(Role::Agora, &agora), presented.clone(), NOW).expect("a caller");
        assert_eq!(named(&caller), Some(("M", Proof::Placed)), "{token:?}: no principal, so no seat read");
        assert_eq!(caller.on_behalf.principal, None);
        assert_eq!(Ok(caller), judge(local(Role::Agora, &agora), presented), "{token:?}");
    }
}
