//! Every refusal the API plane answers, as one closed list: its name on the wire, why, and whose it is to fix.

use anemnez_extension::options::ORIENT_YIELDS;
use anemnez_extension::peer::{
    BOUND_DECIDED_NOT_A_METHOD, CARRIED_CLAIM_NOT_A_LANE, CARRIED_NO_PREFACE, CARRIED_WRITE_UNBOUND,
    CLAIMED_METHOD_NOT_A_READ_OR_WRITE, CLAIMED_WRITE_NOT_A_WRITE, CONFIG_UNSERVED, DESCRIPTOR_UNCHECKED,
    FABRICD_READS_DESCRIBE_ONLY, FAR_CALLER_NOT_HOUSE, HOUSE_READS_FACES_ONLY, JOBS_UNSERVED, LOGS_UNSERVED,
    NOT_JUDGED, ORIENT_YIELDS_TO_OWN, PRODUCT_CALLER_CONFINED, PRODUCT_CALLER_NOT_ALLOWED, PRODUCT_CALLER_STAMPED,
    PRODUCT_CALLER_UNPROVEN, PRODUCT_CALLER_UNTRUSTED, PRODUCT_CALLERS_NOT_A_PRODUCT_METHOD, PRODUCT_CALLERS_TWICE,
    PRODUCT_CALLERS_UNNAMED, REMOTE_PLANE_NO_FAR_RULE, RESOURCES_UNSERVED, STAMP_NOT_FROM_AGORA,
};
use anemnez_extension::teaching::Whose;
use anemnez_extension::visible;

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
    ConfigUnserved,
    JobsUnserved,
    LogsUnserved,
    ResourcesUnserved,
    OrientYieldsToOwn,
}

impl PlaneRefusal {
    /// Every refusal, in the one order [`PLANE_REFUSALS`] lists their names. A slice, so a refusal added later moves
    /// no type (D m/57800).
    pub const ALL: &'static [PlaneRefusal] = &REFUSALS;
}

/// Every refusal, held here sized so [`PLANE_REFUSALS`] can be built at compile time; only its length is private.
pub(super) const REFUSALS: [PlaneRefusal; 32] = [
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
    PlaneRefusal::ConfigUnserved,
    PlaneRefusal::JobsUnserved,
    PlaneRefusal::LogsUnserved,
    PlaneRefusal::ResourcesUnserved,
    PlaneRefusal::OrientYieldsToOwn,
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
            PlaneRefusal::ConfigUnserved => CONFIG_UNSERVED,
            PlaneRefusal::JobsUnserved => JOBS_UNSERVED,
            PlaneRefusal::LogsUnserved => LOGS_UNSERVED,
            PlaneRefusal::ResourcesUnserved => RESOURCES_UNSERVED,
            PlaneRefusal::OrientYieldsToOwn => ORIENT_YIELDS_TO_OWN,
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
            PlaneRefusal::ConfigUnserved
            | PlaneRefusal::JobsUnserved
            | PlaneRefusal::LogsUnserved
            | PlaneRefusal::ResourcesUnserved
            | PlaneRefusal::OrientYieldsToOwn => self.why_withheld(),
        }
    }

    /// Why a method withheld for an unstated flag is refused, and its fix; None for every other refusal.
    const fn why_withheld(self) -> Option<&'static str> {
        match self {
            PlaneRefusal::ConfigUnserved => Some(
                "this product declares this method and doesn't offer it: its own service doesn't state `config_served`. Its \
                 build states `config_served: true` there once it fills its config face; until then no face lists it",
            ),
            PlaneRefusal::JobsUnserved => Some(
                "this product declares this method and doesn't offer it: its own service doesn't state `jobs_served`. Its \
                 build states `jobs_served: true` there once it holds its long work as jobs; until then no face lists it",
            ),
            PlaneRefusal::LogsUnserved => Some(
                "this product declares this method and doesn't offer it: its own service doesn't state `logs_served`. Its \
                 build states `logs_served: true` there once it serves its logs; until then no face lists it",
            ),
            PlaneRefusal::ResourcesUnserved => Some(
                "this product declares this method and doesn't offer it: its own service doesn't state `resources_served`. Its \
                 build states `resources_served: true` there once it hands in its stores; until then no face lists it",
            ),
            PlaneRefusal::OrientYieldsToOwn => Some(
                "this product marks an orient of its own, and a product has one, so this shared one isn't offered: call the \
                 orient its Describe lists",
            ),
            _ => None,
        }
    }

    /// Whose it is to fix: this host's wiring for a server that judged nothing or a carried call no aegisd vouched for,
    /// else the call itself (through Agora, a read, a listed write, a plain lane name).
    #[must_use]
    pub const fn whose(self) -> Whose {
        match self {
            PlaneRefusal::NotJudged
            | PlaneRefusal::CarriedNoPreface
            | PlaneRefusal::RemotePlaneNoFarRule
            | PlaneRefusal::ConfigUnserved
            | PlaneRefusal::JobsUnserved
            | PlaneRefusal::LogsUnserved
            | PlaneRefusal::ResourcesUnserved => Whose::Operator,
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
            | PlaneRefusal::DeniedByGrant
            | PlaneRefusal::OrientYieldsToOwn => Whose::Caller,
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
            | PlaneRefusal::DeniedByGrant
            | PlaneRefusal::ConfigUnserved
            | PlaneRefusal::JobsUnserved
            | PlaneRefusal::LogsUnserved
            | PlaneRefusal::ResourcesUnserved
            | PlaneRefusal::OrientYieldsToOwn => self.name(),
        }
    }

    /// The refusal of a method withheld for `flag`, as `Withheld::flag` says it.
    pub(crate) fn unstated(flag: &str) -> PlaneRefusal {
        match flag {
            "config_served" => PlaneRefusal::ConfigUnserved,
            "jobs_served" => PlaneRefusal::JobsUnserved,
            "logs_served" => PlaneRefusal::LogsUnserved,
            "resources_served" => PlaneRefusal::ResourcesUnserved,
            ORIENT_YIELDS => PlaneRefusal::OrientYieldsToOwn,
            // A flag a newer kernel knows and this plane doesn't: refused still, never served.
            _ => PlaneRefusal::NotListed,
        }
    }

    /// The refusal a wire name says, if the plane refuses with it.
    #[must_use]
    pub fn from_name(name: &str) -> Option<PlaneRefusal> {
        PlaneRefusal::ALL.iter().copied().find(|r| r.name() == name)
    }
}
