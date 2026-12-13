//! The API plane's per-call rules from the peer its accept judged (CONTRACT.md §8, §8.1), applied once, below
//! every service, by [`ApiPlaneLayer`]. They read the [`Role`] that `product::planes` decided at accept and
//! never judge identity again:
//!
//! - a call on a connection that wasn't judged at accept is refused, `connection not judged at accept`, never
//!   served as an ordinary caller (D m/13648);
//! - fabricd's peer gets `Describe` only, and any other call is refused `fabricd-reads-describe-only`;
//! - a call that carries a caller's stamp from any peer but Agora is refused `stamp-not-from-agora`;
//! - a carried call (Aegis's peer) reaches a method only when its descriptor says `read`, or one of the contract's
//!   own Describe or Health, else it is refused `carried-write-unbound` ([`carried_admits`]; K m/23155). The log's
//!   Events/Watch is a read, bounded by progress, and its Events/Call is admitted by its request's kind, as
//!   hydramq-events' own reader names it: read, latest and extent reach, and anything else, a kind it can't name or bytes
//!   it can't read included, is `carried-write-unbound`, fail closed ([`carried_call_admits`]; E m/38974, narrowing
//!   E m/23165's "refused whole");
//! - a carried call whose principal the SDK's carried verify bound ([`CarriedBound`] on the request, K m/29120) reaches
//!   a method its product says it decides bound callers on itself ([`BoundDecided`], E m/36065), read, write or act,
//!   before the claimed path and with no claim made of its stamp ([`bound_admits`]); any other method as an unbound
//!   one, and never on another role;
//! - a house reader ([`Role::HouseReader`]: house-signed, admitted by the SDK only when the product's policy refused it,
//!   D m/40623) reaches the contract's faces alone, Describe, Health, the log's Watch and Events, and its Call by a
//!   read's kind ([`house_reads`], [`carried_call_admits`]); anything else is `house-reads-faces-only`;
//! - a carried call to a write its product lists for claimed lanes ([`ClaimedWrites`], D m/28960) is admitted with
//!   its stamp's lane as a claim, [`Claimed`] `{ lane, via }` on the request, when aegisd said the node it came from
//!   and the stamp names one of the product's lanes, by its own predicate ([`carried_claim`]); else `carried-no-preface` or
//!   `carried-claim-not-a-lane`.
//!
//! - a carried call to a method whose descriptor says `callers = PRODUCT` ([`ProductCallers`], D m/32662) is admitted
//!   only when aegisd's preface carries the far caller's code identity, its team the house's (anemnez-trust's anchor),
//!   and its identifier on the method's allow-list, which the product names (D m/32983: the house's CLIs are team-signed
//!   too, so the team alone never admits). [`ProductCaller`] `{ node, identity }` rides the request for the handler's
//!   own further narrowing (for a replica stream, the assignment). An absent identity is `product-caller-unproven`, one
//!   meaning whatever the cause; another team is `product-caller-untrusted`; an identifier not listed is
//!   `product-caller-not-allowed`; and a method its product named no callers for is `product-callers-unnamed`, failing
//!   closed ([`product_admits`]). A carried agent write still needs its bound token: a code identity never opens a
//!   method that isn't `callers = PRODUCT`.
//!
//! - a call to a method of a product that answers per caller ([`ApiPlaneLayer::visible`]) is admitted, past every rule
//!   above, by the kernel's `visible::judge`, the one function its Describe shows by (`shown-is-the-admission`): from
//!   the caller's party ([`crate::per_caller::party`]: a product admitted by its method's allow-list, an agent carried
//!   or stamped, the owner a local unstamped peer), the method's options and the product's grants. A method it hides is
//!   refused with the why it is hidden with; an admitted one carries [`HeldTo`] on the request, its permission and, for
//!   grants that couldn't be read, `grants-unread`.
//!
//! Which principal a call then runs as, and whether a grant covers it, is the product's own decision
//! (`one-decision-per-call-at-the-product`); these rules only say who may reach it at all.

use std::task::{Context, Poll};

use anemnez_extension::caller::PRESENTERS;
use anemnez_extension::mcp::STAMP_METADATA_KEY;
use std::collections::HashSet;
use std::sync::Arc;

use anemnez_extension::mcp::Stamp;
use anemnez_extension::options::Effect;
use anemnez_extension::peer::{
    BOUND_DECIDED_NOT_A_METHOD, CARRIED_CLAIM_NOT_A_LANE, CARRIED_NO_PREFACE, CARRIED_WRITE_UNBOUND,
    CLAIMED_METHOD_NOT_A_READ_OR_WRITE, CLAIMED_WRITE_NOT_A_WRITE, DESCRIPTOR_UNCHECKED, FABRICD_READS_DESCRIBE_ONLY,
    FAR_CALLER_NOT_HOUSE, HOUSE_READS_FACES_ONLY, NOT_JUDGED, PRODUCT_CALLER_CONFINED, PRODUCT_CALLER_NOT_ALLOWED,
    PRODUCT_CALLER_STAMPED, PRODUCT_CALLER_UNPROVEN, PRODUCT_CALLER_UNTRUSTED, PRODUCT_CALLERS_NOT_A_PRODUCT_METHOD,
    PRODUCT_CALLERS_TWICE, PRODUCT_CALLERS_UNNAMED, REMOTE_PLANE_NO_FAR_RULE, Role, STAMP_NOT_FROM_AGORA,
};
use anemnez_extension::teaching::{RetryClass, Teaching, Whose, status_details};
use anemnez_extension::visible;
use tonic::body::BoxBody;

use crate::accepted::Judged;
use crate::digest::{BodyClock, Unbuffered, buffered, replay};
use crate::journal::{CALL_METHOD, EVENTS_METHOD, WATCH_METHOD};
use crate::per_caller::{HeldTo, Visible, party, principal_of};
use hydramq_events::wire::RequestKind;

/// The path prefix of the contract's `Describe` service, the one thing fabricd reads on the API plane.
pub const DESCRIBE_PREFIX: &str = "/anemnez.extension.v1.Describe/";

/// Every refusal the API plane answers, as one closed list the compiler holds (ergon:H/plane-refusal-enum; D m/31035):
/// its wire name, its why, and whose it is to fix are exhaustive matches, so a new refusal is said and taught or the
/// crate doesn't build. The pub fns keep answering `&'static str` names ([`PlaneRefusal::name`]), so no signature moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PlaneRefusal {
    NotJudged,
    FabricdReadsDescribeOnly,
    StampNotFromAgora,
    CarriedWriteUnbound,
    CarriedNoPreface,
    CarriedClaimNotALane,
    ClaimedWriteNotAWrite,
    ClaimedMethodNotAReadOrWrite,
    ProductCallerUnproven,
    ProductCallerUntrusted,
    ProductCallersUnnamed,
    ProductCallerNotAllowed,
    ProductCallerStamped,
    ProductCallersNotAProductMethod,
    ProductCallersTwice,
    DescriptorUnchecked,
    BoundDecidedNotAMethod,
    HouseReadsFacesOnly,
    FarCallerNotHouse,
    ProductCallerConfined,
    RemotePlaneNoFarRule,
    NotForAgent,
    NotForOwner,
    NotForProduct,
    NotListed,
    DeniedByDefault,
    DeniedByGrant,
}

impl PlaneRefusal {
    /// Every refusal, in the one order [`PLANE_REFUSALS`] lists their names. A slice, so a refusal added later moves
    /// no type (D m/57800).
    pub const ALL: &'static [PlaneRefusal] = &REFUSALS;
}

/// Every refusal, held here sized so [`PLANE_REFUSALS`] can be built at compile time; only its length is private.
const REFUSALS: [PlaneRefusal; 27] = [
    PlaneRefusal::NotJudged,
    PlaneRefusal::FabricdReadsDescribeOnly,
    PlaneRefusal::StampNotFromAgora,
    PlaneRefusal::CarriedWriteUnbound,
    PlaneRefusal::CarriedNoPreface,
    PlaneRefusal::CarriedClaimNotALane,
    PlaneRefusal::ClaimedWriteNotAWrite,
    PlaneRefusal::ClaimedMethodNotAReadOrWrite,
    PlaneRefusal::ProductCallerUnproven,
    PlaneRefusal::ProductCallerUntrusted,
    PlaneRefusal::ProductCallersUnnamed,
    PlaneRefusal::ProductCallerNotAllowed,
    PlaneRefusal::ProductCallerStamped,
    PlaneRefusal::ProductCallersNotAProductMethod,
    PlaneRefusal::ProductCallersTwice,
    PlaneRefusal::DescriptorUnchecked,
    PlaneRefusal::BoundDecidedNotAMethod,
    PlaneRefusal::HouseReadsFacesOnly,
    PlaneRefusal::FarCallerNotHouse,
    PlaneRefusal::ProductCallerConfined,
    PlaneRefusal::RemotePlaneNoFarRule,
    PlaneRefusal::NotForAgent,
    PlaneRefusal::NotForOwner,
    PlaneRefusal::NotForProduct,
    PlaneRefusal::NotListed,
    PlaneRefusal::DeniedByDefault,
    PlaneRefusal::DeniedByGrant,
];

impl PlaneRefusal {
    /// Its name on the wire, as every reader matches it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            PlaneRefusal::NotJudged => NOT_JUDGED,
            PlaneRefusal::FabricdReadsDescribeOnly => FABRICD_READS_DESCRIBE_ONLY,
            PlaneRefusal::StampNotFromAgora => STAMP_NOT_FROM_AGORA,
            PlaneRefusal::CarriedWriteUnbound => CARRIED_WRITE_UNBOUND,
            PlaneRefusal::CarriedNoPreface => CARRIED_NO_PREFACE,
            PlaneRefusal::CarriedClaimNotALane => CARRIED_CLAIM_NOT_A_LANE,
            PlaneRefusal::ClaimedWriteNotAWrite => CLAIMED_WRITE_NOT_A_WRITE,
            PlaneRefusal::ClaimedMethodNotAReadOrWrite => CLAIMED_METHOD_NOT_A_READ_OR_WRITE,
            PlaneRefusal::ProductCallerUnproven => PRODUCT_CALLER_UNPROVEN,
            PlaneRefusal::ProductCallerUntrusted => PRODUCT_CALLER_UNTRUSTED,
            PlaneRefusal::ProductCallersUnnamed => PRODUCT_CALLERS_UNNAMED,
            PlaneRefusal::ProductCallerNotAllowed => PRODUCT_CALLER_NOT_ALLOWED,
            PlaneRefusal::ProductCallerStamped => PRODUCT_CALLER_STAMPED,
            PlaneRefusal::ProductCallersNotAProductMethod => PRODUCT_CALLERS_NOT_A_PRODUCT_METHOD,
            PlaneRefusal::ProductCallersTwice => PRODUCT_CALLERS_TWICE,
            PlaneRefusal::DescriptorUnchecked => DESCRIPTOR_UNCHECKED,
            PlaneRefusal::BoundDecidedNotAMethod => BOUND_DECIDED_NOT_A_METHOD,
            PlaneRefusal::HouseReadsFacesOnly => HOUSE_READS_FACES_ONLY,
            PlaneRefusal::FarCallerNotHouse => FAR_CALLER_NOT_HOUSE,
            PlaneRefusal::ProductCallerConfined => PRODUCT_CALLER_CONFINED,
            PlaneRefusal::RemotePlaneNoFarRule => REMOTE_PLANE_NO_FAR_RULE,
            PlaneRefusal::NotForAgent => visible::NOT_FOR_AGENT,
            PlaneRefusal::NotForOwner => visible::NOT_FOR_OWNER,
            PlaneRefusal::NotForProduct => visible::NOT_FOR_PRODUCT,
            PlaneRefusal::NotListed => visible::NOT_LISTED,
            PlaneRefusal::DeniedByDefault => visible::DENIED_BY_DEFAULT,
            PlaneRefusal::DeniedByGrant => visible::DENIED_BY_GRANT,
        }
    }

    /// Why, for a person reading more than the name; None for the one name that is already a sentence.
    #[must_use]
    pub const fn why(self) -> Option<&'static str> {
        match self {
            PlaneRefusal::NotJudged => None,
            PlaneRefusal::FabricdReadsDescribeOnly => Some("fabricd reads Describe on the API plane and nothing else"),
            PlaneRefusal::StampNotFromAgora => Some("a caller's stamp is believed only from Agora's judged peer"),
            PlaneRefusal::CarriedWriteUnbound => Some(
                "a call carried from another host reaches reads only, until its caller's principal is bound end to end",
            ),
            PlaneRefusal::CarriedNoPreface => {
                Some("a carried write is admitted for a claimed lane only when aegisd says the node it came from")
            }
            PlaneRefusal::CarriedClaimNotALane => {
                Some("a carried write's stamp must claim one of the product's lanes, by a plain name")
            }
            PlaneRefusal::ClaimedWriteNotAWrite => {
                Some("only a method the descriptor says is a write may be listed for claimed lanes")
            }
            PlaneRefusal::ClaimedMethodNotAReadOrWrite => Some(
                "only a method the descriptor says is a read or a write may be listed for claimed lanes, never an act",
            ),
            PlaneRefusal::ProductCallerUnproven => Some(
                "a carried call to a method products call, or to Health, is admitted only when aegisd says who signed the \
             far caller",
            ),
            PlaneRefusal::ProductCallerUntrusted => Some(
                "a carried caller of a method products call, or of Health, must be signed by the \
                                     house's team",
            ),
            PlaneRefusal::ProductCallersUnnamed => {
                Some("a method products call admits a carried caller only once its product names who may")
            }
            PlaneRefusal::ProductCallerNotAllowed => {
                Some("a carried product caller must be one the method's product names as its caller")
            }
            PlaneRefusal::ProductCallerStamped => Some(
                "a call Agora relays for an agent is never Agora's own: only Agora's unstamped call is a product's, and \
                 one carried from another host only when its Agora says it marks every call it relays (anemnez-marks)",
            ),
            PlaneRefusal::ProductCallersNotAProductMethod => Some(
                "only a method the descriptor says products call may list its callers, and it must name at least one",
            ),
            PlaneRefusal::ProductCallersTwice => {
                Some("a method products call takes one list of its callers, from one place")
            }
            PlaneRefusal::DescriptorUnchecked => {
                Some("methods are named only of a descriptor the contract's check admits: fix what it refused")
            }
            PlaneRefusal::BoundDecidedNotAMethod => Some(
                "only a method of the product's own descriptor that products don't call may be decided for bound callers",
            ),
            PlaneRefusal::HouseReadsFacesOnly => Some(
                "a house reader, admitted by its team alone, reads the contract's faces: Describe, Health and the log's \
                 events, its Call by a read's kind",
            ),
            PlaneRefusal::FarCallerNotHouse => Some(
                "this plane answers another host's call to this method only from a house product, and this one came \
                 through aegisd without a preface proving the house's team: call from a team-signed house build, or ask \
                 the product's owner to name the method in its far rule",
            ),
            PlaneRefusal::ProductCallerConfined => Some(
                "this product caller is confined to the methods its product names it on: it reaches no other path here, \
                 the log's events and Describe included",
            ),
            PlaneRefusal::RemotePlaneNoFarRule => Some(
                "this plane is reached from another host and its product names no far rule, so no call carried here is \
                 served: its owner sets one (ApiFaces::far, or far_said to count first; Far::HouseOnly for a house \
                 product)",
            ),
            PlaneRefusal::NotForAgent => Some(
                "this method is for its product's owner or for other products, never an agent: an agent is never \
                 shown it, and calls the methods its Describe shows it",
            ),
            PlaneRefusal::NotForOwner => Some(
                "only products call this method, each named on its allow-list: call it from such a product, never from \
                 the owner's own CLI",
            ),
            PlaneRefusal::NotForProduct => Some(
                "only the product's owner calls this method, from their own CLI: a product never does, nor an agent",
            ),
            PlaneRefusal::NotListed => Some(
                "this method's presence is hidden, so no agent face offers or admits it: its owner calls it from their \
                 own CLI",
            ),
            PlaneRefusal::DeniedByDefault => Some(
                "this method's own default is DENY and nothing loosens it yet: its product changes the method's \
                 permission to offer it",
            ),
            PlaneRefusal::DeniedByGrant => {
                Some("the product's grants deny this caller this method: its owner changes the grant to admit it")
            }
        }
    }

    /// Whose it is to fix: this host's wiring for a server that judged nothing or a carried call no aegisd vouched for,
    /// else the call itself (through Agora, a read, a listed write, a plain lane name).
    #[must_use]
    pub const fn whose(self) -> Whose {
        match self {
            PlaneRefusal::NotJudged | PlaneRefusal::CarriedNoPreface | PlaneRefusal::RemotePlaneNoFarRule => {
                Whose::Operator
            }
            PlaneRefusal::FabricdReadsDescribeOnly
            | PlaneRefusal::StampNotFromAgora
            | PlaneRefusal::CarriedWriteUnbound
            | PlaneRefusal::CarriedClaimNotALane
            | PlaneRefusal::ClaimedWriteNotAWrite
            | PlaneRefusal::ClaimedMethodNotAReadOrWrite
            | PlaneRefusal::ProductCallerUnproven
            | PlaneRefusal::ProductCallerUntrusted
            | PlaneRefusal::ProductCallersUnnamed
            | PlaneRefusal::ProductCallerNotAllowed
            | PlaneRefusal::ProductCallerStamped
            | PlaneRefusal::ProductCallersNotAProductMethod
            | PlaneRefusal::ProductCallersTwice
            | PlaneRefusal::DescriptorUnchecked
            | PlaneRefusal::BoundDecidedNotAMethod
            | PlaneRefusal::HouseReadsFacesOnly
            | PlaneRefusal::FarCallerNotHouse
            | PlaneRefusal::ProductCallerConfined
            | PlaneRefusal::NotForAgent
            | PlaneRefusal::NotForOwner
            | PlaneRefusal::NotForProduct
            | PlaneRefusal::NotListed
            | PlaneRefusal::DeniedByDefault
            | PlaneRefusal::DeniedByGrant => Whose::Caller,
        }
    }

    /// Its teaching's code: its name, except the one name that is a sentence.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            PlaneRefusal::NotJudged => "not-judged",
            PlaneRefusal::FabricdReadsDescribeOnly
            | PlaneRefusal::StampNotFromAgora
            | PlaneRefusal::CarriedWriteUnbound
            | PlaneRefusal::CarriedNoPreface
            | PlaneRefusal::CarriedClaimNotALane
            | PlaneRefusal::ClaimedWriteNotAWrite
            | PlaneRefusal::ClaimedMethodNotAReadOrWrite
            | PlaneRefusal::ProductCallerUnproven
            | PlaneRefusal::ProductCallerUntrusted
            | PlaneRefusal::ProductCallersUnnamed
            | PlaneRefusal::ProductCallerNotAllowed
            | PlaneRefusal::ProductCallerStamped
            | PlaneRefusal::ProductCallersNotAProductMethod
            | PlaneRefusal::ProductCallersTwice
            | PlaneRefusal::DescriptorUnchecked
            | PlaneRefusal::BoundDecidedNotAMethod
            | PlaneRefusal::HouseReadsFacesOnly
            | PlaneRefusal::FarCallerNotHouse
            | PlaneRefusal::ProductCallerConfined
            | PlaneRefusal::RemotePlaneNoFarRule
            | PlaneRefusal::NotForAgent
            | PlaneRefusal::NotForOwner
            | PlaneRefusal::NotForProduct
            | PlaneRefusal::NotListed
            | PlaneRefusal::DeniedByDefault
            | PlaneRefusal::DeniedByGrant => self.name(),
        }
    }

    /// The refusal a wire name says, if the plane refuses with it.
    #[must_use]
    pub fn from_name(name: &str) -> Option<PlaneRefusal> {
        PlaneRefusal::ALL.iter().copied().find(|r| r.name() == name)
    }
}

/// Whether the API plane serves a call to `path` from the connection `judged` (None: not judged at accept),
/// carrying a caller's stamp or not. `Err` is the refusal's name. Pure, so every rule has a row of its own.
pub fn api_admits(judged: Option<&Judged>, path: &str, carries_stamp: bool) -> Result<(), &'static str> {
    let Some(judged) = judged else {
        return Err(PlaneRefusal::NotJudged.name());
    };
    match judged.role {
        Role::Fabricd if !path.starts_with(DESCRIBE_PREFIX) => Err(PlaneRefusal::FabricdReadsDescribeOnly.name()),
        Role::Agora => Ok(()),
        // Every other role, a future one included, is not Agora: its stamp is never believed.
        _ if carries_stamp => Err(PlaneRefusal::StampNotFromAgora.name()),
        _ => Ok(()),
    }
}

/// The contract's own face any carried call may read: Describe. Health is read carried only by a house-signed caller
/// ([`HEALTH_FACE`]). The log's Watch is a read too ([`WATCH_METHOD`]), and its Call is admitted by its request's kind
/// alone ([`carried_call_admits`]): Call carries hydramq-events' wire request opaquely, so its path doesn't say
/// whether it reads (E m/23165, m/38974).
const FACE_READS: [&str; 1] = ["/anemnez.extension.v1.Describe/"];

/// The contract's Health face. A carried call reaches it only from a proven, house-signed caller (D m/33851): a
/// Health detail can name a product's internals, and its readers are the house's own (the fabric CLI, a rollout's
/// checks), so nothing outside the house needs it. A direct caller is judged as before.
pub const HEALTH_FACE: &str = "/anemnez.extension.v1.Health/";

/// The cursor face's read: a carried call reaches it as any read, and the face alone judges whose (D m/59535 2). Never a
/// house reader's, who is no recipient.
pub const CURSOR_NEXT: &str = "/anemnez.extension.v1.Cursor/Next";

/// The cursor face's write: a carried call reaches it only with its principal bound, and the face checks that principal
/// is the recipient (D m/59535 3).
pub const CURSOR_COMMIT: &str = "/anemnez.extension.v1.Cursor/Commit";

/// The contract's own methods whose face decides bound callers, by contract and never by a product's word: every plane
/// keeps a bound here as it does on a method its product listed.
const FACE_DECIDED: [&str; 2] = [CURSOR_NEXT, CURSOR_COMMIT];

/// The product's methods a carried call may reach: those its descriptor says are `read`, read once when the plane
/// is built, never per call. A descriptor `check_descriptor` doesn't admit reads as none, so every carried call to a
/// product method is refused, the safe direction.
#[derive(Clone, Debug, Default)]
pub struct Reads(pub(crate) Arc<HashSet<String>>);

impl Reads {
    /// The read methods of the encoded `FileDescriptorSet`.
    #[must_use]
    pub fn of(file_descriptor_set: &[u8]) -> Reads {
        let reads = anemnez_extension::descriptor::check_descriptor(file_descriptor_set)
            .map(|methods| methods.into_iter().filter(|m| m.options.effect == Effect::Read).map(|m| m.path).collect())
            .unwrap_or_default();
        Reads(Arc::new(reads))
    }

    /// Whether a call to `path` is a read: one of the descriptor's `read` methods, or a contract face that reads (the
    /// log's Watch and Events, the cursor's Next, Describe). The one read set (rule 2): the plane admits a carried call
    /// by it, and the SDK's drain layer checks a path a product names as served through a drain against it (D m/64752
    /// reads-are-reads), so a write can never be named a read.
    #[must_use]
    pub fn reads(&self, path: &str) -> bool {
        self.0.contains(path)
            || path == WATCH_METHOD
            || path == EVENTS_METHOD
            || path == CURSOR_NEXT
            || FACE_READS.iter().any(|face| path.starts_with(face))
    }
}

/// The prefixes of a product's own HTTP routes a carried GET or HEAD may reach (ergon:M/carried-http-reads; K m/23):
/// declared by the product ([`crate::serve::ProductRoutes::carried_reads`]), read once when the plane is built. A
/// carried call reaches no HTTP route but under one of them, by GET or HEAD alone, on a plain path; anything else stays
/// `carried-write-unbound`. Default none.
#[derive(Clone, Debug, Default)]
pub struct HttpReads(Arc<Vec<String>>);

impl HttpReads {
    /// The prefixes, each checked: a plain path whose first segment is neither empty nor holds a `.`, so none covers
    /// the root, a gRPC service path (`/<package>.<Service>/...`) or a contract face, nor is one of the SDK's own
    /// (`/~`, `/metrics`, `/health`; the web root is closed, D's ruling), so none opens an SDK
    /// route to a carried caller. A trailing `/` is dropped.
    ///
    /// # Errors
    /// The first prefix refused.
    pub fn of<'a>(prefixes: impl IntoIterator<Item = &'a str>) -> Result<HttpReads, &'a str> {
        let mut kept = Vec::new();
        for prefix in prefixes {
            let trimmed = prefix.strip_suffix('/').unwrap_or(prefix);
            let first = trimmed.strip_prefix('/').and_then(|rest| rest.split('/').next());
            if first.is_none_or(|first| first.is_empty() || first.contains('.') || sdk_root(first)) || !plain(trimmed) {
                return Err(prefix);
            }
            kept.push(trimmed.to_owned());
        }
        Ok(HttpReads(Arc::new(kept)))
    }

    /// Whether none is declared.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether a carried call of `method` to `path` is one of these reads: GET or HEAD, a plain path, at a prefix or
    /// under it by whole segments (`/files` covers `/files` and `/files/a`, never `/filesystem`). Pure.
    #[must_use]
    pub fn admits(&self, method: &http::Method, path: &str) -> bool {
        (method == http::Method::GET || method == http::Method::HEAD)
            && plain(path)
            && self.0.iter().any(|prefix| {
                path.strip_prefix(prefix.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            })
    }
}

/// The web root's first segments the SDK keeps for itself: its routes under `/~/`, and `/metrics` and `/health` (D's
/// ruling, the SDK root is closed). No carried read may be declared under one.
const SDK_ROOT_SEGMENTS: [&str; 3] = ["~", "metrics", "health"];

/// Whether a prefix's first segment is one of `SDK_ROOT_SEGMENTS`, said plainly or percent-encoded, in any case.
fn sdk_root(first: &str) -> bool {
    let lower = first.to_ascii_lowercase().replace("%7e", "~");
    SDK_ROOT_SEGMENTS.contains(&lower.as_str())
}

/// Whether `path` is plain: it begins with `/`, and no segment is `.` or `..`, said plainly or percent-encoded, nor
/// holds a `/` sent encoded, so no carried read climbs out of its prefix however a router reads it. Empty segments are
/// left to the router.
fn plain(path: &str) -> bool {
    path.starts_with('/')
        && path.split('/').all(|segment| {
            let lower = segment.to_ascii_lowercase();
            !lower.contains("%2f") && !matches!(lower.replace("%2e", ".").as_str(), "." | "..")
        })
}

/// A carried caller whose principal the SDK's carried verify bound (anemnez-service `product::carried::verify`, K
/// m/29120): its far token verified for this product over the preface's channel and is held by the preface's holder.
/// The SDK's admit layer, outermost on the API plane, removes any it finds on a request and then sets the one its
/// verify found. -serve owns the type, so it never takes prosopon-token. The plane reads it ([`bound_admits`]); a
/// product reads it with `request.extensions().get::<CarriedBound>()` and decides what the principal may do (its
/// grant, scoped with reach: `one-decision-per-call-at-the-product`).
///
/// **Sealed by its plane** (D m/44694, M m/44889): a bound is minted through the [`Binder`] of the plane that serves
/// the call ([`ApiFaces::binder`](crate::ApiFaces::binder)), and the plane removes any bound not under its own seal
/// before it judges the call and before the product's service sees the request. So neither the plane nor a product's
/// own `extensions().get` reads a bound nobody meant to mint, on the SDK's paths or a product's own `serve`. It is no
/// fence against code in the product's own process that takes its faces' binder on purpose.
///
/// Readers first: [`CarriedBound::minted_by_the_sdks_carried_verify`], unsealed, is still kept on a bound-decided
/// method alone, until the SDK binds through the binder; then it goes and every unsealed bound is removed.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CarriedBound {
    /// The principal the far token names.
    pub principal: String,
    /// The node aegisd said the call came from.
    pub via: String,
    /// The plane whose binder minted it; `None` for the unsealed mint, retiring.
    seal: Option<Arc<Seal>>,
}

impl CarriedBound {
    /// For anemnez-service's carried verify alone, unsealed: retiring once the SDK binds through
    /// [`ApiFaces::binder`](crate::ApiFaces::binder). Nothing else calls this.
    #[doc(hidden)]
    #[must_use]
    pub fn minted_by_the_sdks_carried_verify(principal: String, via: String) -> CarriedBound {
        CarriedBound { principal, via, seal: None }
    }
}

/// One plane's seal: compared by identity alone (`Arc::ptr_eq`), never by value, so no two planes share one.
#[derive(Debug, Default, PartialEq, Eq)]
struct Seal;

/// What mints a [`CarriedBound`] the plane it came from keeps: taken from that plane's faces
/// ([`ApiFaces::binder`](crate::ApiFaces::binder)) by the SDK's carried verify. Cheap to clone and to call.
#[derive(Clone, Debug)]
pub struct Binder(Arc<Seal>);

impl Binder {
    /// The bound the carried verify found good for `principal`, carried from `via`, sealed by this binder's plane.
    #[must_use]
    pub fn bind(&self, principal: String, via: String) -> CarriedBound {
        CarriedBound { principal, via, seal: Some(Arc::clone(&self.0)) }
    }
}

/// The contract's own services, every one ruled by its own face's rule (Describe a read, Health house-signed, the log's
/// Events never carried, the cursor's by [`FACE_DECIDED`]), so none can be decided by a product for a bound caller.
const CONTRACT_PREFIX: &str = "/anemnez.extension.v1.";

/// The methods a product says it decides bound carried callers on itself (E m/36065, M m/36068): it reads
/// [`CarriedBound`] there and checks the principal's grant before it acts. Opted in per method, as each one's check
/// lands, never per product; default none, so a bound caller reaches reads only, as an unbound one does. Each method is
/// one of the descriptor's own, never the contract's and never one products call, checked when the plane is built.
#[derive(Clone, Debug, Default)]
pub struct BoundDecided {
    methods: Arc<HashSet<String>>,
    /// This plane's seal, made fresh with it and shared by its clones: the binder mints under it, and the plane keeps
    /// only bounds under it.
    seal: Arc<Seal>,
}

impl BoundDecided {
    /// `methods` (gRPC paths), each held to the encoded `FileDescriptorSet` the plane serves.
    ///
    /// # Errors
    /// [`DESCRIPTOR_UNCHECKED`] and the checker's refusals, for a descriptor `check_descriptor` refuses;
    /// [`BOUND_DECIDED_NOT_A_METHOD`] and the method, for a path the descriptor doesn't have, one of the contract's own,
    /// or one it says `callers = PRODUCT` (a code identity's, never an agent's).
    pub fn of(file_descriptor_set: &[u8], methods: &[&str]) -> Result<BoundDecided, (&'static str, String)> {
        let decidable: HashSet<String> = checked(file_descriptor_set, !methods.is_empty())?
            .into_iter()
            .filter(|m| m.options.callers != anemnez_extension::options::Callers::Product)
            .map(|m| m.path)
            .filter(|path| !path.starts_with(CONTRACT_PREFIX))
            .collect();
        let mut decided = HashSet::new();
        for method in methods {
            if !decidable.contains(*method) {
                return Err((PlaneRefusal::BoundDecidedNotAMethod.name(), (*method).to_owned()));
            }
            decided.insert((*method).to_owned());
        }
        Ok(BoundDecided { methods: Arc::new(decided), seal: Arc::default() })
    }

    fn decides(&self, path: &str) -> bool {
        FACE_DECIDED.contains(&path) || self.methods.contains(path)
    }

    /// These methods under `earlier`'s seal, never a fresh one (D m/45019): a binder taken from the faces before the
    /// methods were named still mints bounds the plane keeps.
    #[must_use]
    pub(crate) fn sealed_as(self, earlier: &BoundDecided) -> BoundDecided {
        BoundDecided { seal: Arc::clone(&earlier.seal), ..self }
    }

    /// The binder that mints bounds this plane keeps.
    #[must_use]
    pub fn binder(&self) -> Binder {
        Binder(Arc::clone(&self.seal))
    }

    /// Whether this plane keeps `bound` on a call to `path`: one its own binder minted, on any path, or, until the SDK
    /// binds through the binder, an unsealed one on a method this plane says is bound-decided (D m/44901 1). A bound
    /// sealed by another plane is never kept, nor an unsealed one on any other method. Pure.
    #[must_use]
    pub fn keeps(&self, bound: &CarriedBound, path: &str) -> bool {
        match &bound.seal {
            Some(seal) => Arc::ptr_eq(seal, &self.seal),
            None => self.decides(path),
        }
    }
}

/// Whether the call to `path` on the connection `judged` is a carried call whose principal is `bound`, to a method its
/// product says it decides bound callers on ([`BoundDecided`]): then it is admitted whatever the method's effect, read,
/// write or act (K m/29120), and the product's grant decides. Checked before the claimed path, so a verified principal
/// wins over a claim on the same call and a stamp beside it is never read (D m/28960). A bound caller to any other
/// method is judged as an unbound one, reads only; on any other role it changes nothing; and the contract's faces and
/// methods products call can't be listed, the cursor's two being decided by its face on every plane. Pure.
#[must_use]
pub fn bound_admits(judged: Option<&Judged>, path: &str, bound: Option<&CarriedBound>, decided: &BoundDecided) -> bool {
    judged.is_some_and(|j| j.role == Role::Carried) && bound.is_some() && decided.decides(path)
}

/// The methods of a descriptor a product names methods of, or [`DESCRIPTOR_UNCHECKED`] with the checker's refusals,
/// each by name and in order: a broken descriptor is never taken for one without the method named (A m/33362).
/// Naming none (`names` false) names no method, so no cause can be mistaken: such a descriptor has none, the safe way.
fn checked(
    file_descriptor_set: &[u8],
    names: bool,
) -> Result<Vec<anemnez_extension::descriptor::Method>, (&'static str, String)> {
    match anemnez_extension::descriptor::check_descriptor(file_descriptor_set) {
        Ok(methods) => Ok(methods),
        Err(_) if !names => Ok(Vec::new()),
        Err(refused) => Err((
            PlaneRefusal::DescriptorUnchecked.name(),
            refused.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "),
        )),
    }
}

/// The product's methods a product calls (`callers = PRODUCT` in its descriptor), read once when the plane is built, each
/// with the signing identifiers its product allows to call it (D m/32983). A carried call reaches one past the read rule
/// only from a proven product on its list ([`product_admits`]). A method with no list admits nobody. A descriptor
/// `check_descriptor` doesn't admit is refused [`DESCRIPTOR_UNCHECKED`] when a list names its methods (A m/33362), and
/// otherwise lists no method, the safe direction.
#[derive(Clone, Debug, Default)]
pub struct ProductCallers {
    methods: Arc<HashSet<String>>,
    allowed: Arc<std::collections::HashMap<String, Vec<String>>>,
    /// Product callers, by signing identifier, that reach only the methods naming them ([`ProductCallers::confined`]).
    confined: Arc<HashSet<String>>,
}

impl ProductCallers {
    /// The `callers = PRODUCT` methods of the encoded `FileDescriptorSet`, with `allow`, each `(method, identifiers)`.
    ///
    /// # Errors
    /// [`DESCRIPTOR_UNCHECKED`] and the checker's refusals, for a descriptor `check_descriptor` refuses (A m/33362);
    /// [`PRODUCT_CALLERS_NOT_A_PRODUCT_METHOD`] and the method, for an entry the descriptor doesn't say is
    /// `callers = PRODUCT`, or that names no identifier.
    pub fn of(file_descriptor_set: &[u8], allow: &[(&str, &[&str])]) -> Result<ProductCallers, (&'static str, String)> {
        let methods: HashSet<String> = checked(file_descriptor_set, !allow.is_empty())?
            .into_iter()
            .filter(|m| m.options.callers == anemnez_extension::options::Callers::Product)
            .map(|m| m.path)
            .collect();
        let mut allowed = std::collections::HashMap::new();
        for (method, identifiers) in allow {
            if !methods.contains(*method) || identifiers.is_empty() {
                return Err((PlaneRefusal::ProductCallersNotAProductMethod.name(), (*method).to_owned()));
            }
            allowed.insert((*method).to_owned(), identifiers.iter().map(|i| (*i).to_owned()).collect());
        }
        Ok(ProductCallers { methods: Arc::new(methods), allowed: Arc::new(allowed), confined: Arc::default() })
    }

    /// The same, with each of `identifiers` confined (O m/67787, D's `one-verb-each`): a caller proven to be one of
    /// them, carried with a preface proving the house's team or this host's peer whose code was read, reaches only the
    /// methods whose allow-list names it, and every other path on the plane is refused
    /// [`PRODUCT_CALLER_CONFINED`] before any service sees the call, the log's events and Describe included. So a
    /// product that lets another call one method lends it that method alone, never its reads.
    #[must_use]
    pub fn confined(self, identifiers: &[&str]) -> ProductCallers {
        let mut confined = (*self.confined).clone();
        confined.extend(identifiers.iter().map(|i| (*i).to_owned()));
        ProductCallers { confined: Arc::new(confined), ..self }
    }

    /// Whether a call to `path` from `judged` is within its confinement: always, for a caller not proven to be a
    /// confined identifier; for one that is, only a method whose allow-list names it. Pure.
    ///
    /// # Errors
    /// [`PRODUCT_CALLER_CONFINED`].
    pub fn confines(&self, judged: &Judged, path: &str) -> Result<(), &'static str> {
        if self.confined.is_empty() {
            return Ok(());
        }
        let proven = if judged.role == Role::Carried { house_signed(judged) } else { local_signed(judged) };
        let Ok(caller) = proven else { return Ok(()) };
        let identifier = &caller.identity.identifier;
        if !self.confined.contains(identifier) {
            return Ok(());
        }
        if self.allowed(path).is_some_and(|names| names.contains(identifier)) {
            Ok(())
        } else {
            Err(PlaneRefusal::ProductCallerConfined.name())
        }
    }

    /// Whether `path` is one a product calls.
    #[must_use]
    pub fn lists(&self, path: &str) -> bool {
        self.methods.contains(path)
    }

    /// The identifiers allowed to call `path`, if its product named any.
    #[must_use]
    pub fn allowed(&self, path: &str) -> Option<&[String]> {
        self.allowed.get(path).map(Vec::as_slice)
    }

    /// These methods with `other`'s beside them: a product's own descriptor's, and another's it serves (the SDK's
    /// replica `Open`, A m/33037), the same set in either order.
    ///
    /// # Errors
    /// [`PRODUCT_CALLERS_TWICE`] and the method, for one both give an allow-list: two places deciding who may call it,
    /// never one silently over the other (D m/33063).
    pub fn merge(self, other: ProductCallers) -> Result<ProductCallers, (&'static str, String)> {
        let mut methods = (*self.methods).clone();
        methods.extend(other.methods.iter().cloned());
        let mut allowed = (*self.allowed).clone();
        for (method, list) in other.allowed.iter() {
            if allowed.insert(method.clone(), list.clone()).is_some() {
                return Err((PlaneRefusal::ProductCallersTwice.name(), method.clone()));
            }
        }
        let mut confined = (*self.confined).clone();
        confined.extend(other.confined.iter().cloned());
        Ok(ProductCallers { methods: Arc::new(methods), allowed: Arc::new(allowed), confined: Arc::new(confined) })
    }

    /// The `callers = PRODUCT` methods no allow-list names, sorted: each refused at the call
    /// (`product-callers-unnamed`), said once at build so the gap is seen before a caller meets it (D m/33036).
    #[must_use]
    pub fn unnamed(&self) -> Vec<&str> {
        let mut unnamed: Vec<&str> =
            self.methods.iter().filter(|m| !self.allowed.contains_key(*m)).map(String::as_str).collect();
        unnamed.sort_unstable();
        unnamed
    }
}

/// What a call says of itself that [`product_admits`] reads: whether it has a stamp at all, well formed or not
/// ([`STAMP_METADATA_KEY`]), and whether its caller says it marks every call it relays
/// ([`anemnez_extension::mcp::MARKS_METADATA_KEY`]), believed only of a presenter. A bare `bool` is the stamp alone, its
/// caller saying nothing of marking.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Said {
    pub stamped: bool,
    pub marks: bool,
}

impl Said {
    /// What `headers` say, read as the plane reads them. Pure.
    #[must_use]
    pub fn of(headers: &http::HeaderMap) -> Said {
        use anemnez_extension::mcp::{MARKS, MARKS_METADATA_KEY};
        Said {
            stamped: headers.contains_key(STAMP_METADATA_KEY),
            marks: headers.get(MARKS_METADATA_KEY).is_some_and(|v| v.as_bytes() == MARKS.as_bytes()),
        }
    }
}

impl Said {
    /// What a request's `metadata` says, read in place as [`Said::of`] reads headers (J's nit: no copy per call). Pure.
    #[must_use]
    pub fn of_metadata(metadata: &tonic::metadata::MetadataMap) -> Said {
        use anemnez_extension::mcp::{MARKS, MARKS_METADATA_KEY};
        Said {
            stamped: metadata.contains_key(STAMP_METADATA_KEY),
            marks: metadata.get(MARKS_METADATA_KEY).is_some_and(|v| v.as_bytes() == MARKS.as_bytes()),
        }
    }
}

impl From<bool> for Said {
    fn from(stamped: bool) -> Said {
        Said { stamped, marks: false }
    }
}

/// The node a [`ProductCaller`] names when it called on this host, with no aegisd between (N m/41747 (3)).
pub const LOCAL_NODE: &str = "local";

/// A product caller, proven and allowed: the node it called from ([`LOCAL_NODE`] for this host's own peer, else the
/// node aegisd said a carried call came from), and its code identity, read at accept for a local peer and by the near
/// aegisd for a carried one. On the request, for the handler's further narrowing (D m/32662).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProductCaller {
    pub node: String,
    pub identity: anemnez_extension::carried::CodeIdentity,
}

/// Whether the call `judged` to a method allowing `allowed` (None: its product named none) is from a proven, allowed
/// product: its code identity (a local peer's, read at accept; a carried one's, in aegisd's preface), its team the
/// house's (anemnez-trust's anchor, never "the far aegisd said so"), and its identifier on the list. A local peer and a
/// carried one are judged alike, by the same names (N m/41747 (3), rule 2), so no handler judges a caller itself. The
/// plane asks it of a local peer only where the method's product has named its list: until then a local caller keeps
/// today's path, so naming the list is the step that closes it. `stamped` is whether the request has a stamp at all, well
/// formed or not: a presenter's call with one is whoever's it relays, never its own, on any role (D m/59578), while a
/// product's stamp on its own call (themisd's) is its own and unread here. Pure.
///
/// # Errors
/// [`PRODUCT_CALLERS_UNNAMED`] when the method has no list; [`PRODUCT_CALLER_UNPROVEN`] with no code identity (a local
/// peer's unreadable at accept, or no preface or no code in it), one meaning whatever the cause;
/// [`PRODUCT_CALLER_UNTRUSTED`] for another team; [`PRODUCT_CALLER_STAMPED`] for a presenter's stamped call, near or
/// carried; [`PRODUCT_CALLER_NOT_ALLOWED`] for an identifier not on the list.
pub fn product_admits(
    judged: &Judged,
    said: impl Into<Said>,
    allowed: Option<&[String]>,
) -> Result<ProductCaller, &'static str> {
    let Said { stamped, marks } = said.into();
    let Some(allowed) = allowed else { return Err(PlaneRefusal::ProductCallersUnnamed.name()) };
    let caller = if judged.role == Role::Carried { house_signed(judged)? } else { local_signed(judged)? };
    // A presenter's stamped call is whoever's it relays, near or carried; an unstamped one is its own, judged by the list.
    // Every relayed call is marked since Agora's cef3a8c, so the carried half no longer refuses unstamped (D's ruling on
    // ergon:H/cursor-face-caller-port-shape, ending D m/59578 (b)).
    // Carried, an unstamped call is its own only from a presenter that says it marks every call it relays
    // (ergon:H/presenter-declares-marking; J's should m/87806): an older Agora, pinned or rolled back on the far host,
    // relays a laneless agent unstamped, and would be admitted as itself.
    let presenter = judged.role == Role::Agora || PRESENTERS.contains(&caller.identity.identifier.as_str());
    if presenter && (stamped || (judged.role == Role::Carried && !marks)) {
        return Err(PlaneRefusal::ProductCallerStamped.name());
    }
    if !allowed.contains(&caller.identity.identifier) {
        return Err(PlaneRefusal::ProductCallerNotAllowed.name());
    }
    Ok(caller)
}

/// The carried caller `judged`, when aegisd's preface carries its code identity and its team is the house's
/// (anemnez-trust's anchor, never "the far aegisd said so"): the one proof both a method products call and the Health
/// face take (rule 2). Pure.
///
/// # Errors
/// [`PRODUCT_CALLER_UNPROVEN`] with no preface or no code identity in it, one meaning whatever the cause;
/// [`PRODUCT_CALLER_UNTRUSTED`] for another team.
pub fn house_signed(judged: &Judged) -> Result<ProductCaller, &'static str> {
    let Some(preface) = &judged.carried else { return Err(PlaneRefusal::ProductCallerUnproven.name()) };
    let Some(identity) = &preface.code else { return Err(PlaneRefusal::ProductCallerUnproven.name()) };
    if identity.team != anemnez_trust::ANEMNEZ_TEAM {
        return Err(PlaneRefusal::ProductCallerUntrusted.name());
    }
    Ok(ProductCaller { node: preface.node.clone(), identity: identity.clone() })
}

/// This host's peer `judged`, when its code identity was read at accept and its team is the house's: the local half of
/// [`product_admits`], with the same names as [`house_signed`]. Pure.
///
/// # Errors
/// [`PRODUCT_CALLER_UNPROVEN`] when its code identity couldn't be read; [`PRODUCT_CALLER_UNTRUSTED`] for another team.
fn local_signed(judged: &Judged) -> Result<ProductCaller, &'static str> {
    let Ok(code) = &judged.peer.code else { return Err(PlaneRefusal::ProductCallerUnproven.name()) };
    if code.team != anemnez_trust::ANEMNEZ_TEAM {
        return Err(PlaneRefusal::ProductCallerUntrusted.name());
    }
    let identity =
        anemnez_extension::carried::CodeIdentity { team: code.team.clone(), identifier: code.identifier.clone() };
    Ok(ProductCaller { node: LOCAL_NODE.to_owned(), identity })
}

/// Whether a call to `path` on a connection judged `role` may go on, beyond [`api_admits`]: a carried call only to a
/// read. Pure, so the rule has its row.
///
/// # Errors
/// [`CARRIED_WRITE_UNBOUND`] for a carried call to anything but a read.
pub fn carried_admits(role: Role, path: &str, reads: &Reads) -> Result<(), &'static str> {
    match role {
        Role::Carried if !reads.reads(path) => Err(PlaneRefusal::CarriedWriteUnbound.name()),
        Role::HouseReader if !house_reads(path) => Err(PlaneRefusal::HouseReadsFacesOnly.name()),
        _ => Ok(()),
    }
}

/// Whether a house reader ([`Role::HouseReader`]) reaches `path` with no body read: the contract's faces, Describe,
/// Health, and the log's Watch and Events (D m/39080, m/40623). Its `Events/Call` is admitted by its request's kind
/// alone ([`carried_call_admits`], the one reader), and nothing else: no product method, whatever its effect. Pure.
#[must_use]
pub fn house_reads(path: &str) -> bool {
    path.starts_with(DESCRIBE_PREFIX) || path.starts_with(HEALTH_FACE) || path == WATCH_METHOD || path == EVENTS_METHOD
}

/// Whether a carried `Events/Call` whose buffered gRPC body is `body` may go on: only when it is one uncompressed
/// frame holding a `CallRequest` whose request hydramq-events' own reader names a read, a latest or an extent (E m/38974,
/// ergon:M/serve-carries-extent; rule 2: the one reader, never a copy of its kind strings). Pure, so the rule has its rows.
///
/// # Errors
/// [`CARRIED_WRITE_UNBOUND`] for any other kind, one hydramq-events adds later included, and for anything it can't
/// read: a compressed or short body, more than one frame, a message that isn't a `CallRequest`, or bytes that aren't
/// a request. Fail closed.
pub fn carried_call_admits(body: &[u8]) -> Result<(), &'static str> {
    match call_kind(body) {
        Some(RequestKind::Read | RequestKind::Latest | RequestKind::Extent) => Ok(()),
        _ => Err(PlaneRefusal::CarriedWriteUnbound.name()),
    }
}

/// The kind an `Events/Call` request asks, from its whole gRPC body (one uncompressed frame of a `CallRequest`): the
/// one reader, so the plane's carried rule and the SDK's drain layer judge a call alike (rule 2). `None` when it can't
/// be read: more or fewer than one frame, compressed, not a `CallRequest`, or a kind this wire doesn't know. A reader
/// treats `None` as a write.
#[must_use]
pub fn call_kind(body: &[u8]) -> Option<RequestKind> {
    use prost::Message as _;
    crate::digest::one_frame(body)
        .and_then(|message| crate::pb::CallRequest::decode(message).ok())
        .and_then(|call| hydramq_events::wire::request_kind(&call.request).ok())
}

/// An `Events/Call` request's body read whole, at most `MAX_REQUEST` and within `BODY_WITHIN` on `clock` (the one
/// buffer, `crate::digest`), its kind read by [`call_kind`], and the same bytes as a body again to hand on: for a layer
/// outside this crate that judges a call by its kind (the SDK's drain layer, R m/71219, D m/71230).
///
/// # Errors
/// `request-too-large` past `MAX_REQUEST`; `request-unread` for a body not whole within `BODY_WITHIN`, or that failed
/// as it was read: the same call, later.
pub async fn read_call(
    body: tonic::body::BoxBody,
    clock: &anemnez_clock::Clock,
) -> Result<(Option<RequestKind>, tonic::body::BoxBody), &'static str> {
    match buffered(body, &BodyClock(Some(clock.clone()))).await {
        Ok(bytes) => Ok((call_kind(&bytes), replay(bytes))),
        Err(Unbuffered::TooLarge) => Err(crate::digest::REQUEST_TOO_LARGE),
        Err(Unbuffered::Unreadable | Unbuffered::Unread) => Err(crate::digest::REQUEST_UNREAD),
    }
}

/// What a product says a lane is: its own predicate, since the shared plane can't know a product's lanes (D m/29077).
type IsLane = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// The methods a product lists for claimed lanes, and what it says a lane is (D m/29077): opted in per method, never per
/// product, each a `read` or a `write` in the product's own descriptor (D m/28960 (1), m/29220).
/// - A listed **write** is admitted from a carried call only with a claim that holds, else refused.
/// - A listed **read** is admitted whatever its claim, as every carried read is. A claim that holds rides it for
///   attribution, metering and fairness only, and one that doesn't is served unattributed, never refused.
///
/// Default none: every carried write is refused `carried-write-unbound` and every carried read unattributed. Which of
/// its methods to list is the product's own call: the check refuses an `act`, but a product whose descriptor says a
/// host-touching verb is a `write` keeps it out by its own list.
#[derive(Clone)]
pub struct ClaimedMethods {
    writes: Arc<HashSet<String>>,
    reads: Arc<HashSet<String>>,
    is_lane: IsLane,
}

/// [`ClaimedMethods`] by the name its first adopters took (Ergon's): one type, never a second copy (rule 2).
pub type ClaimedWrites = ClaimedMethods;

impl Default for ClaimedMethods {
    fn default() -> ClaimedMethods {
        ClaimedMethods { writes: Arc::default(), reads: Arc::default(), is_lane: Arc::new(|_| false) }
    }
}

impl std::fmt::Debug for ClaimedMethods {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClaimedMethods")
            .field("writes", &self.writes)
            .field("reads", &self.reads)
            .finish_non_exhaustive()
    }
}

impl ClaimedMethods {
    /// `methods` (gRPC paths, `/pkg.Service/Method`), each checked against the encoded `FileDescriptorSet` the plane
    /// serves and sorted by its effect there, and `is_lane`, the product's own word on whether a claimed name is one of
    /// its lanes (Ergon's: an owner that holds a book). No product opts in without saying what a lane is.
    ///
    /// # Errors
    /// [`DESCRIPTOR_UNCHECKED`] and the checker's refusals, for a descriptor `check_descriptor` refuses (A m/33362);
    /// [`CLAIMED_METHOD_NOT_A_READ_OR_WRITE`] and the method, for one the descriptor says is an `act`, or a path it
    /// doesn't have.
    pub fn of(
        file_descriptor_set: &[u8],
        methods: &[&str],
        is_lane: impl Fn(&str) -> bool + Send + Sync + 'static,
    ) -> Result<ClaimedMethods, (&'static str, String)> {
        let effects: std::collections::HashMap<String, Effect> = checked(file_descriptor_set, !methods.is_empty())?
            .into_iter()
            .map(|m| (m.path, m.options.effect))
            .collect();
        let (mut writes, mut reads) = (HashSet::new(), HashSet::new());
        for method in methods {
            match effects.get(*method) {
                Some(Effect::Write) => writes.insert((*method).to_owned()),
                Some(Effect::Read) => reads.insert((*method).to_owned()),
                _ => return Err((PlaneRefusal::ClaimedMethodNotAReadOrWrite.name(), (*method).to_owned())),
            };
        }
        Ok(ClaimedMethods { writes: Arc::new(writes), reads: Arc::new(reads), is_lane: Arc::new(is_lane) })
    }

    pub(crate) fn lists_write(&self, path: &str) -> bool {
        self.writes.contains(path)
    }

    pub(crate) fn lists_read(&self, path: &str) -> bool {
        self.reads.contains(path)
    }
}

/// A carried write admitted for a claimed lane (D m/28960): the lane the far caller's stamp claims, and the node aegisd
/// said the call came from. A claim, recorded as one (`lane:<l> claimed via <node>`), never a verified principal: the
/// carrier is verified, the claim is not. The plane puts it on the request's extensions; read it with
/// `request.extensions().get::<Claimed>()`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Claimed {
    pub lane: String,
    pub via: String,
}

/// The longest name a claimed lane may be.
const LANE_MAX: usize = 64;

/// A lane's shape, beneath the product's own word on it: a plain name (ASCII alphanumeric and `-`, at most
/// [`LANE_MAX`]), never `:`, `/`, `@` or a space, since the lane is written into a recorded principal (D m/29077).
fn lane_shaped(lane: &str) -> bool {
    !lane.is_empty() && lane.len() <= LANE_MAX && lane.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// The claim of a carried call to a listed write, from what its accept judged and the stamp bytes it carries, held to
/// the product's own word on what a lane is. Pure.
///
/// # Errors
/// [`CARRIED_NO_PREFACE`] when aegisd said no node; [`CARRIED_CLAIM_NOT_A_LANE`] for no stamp, a stamp with no lane, a
/// lane not shaped as a plain name, or one the product says isn't its lane.
pub fn carried_claim(judged: &Judged, stamp: Option<&[u8]>, claimed: &ClaimedMethods) -> Result<Claimed, &'static str> {
    let via =
        judged.carried.as_ref().map(|preface| preface.node.clone()).ok_or(PlaneRefusal::CarriedNoPreface.name())?;
    let stamp = Stamp::from_metadata(stamp.ok_or(PlaneRefusal::CarriedClaimNotALane.name())?);
    let lane = stamp.claimed_lane().ok_or(PlaneRefusal::CarriedClaimNotALane.name())?;
    if !lane_shaped(lane) || !(claimed.is_lane)(lane) {
        return Err(PlaneRefusal::CarriedClaimNotALane.name());
    }
    Ok(Claimed { lane: lane.to_owned(), via })
}

/// Every API-plane rule for one call, decided once: a carried call to a listed write by [`carried_claim`], answering
/// its claim; a carried call to a read admitted as a read, its stamp unused; every other call by [`api_admits`] then
/// [`carried_admits`]. Pure, so each rule has its row.
///
/// # Errors
/// The refusal's name.
pub fn plane_admits(
    judged: Option<&Judged>,
    path: &str,
    stamp: Option<&[u8]>,
    reads: &Reads,
    claimed: &ClaimedMethods,
) -> Result<Option<Claimed>, &'static str> {
    match judged {
        // The Health face, carried: only from a proven, house-signed caller (D m/33851), never as any read.
        Some(j) if j.role == Role::Carried && path.starts_with(HEALTH_FACE) => house_signed(j).map(|_| None),
        Some(j) if j.role == Role::Carried && claimed.lists_write(path) => carried_claim(j, stamp, claimed).map(Some),
        // A carried read is admitted as a read whatever it carries: Agora sends its stamp on every far call, so reads
        // stay location agnostic (O m/29572). Only a read its product lists has the stamp read at all, and then a
        // claim that holds is attribution only, and one that doesn't is no claim, never a refusal (D m/29220).
        Some(j) if j.role == Role::Carried && reads.reads(path) => {
            Ok(if claimed.lists_read(path) { carried_claim(j, stamp, claimed).ok() } else { None })
        }
        // A carried write its product didn't list is carried-write-unbound, stamp or none: the method isn't a claimed
        // write here, which is what the lane must hear, never stamp-not-from-agora, which tells it its caller is wrong
        // (D m/30197, rule 15).
        Some(j) if j.role == Role::Carried => Err(PlaneRefusal::CarriedWriteUnbound.name()),
        // A house reader reaches the faces alone, its stamp unused: it is judged by its code identity, never a lane.
        Some(j) if j.role == Role::HouseReader => {
            if house_reads(path) {
                Ok(None)
            } else {
                Err(PlaneRefusal::HouseReadsFacesOnly.name())
            }
        }
        _ => api_admits(judged, path, stamp.is_some())
            .and_then(|()| judged.map_or(Ok(()), |j| carried_admits(j.role, path, reads)))
            .map(|()| None),
    }
}

/// A plane refusal as the caller reads it, in the house form `<name>: <why>` (M m/25549, G m/25537): the name first,
/// so a reader matches it by its name (anemnez-service `reach::named`), and why, so a person reads more than the name.
#[must_use]
pub fn said(name: &'static str) -> String {
    match PlaneRefusal::from_name(name) {
        Some(refusal) => match refusal.why() {
            Some(why) => format!("{name}: {why}"),
            // Already a sentence a person reads, and unchanged on the wire.
            None => name.to_owned(),
        },
        // A name the plane never refuses with: a caller handing in another layer's.
        None => format!("{name}: refused by the API plane"),
    }
}

/// A plane refusal of a call to `path`, as [`said`] says it, and for `carried-write-unbound` naming the method, so the
/// lane learns which of its calls isn't a claimed write here (D m/30197, rule 15).
#[must_use]
pub fn said_on(name: &'static str, path: &str) -> String {
    match name {
        CARRIED_WRITE_UNBOUND => {
            let method = path.rsplit('/').next().filter(|m| !m.is_empty()).unwrap_or(path);
            format!("{} ({method} isn't a claimed write here)", said(name))
        }
        _ => said(name),
    }
}

/// Every name the API plane refuses with, at a call or when the plane is built: the one list [`said`] and [`taught`]
/// answer for, held by a row that reads this file's own refusals, so a new name can't go untaught (D m/30986).
pub const PLANE_REFUSALS: &[&str] = &NAMES;

/// [`PLANE_REFUSALS`], sized as [`PlaneRefusal::ALL`] is, built from it.
const NAMES: [&str; REFUSALS.len()] = {
    let mut names = [""; REFUSALS.len()];
    let mut i = 0;
    while i < REFUSALS.len() {
        names[i] = REFUSALS[i].name();
        i += 1;
    }
    names
};

/// A plane refusal of a call to `path` as a teaching (house rule 15, AX3): its name as the code, what `said_on` says
/// as what was expected, a retry class, and whose it is to fix. Every plane refusal is refused before any work, and the
/// same call is refused again, so each is `Blanket`. What differs is whose it is: the caller's call to change, or the
/// operator's wiring of this host.
#[must_use]
pub fn taught(name: &'static str, path: &str) -> Teaching {
    let (code, whose) =
        PlaneRefusal::from_name(name).map_or((name, Whose::Caller), |refusal| (refusal.code(), refusal.whose()));
    let said = said_on(name, path);
    let expected = said.split_once(": ").map_or(said.as_str(), |(_, why)| why).to_owned();
    Teaching::refused(code, expected, RetryClass::Blanket, whose)
}

/// A plane refusal of a call to `path` as gRPC answers it: PERMISSION_DENIED, the house-form message `said_on` says
/// (what every reader matches by name, unchanged), and its [`taught`] teaching as the Status's one detail, so a reader
/// that knows the outcome types reads the retry class and whose (anemnez-extension `teaching::teaching_in`).
#[must_use]
pub fn refused(name: &'static str, path: &str) -> tonic::Status {
    let said = said_on(name, path);
    let details = status_details(tonic::Code::PermissionDenied as i32, &said, &taught(name, path));
    tonic::Status::with_details(tonic::Code::PermissionDenied, said, bytes::Bytes::from(details))
}

#[path = "plane_far.rs"]
mod far;
#[cfg(test)]
pub(crate) use far::said_at;
pub use far::{
    FAR_SAID_AT_MOST, FAR_SAID_EVERY, FAR_SAID_PART, FAR_SAID_PATH_MAX, Far, FarSaid, NO_FAR_RULE_ENFORCED,
    NO_FAR_RULE_PART, WouldRefuse,
};
pub(crate) use far::{FarRule, Unruled};

/// The API plane's rules as a layer on the product's server: each call is admitted by [`api_admits`] and
/// [`carried_admits`] or answered PERMISSION_DENIED with the refusal's name and why ([`said`]), before any service
/// sees it.
#[derive(Clone, Debug, Default)]
pub struct ApiPlaneLayer {
    clock: BodyClock,
    reads: Reads,
    claimed: ClaimedWrites,
    http_reads: HttpReads,
    products: ProductCallers,
    bound: BoundDecided,
    far: Option<FarRule>,
    unruled: Unruled,
    visible: Option<Visible>,
}

impl ApiPlaneLayer {
    /// The layer for a product whose read methods are `reads`, admitting no claimed carried writes.
    #[must_use]
    pub fn new(reads: Reads) -> ApiPlaneLayer {
        ApiPlaneLayer {
            clock: BodyClock::default(),
            reads,
            claimed: ClaimedWrites::default(),
            http_reads: HttpReads::default(),
            products: ProductCallers::default(),
            bound: BoundDecided::default(),
            far: None,
            unruled: Unruled::default(),
            visible: None,
        }
    }

    /// The same, admitting each call to an offered method by `visible`, the judgment the product's per-caller Describe
    /// shows by ([`Describe::visible`](crate::Describe::visible)): a method it hides from the caller is refused with
    /// that why, and an admitted call carries [`HeldTo`] (`shown-is-the-admission`).
    #[must_use]
    pub fn visible(self, visible: Visible) -> ApiPlaneLayer {
        ApiPlaneLayer { visible: Some(visible), ..self }
    }

    /// The same, judged by `visible` when there is one: what [`crate::serve`] hands from the faces' Describe.
    pub(crate) fn visible_of(self, visible: Option<Visible>) -> ApiPlaneLayer {
        ApiPlaneLayer { visible, ..self }
    }

    /// The same, reading a carried `Events/Call`'s body within [`crate::digest::BODY_WITHIN`] on `clock`, past it refused
    /// [`crate::digest::REQUEST_UNREAD`] (D m/40788). Without a clock, a carried `Events/Call` is refused
    /// `carried-write-unbound` whole, as before its kind was read: the plane never waits on a body unbounded.
    #[must_use]
    pub fn reading_on(self, clock: anemnez_clock::Clock) -> ApiPlaneLayer {
        ApiPlaneLayer { clock: BodyClock(Some(clock)), ..self }
    }

    /// The same, admitting carried calls with a claimed lane to `claimed` (D m/28960).
    #[must_use]
    pub fn claiming(self, claimed: ClaimedWrites) -> ApiPlaneLayer {
        ApiPlaneLayer { claimed, ..self }
    }

    /// The same, admitting a carried GET or HEAD under one of `reads` to the product's own HTTP routes
    /// (ergon:M/carried-http-reads).
    #[must_use]
    pub fn http_reads(self, http_reads: HttpReads) -> ApiPlaneLayer {
        ApiPlaneLayer { http_reads, ..self }
    }

    /// The same, admitting carried calls from proven, allowed products to `products` (D m/32662, m/32983).
    #[must_use]
    pub fn products(self, products: ProductCallers) -> ApiPlaneLayer {
        ApiPlaneLayer { products, ..self }
    }

    /// The same, admitting a bound carried caller ([`CarriedBound`]) to the methods `bound` says the product decides
    /// such callers on itself (E m/36065).
    #[must_use]
    pub fn bound_decided(self, bound: BoundDecided) -> ApiPlaneLayer {
        ApiPlaneLayer { bound, ..self }
    }

    /// The same, answering callers from another host by `far`, before any other rule. A plane whose access is remote
    /// takes one; without it far callers meet the plane's other rules alone, as before.
    #[must_use]
    pub fn far(self, far: Far) -> ApiPlaneLayer {
        ApiPlaneLayer { far: Some(FarRule { far, said: None, board: None }), ..self }
    }

    /// The same at say: what `far` would refuse is counted in `said` and said, and admitted as with no rule.
    #[must_use]
    pub fn far_said(self, far: Far, said: FarSaid) -> ApiPlaneLayer {
        ApiPlaneLayer { far: Some(FarRule { far, said: Some(said), board: None }), ..self }
    }

    /// The faces' rule, or none.
    pub(crate) fn far_ruled(self, far: Option<FarRule>) -> ApiPlaneLayer {
        ApiPlaneLayer { far, ..self }
    }

    /// With no far rule, its [`NO_FAR_RULE_PART`] served on `board`.
    pub(crate) fn unruled_on(self, board: &crate::health::Board) -> ApiPlaneLayer {
        if self.far.is_some() {
            return self;
        }
        ApiPlaneLayer { unruled: self.unruled.on(board), ..self }
    }

    /// The same, a carried call to it with no far rule refused (`true`) or counted and admitted: rows drive both sides
    /// of [`NO_FAR_RULE_ENFORCED`] through the one path that decides.
    #[cfg(test)]
    pub(crate) fn unruled_enforced(self, enforced: bool) -> ApiPlaneLayer {
        ApiPlaneLayer { unruled: self.unruled.clone().enforcing(enforced), ..self }
    }

    /// The far rule this plane takes, so whoever serves it can refuse a remote access with none.
    #[must_use]
    pub fn far_rule(&self) -> Option<&Far> {
        self.far.as_ref().map(|rule| &rule.far)
    }
}

impl<S> tower_layer::Layer<S> for ApiPlaneLayer {
    type Service = ApiPlaneService<S>;

    fn layer(&self, inner: S) -> ApiPlaneService<S> {
        ApiPlaneService {
            inner,
            clock: self.clock.clone(),
            reads: self.reads.clone(),
            claimed: self.claimed.clone(),
            http_reads: self.http_reads.clone(),
            products: self.products.clone(),
            bound: self.bound.clone(),
            far: self.far.clone(),
            unruled: self.unruled.clone(),
            visible: self.visible.clone(),
        }
    }
}

/// What an admitted call carries onto its request.
enum Admitted {
    Claimed(Claimed),
    Product(ProductCaller),
}

/// [`ApiPlaneLayer`]'s service.
#[derive(Clone, Debug)]
pub struct ApiPlaneService<S> {
    inner: S,
    clock: BodyClock,
    reads: Reads,
    claimed: ClaimedWrites,
    http_reads: HttpReads,
    products: ProductCallers,
    bound: BoundDecided,
    far: Option<FarRule>,
    unruled: Unruled,
    visible: Option<Visible>,
}

type BoxFuture<T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'static>>;

impl<S> tower_service::Service<http::Request<BoxBody>> for ApiPlaneService<S>
where
    S: tower_service::Service<http::Request<BoxBody>, Response = http::Response<BoxBody>> + Clone + Send + 'static,
    S::Future: Send + 'static,
    S::Error: Send + 'static,
{
    type Response = http::Response<BoxBody>;
    type Error = S::Error;
    type Future = futures_util::future::Either<
        std::future::Ready<Result<http::Response<BoxBody>, S::Error>>,
        futures_util::future::Either<S::Future, BoxFuture<Result<http::Response<BoxBody>, S::Error>>>,
    >;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    /// Decided before the inner service is touched, so the inner that was polled ready serves an admitted
    /// call itself, with no clone and no box. The one exception is a carried `Events/Call` no other rule admits: its
    /// body is read first, as the digest layer reads it (at most [`MAX_REQUEST`]), and admitted by its request's kind
    /// ([`carried_call_admits`]), the polled inner taken for it and a clone left in its place (tower's rule).
    fn call(&mut self, mut request: http::Request<BoxBody>) -> Self::Future {
        use futures_util::future::Either;
        // The far rule first: a stranger from another host is answered before any service or other rule reads the call.
        if let Some(rule) = &self.far
            && let Err(name) = rule.admits(&request, self.clock.0.as_ref())
        {
            return Either::Left(std::future::ready(Ok(forbidden(request.headers(), name, request.uri().path()))));
        }
        // No far rule at all: a carried call is judged by the plane's own (D m/83077), before any service, every face
        // alike.
        if self.far.is_none()
            && let Err(name) = self.unruled.admits(&request, self.clock.0.as_ref())
        {
            return Either::Left(std::future::ready(Ok(forbidden(request.headers(), name, request.uri().path()))));
        }
        // A confined product caller next: it reaches the methods naming it and nothing else, before any other rule
        // could admit it as a read (O m/67787).
        if let Some(judged) = request.extensions().get::<Judged>()
            && let Err(name) = self.products.confines(judged, request.uri().path())
        {
            return Either::Left(std::future::ready(Ok(forbidden(request.headers(), name, request.uri().path()))));
        }
        // A bound this plane didn't seal is removed before anything reads it: the rules below, and the product's own
        // service (D m/44694).
        if request
            .extensions()
            .get::<CarriedBound>()
            .is_some_and(|bound| !self.bound.keeps(bound, request.uri().path()))
        {
            request.extensions_mut().remove::<CarriedBound>();
        }
        let admitted = {
            let stamp = request.headers().get(STAMP_METADATA_KEY).map(|v| stamp_bytes(v.as_bytes()));
            let judged = request.extensions().get::<Judged>();
            let path = request.uri().path();
            match judged {
                // A method products call, carried: admitted only from a proven product on its list, its caller on the
                // request. This host's own peer (a local product, or Agora) is judged the same way, by the same names,
                // where the method's product has named its list (N m/41747 (3)). A method with no list keeps today's
                // local path until its product names one (two steps, so no local caller in service is cut off; its gap
                // is said at build: ProductCallers::unnamed). Fabricd and a house reader keep their own rules below.
                Some(j)
                    if self.products.lists(path)
                        && (j.role == Role::Carried
                            || (matches!(j.role, Role::Other | Role::Agora)
                                && self.products.allowed(path).is_some())) =>
                {
                    product_admits(j, Said::of(request.headers()), self.products.allowed(path))
                        .map(|caller| Some(Admitted::Product(caller)))
                }
                // A bound principal, carried, to a product method: admitted as itself, its CarriedBound already on
                // the request, and no claim made of its stamp.
                _ if bound_admits(judged, path, request.extensions().get::<CarriedBound>(), &self.bound) => Ok(None),
                // A carried GET or HEAD under a prefix its product declared reaches its HTTP route as a read, its stamp
                // unused. No declared prefix covers a gRPC path, a face or an SDK route (HttpReads::of), so this opens nothing
                // else.
                Some(j) if j.role == Role::Carried && self.http_reads.admits(request.method(), path) => Ok(None),
                _ => plane_admits(judged, path, stamp.as_deref(), &self.reads, &self.claimed)
                    .map(|claimed| claimed.map(Admitted::Claimed)),
            }
        };
        // Admitted so far, a call to an offered method of a per-caller product is admitted by the one judgment its
        // Describe shows by, or refused with the why it is hidden with (shown-is-the-admission).
        let admitted = admitted.and_then(|admitted| {
            let product = matches!(admitted, Some(Admitted::Product(_)));
            held(self.visible.as_ref(), &request, product).map(|held| (admitted, held))
        });
        // A carried caller's or a house reader's Events/Call, refused only for its path, is admitted by its request's
        // kind: the refusal it would hear otherwise is its role's own.
        let by_kind = match request.extensions().get::<Judged>().map(|j| j.role) {
            Some(Role::Carried) => Some(PlaneRefusal::CarriedWriteUnbound.name()),
            Some(Role::HouseReader) => Some(PlaneRefusal::HouseReadsFacesOnly.name()),
            _ => None,
        }
        .filter(|_| request.uri().path() == CALL_METHOD && self.clock.0.is_some());
        match admitted {
            Err(name) if by_kind == Some(name) => {
                let clone = self.inner.clone();
                let mut inner = std::mem::replace(&mut self.inner, clone);
                let clock = self.clock.clone();
                Either::Right(Either::Right(Box::pin(async move {
                    let (parts, body) = request.into_parts();
                    let bytes = match buffered(body, &clock).await {
                        Ok(bytes) => bytes,
                        Err(Unbuffered::TooLarge) => {
                            let large = crate::digest::too_large();
                            return Ok(answer_refusal(
                                &parts.headers,
                                large,
                                http::StatusCode::PAYLOAD_TOO_LARGE,
                                None,
                            ));
                        }
                        Err(Unbuffered::Unreadable | Unbuffered::Unread) => {
                            let unread = crate::digest::unread();
                            return Ok(answer_refusal(&parts.headers, unread, http::StatusCode::REQUEST_TIMEOUT, None));
                        }
                    };
                    match carried_call_admits(&bytes).map_err(|_| name) {
                        Ok(()) => inner.call(http::Request::from_parts(parts, replay(bytes))).await,
                        Err(name) => Ok(forbidden(&parts.headers, name, parts.uri.path())),
                    }
                })))
            }
            Err(name) => Either::Left(std::future::ready(Ok(forbidden(request.headers(), name, request.uri().path())))),
            Ok((admitted, held)) => {
                if let Some(held) = held {
                    request.extensions_mut().insert(held);
                }
                match admitted {
                    Some(Admitted::Claimed(claimed)) => {
                        request.extensions_mut().insert(claimed);
                    }
                    Some(Admitted::Product(caller)) => {
                        request.extensions_mut().insert(caller);
                    }
                    None => {}
                }
                Either::Right(Either::Left(self.inner.call(request)))
            }
        }
    }
}

/// What `visible` holds a call admitted by every other rule to: `None` for a product that doesn't answer per caller,
/// a path it doesn't offer, or a caller of no party (fabricd, a house reader); else the permission and why
/// `visible::judge` answers. `product` says the plane admitted it by its method's allow-list.
///
/// # Errors
/// The why the method is hidden from this caller with, one of `visible::HIDDEN_WHYS`, each a [`PlaneRefusal`].
fn held(
    visible: Option<&Visible>,
    request: &http::Request<BoxBody>,
    product: bool,
) -> Result<Option<HeldTo>, &'static str> {
    let Some(visible) = visible else { return Ok(None) };
    let role = request.extensions().get::<Judged>().map(|j| j.role);
    let Some(party) = party(role, request.headers().contains_key(STAMP_METADATA_KEY), product) else { return Ok(None) };
    let Some(seen) = visible.judge(party, principal_of(request.extensions()), request.uri().path()) else {
        return Ok(None);
    };
    // The kernel's own admission, so the refusal is the why Describe hides it with, word for word.
    let permission = seen.admits()?;
    let why = match seen {
        visible::Judged::Shown { why, .. } => why,
        _ => "",
    };
    Ok(Some(HeldTo { party, permission, why }))
}

/// A plane refusal of a call to `path` as its caller reads it: [`refused`], PERMISSION_DENIED or HTTP 403.
fn forbidden(headers: &http::HeaderMap, name: &'static str, path: &str) -> http::Response<BoxBody> {
    answer_refusal(headers, refused(name, path), http::StatusCode::FORBIDDEN, None)
}

/// Whether a request is a gRPC call, by its content type (`application/grpc`, `application/grpc+proto`, ...): what
/// decides whether a refusal is said as gRPC trailers or as an HTTP status.
#[must_use]
pub fn is_grpc(headers: &http::HeaderMap) -> bool {
    headers
        .get(http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/grpc"))
}

/// A refusal as its caller reads it (D m/30486 (3)): to a gRPC call, `status` as trailers, as before; to any other
/// request, the HTTP status `http`, its body `status`'s message (the house form, `<name>: <why>`) as plain text, and
/// `Retry-After` in whole seconds when it is not-now. Never an HTTP 200 carrying a grpc-status, which a REST client
/// reads as an empty success. One shape for every layer that refuses on the API plane: the plane's 403 here, the drain
/// layer's 503 (anemnez-service, M m/30486).
#[must_use]
pub fn answer_refusal(
    headers: &http::HeaderMap,
    status: tonic::Status,
    http: http::StatusCode,
    retry_after: Option<std::time::Duration>,
) -> http::Response<BoxBody> {
    if is_grpc(headers) {
        return status.into_http();
    }
    let body = http_body_util::Full::new(bytes::Bytes::from(status.message().to_owned()));
    let mut response = http::Response::new(tonic::body::boxed(body));
    *response.status_mut() = http;
    let text = http::HeaderValue::from_static("text/plain; charset=utf-8");
    response.headers_mut().insert(http::header::CONTENT_TYPE, text);
    if let Some(after) = retry_after {
        let seconds = after.as_secs() + u64::from(after.subsec_nanos() > 0);
        response.headers_mut().insert(http::header::RETRY_AFTER, http::HeaderValue::from(seconds));
    }
    response
}

/// A binary metadata value's bytes: gRPC carries a `-bin` value base64, padded or not. A value that doesn't decode
/// reads as no bytes, which parses as no stamp, so it claims no lane.
pub(crate) fn stamp_bytes(header: &[u8]) -> Vec<u8> {
    use base64::Engine as _;
    use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
    const ANY_PADDING: GeneralPurpose = GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );
    ANY_PADDING.decode(header).unwrap_or_default()
}
