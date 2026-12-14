//! A route's call, judged as the route's (D m/61800, m/62242; ergon:M/route-caller-kind; hydramq ROUTER.md §5,
//! nomos ROUTING §5: a route acts as its reviewed principal, never as the product): the stamp a routing product puts
//! on its call to its own method, and when a target believes it.
//!
//! - **Stamped, never minted.** The router stamps only what its assembled set handed it: the route, its version, its
//!   publisher at the strength the publisher was proven at (never above [`Proof::Placed`]: a stamp naming `token` is
//!   malformed), and the fact that caused the call. A replay of one fact is the same cause.
//! - **Believed only from the product itself.** A route calls only its own product's methods, so a route stamp is
//!   believed only when the peer's code is the target's own, identifier and team: [`Via::code`], which on a local call
//!   is the peer process's own signature read at accept, and on a carried one the origin's as its aegisd read it at the
//!   far end (the preface's code, never the carrier hop's). A product's own code can already do anything the product
//!   can, so believing it grants nothing new, and no presenter list is involved. Anything else is set aside, noted by
//!   name ([`ROUTE_STAMP_NOT_BELIEVED`], [`ROUTE_STAMP_MALFORMED`]), never raised.
//! - **The route's, never its publisher's.** A believed stamp sets [`Subject::route`] and leaves the caller's name as
//!   the kernel judged it (none, for a product's own call), so nothing that grants by
//!   [`Caller::name_at_least`] grants a route anything until the target reads [`Caller::route`] on purpose: "lane:G's
//!   route r@v", never "lane:G".

use serde::{Deserialize, Serialize};

use super::{Caller, Name, Proof};
use crate::peer::Code;

/// The binary gRPC metadata key a route's call carries its [`RouteStamp`] on: its JSON, as bytes.
pub const ROUTE_METADATA_KEY: &str = "anemnez-route-bin";
/// A route stamp from a peer that isn't the target product itself: set aside, noted.
pub const ROUTE_STAMP_NOT_BELIEVED: &str = "route-stamp-not-believed";
/// A route stamp that doesn't read as a router writes one: set aside, noted.
pub const ROUTE_STAMP_MALFORMED: &str = "route-stamp-malformed";

/// The fact a route's call was made for: its address (`<producer>:<subject>#<seq>`), its subject and its offset in the
/// producer's log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Cause {
    pub address: String,
    pub subject: String,
    pub offset: u64,
}

impl Cause {
    #[must_use]
    pub fn new(address: impl Into<String>, subject: impl Into<String>, offset: u64) -> Cause {
        Cause { address: address.into(), subject: subject.into(), offset }
    }
}

/// How a route's publisher was proven when the set was published: never a token's strength. Read before any publisher
/// writes more (readers first, D m/91867): any word this reader doesn't know is read as `placed`, never refused;
/// `token` stays malformed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Strength {
    Claimed,
    Placed,
    /// A token's strength, which no route stamp carries: refused as malformed, never read down.
    Token,
    /// A word this reader doesn't know, read as `placed` (E m/92272 a-new-word-stands-at-placed-or-above). That holds
    /// only while every word added to a route stamp's proof after this reader is at least Placed: a weaker word, added later,
    /// would be read up here, so none is ever added; a weaker strength takes `claimed`.
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    route: String,
    version: u32,
    publisher: String,
    proof: Strength,
    cause: Cause,
    /// Read since 12-09 (rule 8's first step), written only once every reader takes it: a reader before it refuses
    /// an unknown field, so the stamp would read as malformed there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hops: Option<u32>,
}

/// What a router stamps on a route's call.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct RouteStamp {
    pub route: String,
    pub version: u32,
    pub publisher: Name,
    pub proof: Proof,
    pub cause: Cause,
    /// How many route calls led to this one, as the router kernel counted them: what the router host's loop bound
    /// reads (ergon:M/route-stamp-hops). `None` when the stamp doesn't say, as every stamp before it doesn't.
    pub hops: Option<u32>,
}

impl RouteStamp {
    /// A route's stamp. `proof` is held to what a publish can prove: a [`Proof::Token`] is stamped as placed, never
    /// above it.
    #[must_use]
    pub fn new(route: impl Into<String>, version: u32, publisher: Name, proof: Proof, cause: Cause) -> RouteStamp {
        RouteStamp { route: route.into(), version, publisher, proof: proof.min(Proof::Placed), cause, hops: None }
    }

    /// The stamp saying the call's `hops`. Rule 8's second step: a router sets it only once every reader of its
    /// product takes it (this crate from 12-09's release on), since a reader before it refuses the stamp.
    #[must_use]
    pub fn with_hops(self, hops: u32) -> RouteStamp {
        RouteStamp { hops: Some(hops), ..self }
    }

    /// The stamp as [`ROUTE_METADATA_KEY`] carries it.
    #[must_use]
    pub fn to_metadata(&self) -> Vec<u8> {
        let proof = if self.proof >= Proof::Placed { Strength::Placed } else { Strength::Claimed };
        let wire = Wire {
            route: self.route.clone(),
            version: self.version,
            publisher: self.publisher.as_str().to_owned(),
            proof,
            cause: self.cause.clone(),
            hops: self.hops,
        };
        serde_json::to_vec(&wire).unwrap_or_default()
    }

    /// The stamp `bytes` carry, or why they don't read as one: a field unknown or missing, a proof other than
    /// `claimed` or `placed`, a publisher that isn't a lane's name, an empty route.
    ///
    /// # Errors
    /// Why, in words.
    pub fn from_metadata(bytes: &[u8]) -> Result<RouteStamp, String> {
        let wire: Wire = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if wire.route.is_empty() {
            return Err("no route named".to_owned());
        }
        let publisher = Name::new(&wire.publisher).map_err(|e| format!("publisher: {e}"))?;
        let proof = match wire.proof {
            Strength::Claimed => Proof::Claimed,
            Strength::Placed | Strength::Unknown => Proof::Placed,
            Strength::Token => return Err("a token's strength, which no route stamp carries".to_owned()),
        };
        Ok(RouteStamp {
            route: wire.route,
            version: wire.version,
            publisher,
            proof,
            cause: wire.cause,
            hops: wire.hops,
        })
    }
}

/// A route a call acts as: whose route, at what strength, and why it called.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Acting {
    pub route: String,
    pub version: u32,
    pub publisher: Name,
    pub proof: Proof,
    pub cause: Cause,
    /// The call's hops, as its believed stamp said them; `None` when it didn't.
    pub hops: Option<u32>,
}

/// Read a call's route stamp onto its judged `caller`: believed, as [`Subject::route`], only when the peer's code is
/// `own`, the target product's own (identifier and team); otherwise set aside and noted. `stamp` is the
/// [`ROUTE_METADATA_KEY`] bytes as the call carried them; `own` the product's own signing code, or `None` when it
/// isn't known (then nothing is believed). Pure.
pub fn read_route(caller: &mut Caller, stamp: Option<&[u8]>, own: Option<&Code>) {
    let Some(bytes) = stamp else { return };
    let stamp = match RouteStamp::from_metadata(bytes) {
        Ok(stamp) => stamp,
        Err(why) => {
            caller.noted.push((ROUTE_STAMP_MALFORMED, why));
            return;
        }
    };
    let believed = match (&caller.via.code, own) {
        (Ok(peer), Some(own)) => peer == own,
        (Ok(_) | Err(_), None) | (Err(_), Some(_)) => false,
    };
    if !believed {
        let why = match (&caller.via.code, own) {
            (_, None) => "this product's own code isn't known here".to_owned(),
            (Err(why), Some(_)) => format!("the peer's code wasn't read: {why}"),
            (Ok(peer), Some(_)) => format!("from {} ({}), not this product", peer.identifier, peer.team),
        };
        caller.noted.push((ROUTE_STAMP_NOT_BELIEVED, why));
        return;
    }
    let RouteStamp { route, version, publisher, proof, cause, hops } = stamp;
    caller.on_behalf.route = Some(Acting { route, version, publisher, proof, cause, hops });
}

impl Caller {
    /// The route this call acts as, when its stamp was believed ([`read_route`]).
    #[must_use]
    pub fn route(&self) -> Option<&Acting> {
        self.on_behalf.route.as_ref()
    }
}
