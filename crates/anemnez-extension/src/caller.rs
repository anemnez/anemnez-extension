//! Who called, decided once (D m/59168, m/59188, m/59192; ergon:P/identity-end-to-end step (i)): the one reading of a
//! call's caller, for every product and every path the identity census names (prosopon IDENTITY-CENSUS.md).
//!
//! Pure (rule 1): the host reads what the accept judged, the stamp's bytes, the token's verification, Agora's placement
//! of the peer's process and the seat, and hands each in as the fact it is. [`judge`] answers one [`Caller`], or a
//! refusal by name. It raises nothing it wasn't proven and drops nothing in silence: what it sets aside, it says
//! ([`Caller::noted`]).
//!
//! - **Via** is the peer, from the accept: the code that presented the call, or why that couldn't be read. It is never
//!   the caller a call is made for.
//! - **A name and a principal are two things** until a seat says they are one ([`Subject`]). A lane's name comes from a
//!   stamp, a placement or a claim; a principal, (iss, sub), from a verified token alone. Each carries its own proof,
//!   and neither lends it to the other.
//! - **Proof is named, never inferred**: [`Proof::Token`] over [`Proof::Vouched`] over [`Proof::Placed`] over [`Proof::Claimed`].
//! - **A vouch is the near Agora's alone** (D m/91867, m/91901): a token Agora verified and stamped is the caller's
//!   principal at [`Proof::Vouched`], in its own field ([`Subject::vouched`], E m/93161 a-vouch-sits-apart), never in
//!   [`Subject::principal`], which stays the serving host's own verification. [`judge_at`] reads it only from the stamp the peer judged [`Role::Agora`] carried,
//!   only while the token's own `exp` is ahead of the clock, and never above a token the serving host verified itself.
//!   Nothing else raises one: a carried stamp's token, a hop's and a route's never carry a principal.
//! - **A fact not read never raises and never refuses.** A fact read and found bad refuses: a token judged bad
//!   ([`TOKEN_REFUSED`]), a stamp's token malformed or past its end ([`STAMP_TOKEN_REFUSED`]), or a seat that names
//!   another ([`CALLER_DISAGREES`]).

use crate::carried::Preface;
use crate::label;
use crate::mcp::{NEAR_VERIFIED, Stamp, StampToken};
use crate::peer::{Code, NOT_JUDGED, Role};

/// The token presented was judged bad: its own refusal follows the name.
pub const TOKEN_REFUSED: &str = "caller-token-refused";
/// The token's seat is one name and the call presents another.
pub const CALLER_DISAGREES: &str = "caller-disagrees";
/// The house's presenters, by code identifier: those that make calls for others, whose stamp names a caller and whose
/// own standing a relayed call never takes (D m/59578). The one list; [`Role::Agora`] is the first of them, judged here.
pub const PRESENTERS: [&str; 1] = ["ai.anemnez.agora"];

/// A stamp from a peer that isn't a presenter: set aside, noted.
pub const STAMP_NOT_FROM_A_PRESENTER: &str = "stamp-not-from-a-presenter";
/// The peer's own claim and Agora's placement of it differ: the placement stands, noted.
pub const CLAIM_NOT_PLACED: &str = "claim-not-placed";
/// A name presented beside a principal that holds no seat: set aside, noted.
pub const NAME_NOT_SEATED: &str = "name-not-seated";
/// The peer's own claim and the lane its tree's lease names differ: the lease's name stands, at Claimed, noted.
pub const CLAIM_NOT_LEASED: &str = "claim-not-leased";
/// The near Agora's stamp carries a token that isn't its shape, or one past its own end: refused, its why following,
/// with the fix (Agora's, for a misshapen one; the caller's fresh token, for an ended one).
pub const STAMP_TOKEN_REFUSED: &str = "caller-stamp-token-refused";
/// A stamp's token whose `proof` isn't [`NEAR_VERIFIED`]: Agora didn't say it verified it, so set aside, noted.
pub const STAMP_TOKEN_NOT_VERIFIED: &str = "stamp-token-not-verified";
/// A stamp's token with no `exp` (an Agora before 4452ab3): its principal at Placed, never Vouched, noted (M m/91890).
pub const STAMP_TOKEN_WITHOUT_END: &str = "stamp-token-without-end";
/// A stamp's token judged with no clock ([`judge`], not [`judge_at`]): its end can't be read, so set aside, noted.
pub const STAMP_TOKEN_UNREAD: &str = "stamp-token-unread";
/// A token in a stamp no near Agora vouched for (a carried call's): never read, noted.
pub const STAMP_TOKEN_NOT_BELIEVED: &str = "stamp-token-not-believed";
/// The near Agora vouched for one principal and the call's own verified token proves another: the token stands, and
/// the vouched one is noted, `iss sub`.
pub const VOUCH_BESIDE_A_TOKEN: &str = "vouch-beside-a-token";
/// An agent harness in the peer's ancestry with no live lease (D m/64029, agent-tree-is-never-the-person): never a
/// person's terminal, so unplaced; its claim stays a claim, noted with the fix.
pub const AGENT_UNLEASED: &str = "agent-unleased";

/// How a name or a principal is known. Ordered: a later one is proven more.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Proof {
    /// Said by the caller's own environment or call.
    Claimed,
    /// Agora's kernel-proven placement of the calling process, with its lane's live lease.
    Placed,
    /// A token the near Agora verified and stamped on the call, not the one serving it: Agora's word, believed as far as
    /// Agora's own peer is (D m/91867). Above Placed, below Token, so a floor of Token refuses it by name.
    Vouched,
    /// A token verified, its binding included.
    Token,
}

impl Proof {
    /// The proof's one word, as a record names it (`claimed:O`, D m/64029 (1)).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Proof::Claimed => "claimed",
            Proof::Placed => "placed",
            Proof::Vouched => "vouched",
            Proof::Token => "token",
        }
    }
}

/// A lane's name: a [`label::plain_label`], never empty.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Name(String);

impl Name {
    /// The name `said`.
    ///
    /// # Errors
    /// The label rule it breaks.
    pub fn new(said: &str) -> Result<Name, label::LabelRefusal> {
        label::plain_label(said)?;
        Ok(Name(said.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The longest a principal's `sub` or `owner` may be, in bytes: prosopon-kernel's `MAX_NAME_BYTES` (N m/59198).
pub const SUB_MAX: usize = 256;

/// A principal as its token proves it: `sub` at the issuer `iss`, opaque and stable. It is (iss, sub) and nothing else
/// (N m/59198): two issuers' equal subs are two principals, and one whose owner is learned later is the same one. Made
/// from verified claims alone (the host's verification, which this crate doesn't do).
#[derive(Clone, Debug)]
pub struct Principal {
    iss: String,
    sub: String,
    owner: Option<String>,
    workload: bool,
}

impl PartialEq for Principal {
    fn eq(&self, other: &Principal) -> bool {
        (&self.iss, &self.sub) == (&other.iss, &other.sub)
    }
}

impl Eq for Principal {}

impl std::hash::Hash for Principal {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (&self.iss, &self.sub).hash(state);
    }
}

/// Why a principal's words were refused: which, and the rule it breaks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Malformed {
    pub what: &'static str,
    pub why: String,
}

impl std::fmt::Display for Malformed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "malformed: a principal's {}: {}", self.what, self.why)
    }
}

impl std::error::Error for Malformed {}

fn bounded(what: &'static str, said: String) -> Result<String, Malformed> {
    match said.len() {
        0 => Err(Malformed { what, why: "empty".to_owned() }),
        len if len > SUB_MAX => Err(Malformed { what, why: format!("{len} bytes, past {SUB_MAX}") }),
        _ => Ok(said),
    }
}

impl Principal {
    /// The principal `sub` at `iss`, the issuer's name as config and the keyset state it (a plain label, not a URL).
    ///
    /// # Errors
    /// [`Malformed`], which word and why.
    pub fn new(iss: impl Into<String>, sub: impl Into<String>) -> Result<Principal, Malformed> {
        let iss = iss.into();
        label::plain_label(&iss).map_err(|why| Malformed { what: "iss", why: why.to_string() })?;
        Ok(Principal { iss, sub: bounded("sub", sub.into())?, owner: None, workload: false })
    }

    /// The same, a workload, of `owner` when the person who answers for it is proven.
    ///
    /// # Errors
    /// [`Malformed`], for the owner.
    pub fn workload(self, owner: Option<String>) -> Result<Principal, Malformed> {
        let owner = owner.map(|owner| bounded("owner", owner)).transpose()?;
        Ok(Principal { owner, workload: true, ..self })
    }

    #[must_use]
    pub fn iss(&self) -> &str {
        &self.iss
    }

    #[must_use]
    pub fn sub(&self) -> &str {
        &self.sub
    }

    /// The accountable person's `sub` at the same issuer, when proven.
    #[must_use]
    pub fn owner(&self) -> Option<&str> {
        self.owner.as_deref()
    }

    /// Whether it is an agent's, never a person's.
    #[must_use]
    pub fn is_workload(&self) -> bool {
        self.workload
    }
}

/// Where the peer that presented the call is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum At {
    /// On this host.
    Local,
    /// On the node a carried connection's preface named, or none when aegisd sent no preface.
    Carried(Option<String>),
}

/// The code that presented the call: a local peer's own, or for a carried call its far caller's as its aegisd read it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Via {
    pub at: At,
    /// Its code identity, or why none was read. A fact, never a default: what needs one refuses an `Err`.
    pub code: Result<Code, String>,
}

/// Who a call is made for. The two vocabularies are kept apart until a seat proves them one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Subject {
    /// The lane's name, and how it is known.
    pub name: Option<(Name, Proof)>,
    /// The principal a token the serving host verified itself proved: always [`Proof::Token`], never a vouch.
    pub principal: Option<Principal>,
    /// The principal the near Agora's stamp vouches for, and how it is known: [`Proof::Vouched`], or [`Proof::Placed`]
    /// for a stamp that names no end. Kept apart from [`Subject::principal`] (E m/93161 a-vouch-sits-apart), so a
    /// reader of that one never takes a vouch for a token; [`Caller::principal_at_least`] answers either. Set only when
    /// no token stands.
    pub vouched: Option<(Principal, Proof)>,
    /// The route the call acts as, when a route stamp was believed ([`route::read_route`]): never a name.
    pub route: Option<route::Acting>,
}

impl Subject {
    /// Neither is known.
    #[must_use]
    pub fn is_nobody(&self) -> bool {
        self.name.is_none() && self.principal.is_none() && self.vouched.is_none() && self.route.is_none()
    }
}

/// One call's caller.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Caller {
    pub via: Via,
    pub on_behalf: Subject,
    /// What was set aside or not read, by name and why: for the product's audit, never an authority.
    pub noted: Vec<(&'static str, String)>,
    /// The products this call hopped through to reach here, first first, when its name came by a believed hop
    /// ([`hop::read_hop`]); empty when it came as itself. Its last is [`Caller::via`]'s code.
    pub hops: Vec<Code>,
}

impl Caller {
    /// The name this call is made for, when it is proven at least `least`.
    #[must_use]
    pub fn name_at_least(&self, least: Proof) -> Option<&Name> {
        self.on_behalf.name.as_ref().filter(|(_, proof)| *proof >= least).map(|(name, _)| name)
    }

    /// The principal this call is made for, when it is proven at least `least`: the serving host's verified one first
    /// ([`Subject::principal`], at [`Proof::Token`]), then the near Agora's vouch ([`Subject::vouched`]) at its own
    /// proof. A method that needs the serving host's own verification asks [`Proof::Token`], and a vouched principal is
    /// refused there (D m/91867 a-grant-may-ask-for-token).
    #[must_use]
    pub fn principal_at_least(&self, least: Proof) -> Option<&Principal> {
        let vouched =
            || self.on_behalf.vouched.as_ref().filter(|(_, proof)| *proof >= least).map(|(principal, _)| principal);
        self.on_behalf.principal.as_ref().or_else(vouched)
    }
}

/// What the accept judged of the connection, as [`judge`] reads it.
#[derive(Clone, Copy, Debug)]
pub struct Accept<'a> {
    pub role: Role,
    /// The peer's code identity, or why it couldn't be read.
    pub code: &'a Result<Code, String>,
    /// The preface of a [`Role::Carried`] peer that sent one.
    pub carried: Option<&'a Preface>,
}

/// The token the call presented, as its host verified it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Token {
    /// None presented.
    #[default]
    Absent,
    /// Verified: signature, audience, life and binding (the process on this host, the channel and holder on another).
    Verified(Principal),
    /// Presented and couldn't be judged: its keys unread, or an interim key source that knows none. Why.
    Unread(String),
    /// Judged bad: a signature, an expiry, an audience, a binding. Why, its own refusal's name leading.
    Refused(String),
}

/// Agora's answer for the peer's own process, asked by the host inside a bound shorter than the call's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Placement {
    /// Not asked: the peer isn't a process of this host's to place, or no Agora is here.
    #[default]
    Unasked,
    /// Asked and not answered. Why.
    Unread(String),
    /// In a session bound as this name.
    Bound(Name),
    /// In no session: a person's own terminal.
    NoSession,
    /// A Fabric instance's process, of this product.
    Instance(String),
    /// Neither: its tree reaches nothing the person started, or it is gone.
    Unplaced,
    /// Agora's LEASED (D m/63979): its tree holds this lane's live lease, matched by pid and pid version at every hop,
    /// and nothing more proven. The lane at [`Proof::Claimed`], never Placed (claimed-strength).
    Leased(Name),
    /// Agora's AGENT_UNLEASED (D m/64029): an agent harness is in its ancestry, judged by signature, and holds no live
    /// lease. Never [`Placement::NoSession`], so never a person; unplaced.
    AgentUnleased,
}

/// What the one seat mapping says of a verified principal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Seat {
    /// Not read, or no mapping here knows this issuer: no name is raised or set aside by it.
    #[default]
    Unread,
    /// It holds no seat.
    None,
    /// It is this name.
    Is(Name),
}

/// What a call presented and what its host read, handed in whole.
#[derive(Clone, Debug, Default)]
pub struct Presented<'a> {
    /// The call's stamp ([`crate::mcp::STAMP_METADATA_KEY`]), as it came: believed here for nothing.
    pub stamp: Option<&'a [u8]>,
    /// The stamp as the one place that believes one answered it (the SDK's `product::peer::caller`, from Agora's judged
    /// peer alone). Read only where the peer is judged Agora, its token by [`judge_at`] alone.
    pub vouched: Option<Stamp>,
    /// The name the peer itself says it acts as (a CLI's or a hook's environment, in the call).
    pub claim: Option<Name>,
    pub token: Token,
    pub placement: Placement,
    /// The seat of the principal that stands: the verified token's, else the one the near Agora's stamp vouches for.
    pub seat: Seat,
}

/// Why a call has no caller: refused by name.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refusal {
    /// No accept judged the connection ([`NOT_JUDGED`]).
    NotJudged,
    /// [`TOKEN_REFUSED`], and the token's own refusal.
    Token(String),
    /// [`CALLER_DISAGREES`]: the token's seat, and the name presented.
    Disagrees { seat: Name, presented: Name },
    /// [`STAMP_TOKEN_REFUSED`]: why the near Agora's stamped token was refused, and its fix.
    StampToken(String),
}

impl Refusal {
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Refusal::NotJudged => NOT_JUDGED,
            Refusal::Token(_) => TOKEN_REFUSED,
            Refusal::Disagrees { .. } => CALLER_DISAGREES,
            Refusal::StampToken(_) => STAMP_TOKEN_REFUSED,
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = self.name();
        match self {
            Refusal::NotJudged => f.write_str(name),
            Refusal::Token(why) | Refusal::StampToken(why) => write!(f, "{name}: {why}"),
            Refusal::Disagrees { seat, presented } => write!(
                f,
                "{name}: the token's principal is seated as {}, and the call says it is {}: call as the one your token is",
                seat.as_str(),
                presented.as_str()
            ),
        }
    }
}

impl std::error::Error for Refusal {}

/// Who made this call, for whom, and how each is known. `accept` is `None` for a connection no accept judged. With no
/// clock, a stamp's token is never read ([`STAMP_TOKEN_UNREAD`]): its end can't be judged, so it vouches for nothing;
/// [`judge_at`] reads it.
///
/// # Errors
/// [`Refusal`], by name.
pub fn judge(accept: Option<Accept<'_>>, presented: Presented<'_>) -> Result<Caller, Refusal> {
    judged(accept, presented, None)
}

/// [`judge`], on the host's clock: `now` is unix seconds, as a token's `exp` says them. The near Agora's stamped token
/// is read here: the caller's principal at [`Proof::Vouched`] while `now` is before its `exp`, at [`Proof::Placed`]
/// when it names no end, refused [`STAMP_TOKEN_REFUSED`] past it or misshapen, and set aside when Agora doesn't say it
/// verified it. A token the serving host verified itself stands over it.
///
/// # Errors
/// [`Refusal`], by name.
pub fn judge_at(accept: Option<Accept<'_>>, presented: Presented<'_>, now: i64) -> Result<Caller, Refusal> {
    judged(accept, presented, Some(now))
}

fn judged(accept: Option<Accept<'_>>, presented: Presented<'_>, now: Option<i64>) -> Result<Caller, Refusal> {
    let Some(accept) = accept else { return Err(Refusal::NotJudged) };
    let Presented { stamp, vouched, claim, token, placement, seat } = presented;
    let mut noted = Vec::new();
    let via = via(&accept);
    // Who presented the call decides what its stamp is worth, before the token is read.
    let name = match accept.role {
        Role::Agora => vouched.as_ref().and_then(stamped),
        // The near Agora's proof doesn't cross a host: a carried stamp is a claim, whatever it says.
        Role::Carried => stamp
            .and_then(|bytes| Stamp::from_metadata(bytes).claimed_lane().and_then(|lane| Name::new(lane).ok()))
            .map(|name| (name, Proof::Claimed)),
        Role::Fabricd | Role::Other | Role::HouseReader => {
            if stamp.is_some() {
                noted.push((STAMP_NOT_FROM_A_PRESENTER, "only a presenter's stamp names a caller".to_owned()));
            }
            own(claim, placement, &mut noted)
        }
    };
    // The near Agora's word for a token it verified, from its stamp alone: refused only once the call's own token isn't.
    let vouch = match accept.role {
        Role::Agora => match vouched.as_ref().and_then(|stamp| stamp.token.as_ref()) {
            Some(said) => vouch(said, now, &mut noted),
            None => Ok(None),
        },
        Role::Carried => {
            if stamp.is_some_and(|bytes| Stamp::from_metadata(bytes).carries_token()) {
                let why = "a carried stamp is a claim, and its token is never read".to_owned();
                noted.push((STAMP_TOKEN_NOT_BELIEVED, why));
            }
            Ok(None)
        }
        // Set aside whole above (STAMP_NOT_FROM_A_PRESENTER).
        Role::Fabricd | Role::Other | Role::HouseReader => Ok(None),
    };
    // The serving host's own verification stands over Agora's word; a different vouched principal is noted.
    let (principal, vouched, seat) = match token {
        Token::Refused(why) => return Err(Refusal::Token(why)),
        Token::Verified(principal) => {
            if let Some((vouched, _)) = vouch?.filter(|(vouched, _)| *vouched != principal) {
                noted.push((VOUCH_BESIDE_A_TOKEN, format!("{} {}", vouched.iss, vouched.sub)));
            }
            (Some(principal), None, seat)
        }
        Token::Unread(why) => {
            noted.push(("caller-token-unread", why));
            stands(vouch?, seat)
        }
        Token::Absent => stands(vouch?, seat),
    };
    // The seat's name is proven as the principal that stands is: a token's, else the vouch's own proof.
    let proven = vouched.as_ref().filter(|_| principal.is_none()).map_or(Proof::Token, |(_, proof)| *proof);
    let name = match (seat, name) {
        (Seat::Is(seat), Some((presented, _))) if seat != presented => {
            return Err(Refusal::Disagrees { seat, presented });
        }
        (Seat::Is(seat), _) => Some((seat, proven)),
        (Seat::None, Some((presented, _))) => {
            noted.push((NAME_NOT_SEATED, presented.0));
            None
        }
        (Seat::None, None) => None,
        (Seat::Unread, name) => name,
    };
    Ok(Caller { via, on_behalf: Subject { name, principal, vouched, route: None }, noted, hops: Vec::new() })
}

/// The vouched principal alone, never in the token's place, with its seat; with none, no seat is read.
fn stands(vouch: Option<(Principal, Proof)>, seat: Seat) -> (Option<Principal>, Option<(Principal, Proof)>, Seat) {
    match vouch {
        Some(vouched) => (None, Some(vouched), seat),
        None => (None, None, Seat::Unread),
    }
}

/// The principal the near Agora's stamp vouches for, as `now` reads its end: `Ok(None)` when it is set aside (noted),
/// [`Refusal::StampToken`] when it is misshapen or ended. Its words are judged by [`Principal::new`] alone.
fn vouch(
    said: &Result<StampToken, String>,
    now: Option<i64>,
    noted: &mut Vec<(&'static str, String)>,
) -> Result<Option<(Principal, Proof)>, Refusal> {
    let Some(now) = now else {
        noted.push((
            STAMP_TOKEN_UNREAD,
            "judged with no clock, so its end can't be read: the host calls judge_at".into(),
        ));
        return Ok(None);
    };
    let fix = "the stamp is Agora's, so its fix is Agora's; meanwhile call without a token, at your claim";
    let token = said.as_ref().map_err(|why| Refusal::StampToken(format!("malformed: the token {why}; {fix}")))?;
    if token.proof != NEAR_VERIFIED {
        noted.push((STAMP_TOKEN_NOT_VERIFIED, format!("its proof says {:?}, not {NEAR_VERIFIED:?}", token.proof)));
        return Ok(None);
    }
    let principal = Principal::new(token.iss.clone(), token.sub.clone())
        .map_err(|malformed| Refusal::StampToken(format!("{malformed}; {fix}")))?;
    let proof = match token.exp {
        Some(exp) if now >= exp => {
            return Err(Refusal::StampToken(format!(
                "the token ended at {exp}, and it is {now}: present a fresh token to Agora (relaunch the session from \
                 its card), or call without one at your claim"
            )));
        }
        Some(_) => Proof::Vouched,
        None => {
            noted.push((STAMP_TOKEN_WITHOUT_END, "it names no exp, so it is read at placed, never vouched".into()));
            Proof::Placed
        }
    };
    Ok(Some((principal, proof)))
}

fn via(accept: &Accept<'_>) -> Via {
    if accept.role != Role::Carried {
        return Via { at: At::Local, code: accept.code.clone() };
    }
    let code = match accept.carried.map(|preface| preface.code.as_ref()) {
        Some(Some(code)) => Ok(Code { identifier: code.identifier.clone(), team: code.team.clone() }),
        Some(None) => Err("its aegisd's preface names no code identity".to_owned()),
        None => Err("its aegisd sent no preface".to_owned()),
    };
    Via { at: At::Carried(accept.carried.map(|preface| preface.node.clone())), code }
}

/// The name in Agora's own stamp: placed when its place is kernel-proven and its lane's lease is live, else a claim.
fn stamped(stamp: &Stamp) -> Option<(Name, Proof)> {
    let name = Name::new(stamp.lane.as_deref()?).ok()?;
    let held = stamp.lease.as_ref().is_some_and(|lease| !lease.lapsed);
    Some((name, if held && stamp.cwd.is_some() { Proof::Placed } else { Proof::Claimed }))
}

/// The name of a peer calling as itself: Agora's placement of its own process over what it claims.
fn own(claim: Option<Name>, placement: Placement, noted: &mut Vec<(&'static str, String)>) -> Option<(Name, Proof)> {
    let claimed = |claim: Option<Name>| claim.map(|name| (name, Proof::Claimed));
    match placement {
        Placement::Bound(name) => {
            if let Some(claim) = claim.filter(|claim| *claim != name) {
                noted.push((CLAIM_NOT_PLACED, claim.0));
            }
            Some((name, Proof::Placed))
        }
        // Positively no agent's: an agent's name claimed here is set aside.
        Placement::NoSession | Placement::Instance(_) => {
            if let Some(claim) = claim {
                noted.push((CLAIM_NOT_PLACED, claim.0));
            }
            None
        }
        Placement::Unread(why) => {
            noted.push(("caller-placement-unread", why));
            claimed(claim)
        }
        // A lease names the lane at Claimed, over a claim that names another (D m/63979 claimed-strength).
        Placement::Leased(name) => {
            if let Some(claim) = claim.filter(|claim| *claim != name) {
                noted.push((CLAIM_NOT_LEASED, claim.0));
            }
            Some((name, Proof::Claimed))
        }
        Placement::AgentUnleased => {
            noted.push((
                AGENT_UNLEASED,
                "an agent harness with no live lease: relaunch it from its card, or take its lane's lease".to_owned(),
            ));
            claimed(claim)
        }
        Placement::Unasked | Placement::Unplaced => claimed(claim),
    }
}

/// The SDK's named policies over a judged [`Caller`] (D m/64029 (1)): one rule each, so a policy means the same in
/// every product. A product opts in by name, per method, and E's census lists each opt-in.
pub mod policy {
    use super::{Caller, Name, Proof};

    /// A write outside the caller's own scope that its proof doesn't reach: the method needs a placed caller.
    pub const NEEDS_PLACED: &str = "needs-placed";

    /// A write admitted into its caller's own scope, with the proof it came with: recorded as `<proof>:<name>`
    /// (`claimed:O`), so the record says how little it was proven.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Own<'a> {
        pub name: &'a Name,
        pub proof: Proof,
    }

    impl std::fmt::Display for Own<'_> {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "{}:{}", self.proof.as_str(), self.name.as_str())
        }
    }

    /// Not the caller's own scope, or no name at all: this policy admits nothing, and the method's own least proof
    /// decides. Said [`NEEDS_PLACED`] when the method refuses on it.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct NotOwn {
        pub caller: Option<(Name, Proof)>,
        pub scope: Name,
    }

    impl NotOwn {
        #[must_use]
        pub fn name(&self) -> &'static str {
            NEEDS_PLACED
        }
    }

    impl std::fmt::Display for NotOwn {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            let scope = self.scope.as_str();
            match &self.caller {
                Some((name, proof)) => write!(
                    f,
                    "{NEEDS_PLACED}: {scope}'s scope, and the call is {}:{}, which writes only its own: call from a \
                     session placed as {scope}",
                    proof.as_str(),
                    name.as_str()
                ),
                None => {
                    write!(f, "{NEEDS_PLACED}: {scope}'s scope, and the call names nobody: call from {scope}'s session")
                }
            }
        }
    }

    impl std::error::Error for NotOwn {}

    /// `own_scope_admits_claimed` (D m/64029 (1)): a write whose target is the caller's own scope (its book, its
    /// cursor, its card), named `scope`, admits the caller's name at any proof, [`Proof::Claimed`] included. Any other
    /// target, or a call that names nobody, is [`NotOwn`]: this rule never admits a write into another's scope.
    ///
    /// # Errors
    /// [`NotOwn`], when the scope isn't the caller's own.
    pub fn own_scope_admits_claimed<'a>(caller: &'a Caller, scope: &Name) -> Result<Own<'a>, NotOwn> {
        match &caller.on_behalf.name {
            Some((name, proof)) if name == scope => Ok(Own { name, proof: *proof }),
            other => Err(NotOwn { caller: other.clone(), scope: scope.clone() }),
        }
    }
}

#[path = "caller_route.rs"]
pub mod route;

#[path = "caller_hop.rs"]
pub mod hop;

#[cfg(test)]
#[path = "caller_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "caller_route_tests.rs"]
mod route_tests;

#[cfg(test)]
#[path = "caller_hop_tests.rs"]
mod hop_tests;
