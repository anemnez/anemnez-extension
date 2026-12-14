//! A hop: a product calling another while serving a call carries that call's caller forward (CALLER.md §4 "a hop
//! carries the call it serves", §9 step iii; D m/83072; ergon:M/caller-hop).
//!
//! - **Written by the SDK's client alone.** [`Hop::of`] is what a served call's judged [`Caller`] forwards: its name at
//!   no more than [`Proof::Placed`], its principal for noting only, and the products it already passed. The SDK's
//!   client sends it as [`HOP_METADATA_KEY`] from inside the call it serves; a product never writes one by hand.
//! - **Believed only from a house product.** [`read_hop`] believes a hop only when the host judged the peer a product
//!   instance signed by the house's team ([`Source::HouseProduct`], by OU, as `with_house` reads it). Any other peer's,
//!   a CLI's included, is set aside and noted [`HOP_NOT_BELIEVED`], as a stamp from a non-presenter is. The peer stays
//!   [`Caller::via`], and is added to [`Caller::hops`].
//! - **Never above Placed, never a token.** A token binds the process that presented it, so it can't cross a hop: the
//!   name travels at the lower of its proof and Placed, and a principal is noted ([`HOP_PRINCIPAL_NOTED`]), never
//!   carried, until Prosopon has delegation (D's must hop-placed-cap).
//! - **Never a person's act.** What needs a token or a person's card refuses a hopped name by name,
//!   [`HOPPED_NOT_PRESENTED`] ([`presented`]; D's must hop-never-a-persons-act).
//! - **Bounded.** At most [`MAX_HOPS`] products; past that the hop is set aside, noted [`HOP_TOO_DEEP`], and a product
//!   met twice, the sender or the receiver itself, is noted [`HOP_LOOP`]. A hop never lends the hopping product's own standing to the call.

use serde::{Deserialize, Serialize};

use super::{Caller, Name, Proof};
use crate::peer::Code;

/// The binary gRPC metadata key a hop rides on: its JSON, as bytes.
pub const HOP_METADATA_KEY: &str = "anemnez-hop-bin";
/// A hop from a peer that isn't a house product's instance: set aside, noted.
pub const HOP_NOT_BELIEVED: &str = "hop-not-believed";
/// A hop that doesn't read as the SDK's client writes one: set aside, noted.
pub const HOP_MALFORMED: &str = "hop-malformed";
/// A hop past [`MAX_HOPS`] products: set aside, noted.
pub const HOP_TOO_DEEP: &str = "hop-too-deep";
/// A hop whose chain meets one product twice: set aside, noted.
pub const HOP_LOOP: &str = "hop-loop";
/// A hop beside a name the call already has: the hop is set aside, noted, and the name kept.
pub const HOP_BESIDE_A_NAME: &str = "hop-beside-a-name";
/// The principal a hopped name's token proved, noted and never carried: a token doesn't cross a hop.
pub const HOP_PRINCIPAL_NOTED: &str = "hop-principal-noted";
/// What needs a token or a person's card, refusing a hopped name.
pub const HOPPED_NOT_PRESENTED: &str = "hopped-not-presented";

/// The most products a call may hop through.
pub const MAX_HOPS: usize = 4;

/// How a hop's name was proven where it was judged: never a token's strength. Read before any sender writes more
/// (readers first, D m/91867): `vouched`, and any word this reader doesn't know, is read as `placed`, never refused,
/// so a newer sender's hop is still believed, at the most a hop's name carries. `token` stays malformed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Strength {
    Claimed,
    Placed,
    /// A token's strength, which no hop carries: refused as malformed, never read down.
    Token,
    /// A word this reader doesn't know, read as `placed` (E m/92272 a-new-word-stands-at-placed-or-above). That holds
    /// only while every word added to a hop's proof after this reader is at least Placed: a weaker word, added later,
    /// would be read up here, so none is ever added; a weaker strength takes `claimed`.
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireCode {
    identifier: String,
    team: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    name: String,
    proof: Strength,
    /// `iss sub` of the token the name was seated from: for the receiver's note, never its authority.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    principal: Option<String>,
    chain: Vec<WireCode>,
}

/// What a served call forwards on a call it makes.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Hop {
    pub name: Name,
    /// At most [`Proof::Placed`].
    pub proof: Proof,
    /// The principal a token proved, `iss sub`, said for the receiver to note.
    pub principal: Option<String>,
    /// The products the call already hopped through, first first.
    pub chain: Vec<Code>,
}

impl Hop {
    /// What `caller`, a served call's judged caller, forwards: `None` when it names nobody (a product's own call, or a
    /// route's, which a hop never carries), so a call made for it is the product's own.
    #[must_use]
    pub fn of(caller: &Caller) -> Option<Hop> {
        let (name, proof) = caller.on_behalf.name.clone()?;
        // Said for noting only: the token's principal, else the near Agora's vouch (Subject::vouched).
        let principal = caller.principal_at_least(Proof::Claimed).map(|p| format!("{} {}", p.iss(), p.sub()));
        Some(Hop { name, proof: proof.min(Proof::Placed), principal, chain: caller.hops.clone() })
    }

    /// The hop as [`HOP_METADATA_KEY`] carries it.
    #[must_use]
    pub fn to_metadata(&self) -> Vec<u8> {
        let proof = if self.proof >= Proof::Placed { Strength::Placed } else { Strength::Claimed };
        let chain =
            self.chain.iter().map(|c| WireCode { identifier: c.identifier.clone(), team: c.team.clone() }).collect();
        let wire = Wire { name: self.name.as_str().to_owned(), proof, principal: self.principal.clone(), chain };
        serde_json::to_vec(&wire).unwrap_or_default()
    }

    /// The hop `bytes` carry, or why they don't read as one.
    ///
    /// # Errors
    /// Why, in words: a field unknown or missing, a proof that isn't a word, a name that isn't a lane's.
    pub fn from_metadata(bytes: &[u8]) -> Result<Hop, String> {
        let wire: Wire = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        let name = Name::new(&wire.name).map_err(|e| format!("name: {e}"))?;
        let proof = match wire.proof {
            Strength::Claimed => Proof::Claimed,
            Strength::Placed | Strength::Unknown => Proof::Placed,
            Strength::Token => return Err("a token's strength, which no hop carries".to_owned()),
        };
        let chain = wire.chain.into_iter().map(|c| Code { identifier: c.identifier, team: c.team }).collect();
        Ok(Hop { name, proof, principal: wire.principal, chain })
    }
}

/// Who the host judged sent a hop.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Source {
    /// A product's instance, signed by the house's team.
    HouseProduct,
    /// Anything else, and why: another team, a CLI or a session's process, a code unread.
    Other(String),
}

/// Read a call's hop onto its judged `caller`: believed only [`Source::HouseProduct`], within [`MAX_HOPS`] and with no
/// product met twice (the sender, or `me`, this product's own code when it reads one: A to B to A is a loop at A), and
/// only when the call names nobody yet. Believed, the call names the hop's name at its proof (never above Placed), and
/// the peer joins [`Caller::hops`]; otherwise it is set aside and noted. `hop` is the [`HOP_METADATA_KEY`] bytes as
/// the call carried them. Pure.
pub fn read_hop(caller: &mut Caller, hop: Option<&[u8]>, from: &Source, me: Option<&Code>) {
    let Some(bytes) = hop else { return };
    let hop = match Hop::from_metadata(bytes) {
        Ok(hop) => hop,
        Err(why) => return caller.noted.push((HOP_MALFORMED, why)),
    };
    let peer = match (from, &caller.via.code) {
        (Source::HouseProduct, Ok(peer)) => peer.clone(),
        (Source::HouseProduct, Err(why)) => {
            return caller.noted.push((HOP_NOT_BELIEVED, format!("the peer's code wasn't read: {why}")));
        }
        (Source::Other(why), _) => return caller.noted.push((HOP_NOT_BELIEVED, why.clone())),
    };
    if let Some((name, _)) = &caller.on_behalf.name {
        let why = format!("the call already names {}; the hop's {} is set aside", name.as_str(), hop.name.as_str());
        return caller.noted.push((HOP_BESIDE_A_NAME, why));
    }
    if let Some(twice) = [Some(&peer), me].into_iter().flatten().find(|one| hop.chain.contains(one)) {
        return caller.noted.push((HOP_LOOP, format!("{} ({}) is met twice", twice.identifier, twice.team)));
    }
    let mut chain = hop.chain;
    chain.push(peer);
    if chain.len() > MAX_HOPS {
        let why = format!("{} products, past {MAX_HOPS}", chain.len());
        return caller.noted.push((HOP_TOO_DEEP, why));
    }
    if let Some(principal) = hop.principal {
        caller.noted.push((HOP_PRINCIPAL_NOTED, principal));
    }
    caller.on_behalf.name = Some((hop.name, hop.proof.min(Proof::Placed)));
    caller.hops = chain;
}

/// A hopped name asked for what only the caller itself presents: a token, or a person's card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hopped {
    pub name: Option<Name>,
    pub through: Vec<Code>,
}

impl Hopped {
    #[must_use]
    pub fn name(&self) -> &'static str {
        HOPPED_NOT_PRESENTED
    }
}

impl std::fmt::Display for Hopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let through: Vec<&str> = self.through.iter().map(|c| c.identifier.as_str()).collect();
        let who = self.name.as_ref().map_or("the call", Name::as_str);
        write!(
            f,
            "{HOPPED_NOT_PRESENTED}: {who} reached this call through {}, and a token or a person's card is read only from \
             the caller itself: make this call from {who}'s own session",
            through.join(", ")
        )
    }
}

impl std::error::Error for Hopped {}

/// Whether `caller` came as itself, so a method that needs a token or a person's card may read it: a hopped call is
/// refused [`HOPPED_NOT_PRESENTED`], never taken as placed (D's must hop-never-a-persons-act).
///
/// # Errors
/// [`Hopped`], when the call came through a hop.
pub fn presented(caller: &Caller) -> Result<(), Hopped> {
    if caller.hops.is_empty() {
        return Ok(());
    }
    Err(Hopped { name: caller.on_behalf.name.as_ref().map(|(n, _)| n.clone()), through: caller.hops.clone() })
}
