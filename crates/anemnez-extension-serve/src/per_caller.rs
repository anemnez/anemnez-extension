//! What each caller is shown and what it is admitted on the API plane, from the kernel's one function,
//! [`visible::judge`] (CONTRACT.md `shown-is-the-admission`; ergon:M/faces-visible-per-caller head 2, D m/90681).
//!
//! A product that answers per caller hands its grants to [`Describe::per_caller`](crate::Describe::per_caller). The
//! descriptor's offered methods and those grants become one [`Visible`], which both the plane and Describe hold: the
//! plane admits a call to an offered method by it, and Describe answers what the caller would be admitted to by it. A
//! caller's [`Party`] is read once per call, by [`party`], from how the call arrived, so the two never sort callers
//! apart. Neither re-derives what is shown: each asks [`Visible::judge`].
//!
//! - **shown-is-the-admission:** a method hidden from a caller and named anyway is refused by the plane with the why
//!   Describe hides it with (`not-for-agent`, `not-for-owner`, `not-for-product`, `not-listed`, `denied-by-default`,
//!   `denied-by-grant`), each a plane refusal that says its fix.
//! - **a-change-is-told:** Describe says the grants' generation it read (`grants_generation`), read before any method is
//!   judged, so a face asks again when it moves. [`NoGrants`](anemnez_extension::visible::NoGrants) never moves it.
//! - **unread-grants-hide-nothing-silently:** grants that couldn't be read show and admit a method as ASK at most, its
//!   why `grants-unread`, on Describe and on the call alike ([`HeldTo`]).
//! - **a-hidden-verb-says-whose-it-is:** Describe lists only what the caller is shown, unless the call sets
//!   [`HIDDEN_METADATA_KEY`]: then every offered method, a hidden one with its why.
//!
//! Consent, a person's signed loosening, isn't read in this cut (D m/90681): a grant only tightens.

use std::sync::Arc;

use anemnez_extension::caller::{Caller, Principal};
use anemnez_extension::descriptor::DescriptorRefusal;
use anemnez_extension::options::{MethodOptions, Permission};
use anemnez_extension::peer::Role;
use anemnez_extension::visible::{Grants, Judged, Party, judge};

/// The metadata a Describe call sets (any value) to read the methods it isn't shown too, each with why it is hidden
/// (a-hidden-verb-says-whose-it-is). Without it, Describe lists the shown methods alone.
pub const HIDDEN_METADATA_KEY: &str = "anemnez-describe-hidden";

/// A product's offered methods and its grants: the one place a caller's view of them is judged, held by the plane and
/// by Describe alike. Cheap to clone.
#[derive(Clone)]
pub struct Visible {
    /// The admitted descriptor's offered methods, in its order, each with its options.
    methods: Arc<Vec<(String, MethodOptions)>>,
    grants: Arc<dyn Grants>,
}

impl std::fmt::Debug for Visible {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let paths: Vec<&str> = self.methods.iter().map(|(path, _)| path.as_str()).collect();
        f.debug_struct("Visible").field("methods", &paths).finish_non_exhaustive()
    }
}

impl Visible {
    /// The offered methods of the encoded `FileDescriptorSet`, judged with `grants`.
    ///
    /// # Errors
    /// The descriptor's refusals, when `check_descriptor` doesn't admit it: with no offered methods every answer would
    /// be empty, which reads as "not per caller" (D m/15110). It is refused instead, never defaulted.
    pub fn of(file_descriptor_set: &[u8], grants: Arc<dyn Grants>) -> Result<Visible, Vec<DescriptorRefusal>> {
        let methods = anemnez_extension::descriptor::check_descriptor(file_descriptor_set)?
            .into_iter()
            .map(|method| (method.path, method.options))
            .collect();
        Ok(Visible { methods: Arc::new(methods), grants })
    }

    /// The grants' generation now.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.grants.generation()
    }

    /// How `party`, calling for `principal`, sees the offered method at `path`: `None` for a path the descriptor
    /// doesn't offer (the contract's own faces, another descriptor's methods), which this doesn't judge.
    #[must_use]
    pub fn judge(&self, party: Party, principal: Option<&Principal>, path: &str) -> Option<Judged> {
        let (_, options) = self.methods.iter().find(|(offered, _)| offered == path)?;
        Some(judge(options, party, self.grants.granted(party, principal, path)))
    }

    /// Every offered method as `party`, calling for `principal`, sees it, in the descriptor's order, and the grants'
    /// generation read before the first was judged: an answer may be newer than the generation it says, never older.
    #[must_use]
    pub fn every(&self, party: Party, principal: Option<&Principal>) -> (u64, Vec<(&str, Judged)>) {
        let generation = self.generation();
        let judged = self
            .methods
            .iter()
            .filter_map(|(path, _)| self.judge(party, principal, path).map(|judged| (path.as_str(), judged)))
            .collect();
        (generation, judged)
    }
}

/// Who makes a call, from how it arrived (D m/90681): the one sorting of callers the plane and Describe both read.
///
/// - A caller the plane admitted as a product, by its method's allow-list (`product`), is [`Party::Product`].
/// - A carried call (Aegis's peer), or one carrying a caller's stamp (Agora's, the only one believed), is
///   [`Party::Agent`].
/// - Any other local peer, unstamped, is [`Party::Owner`].
/// - fabricd and a house reader, which reach the contract's faces alone, and a connection no accept judged, are none:
///   they are judged by no method's callers, and Describe answers them nothing per caller.
#[must_use]
pub fn party(role: Option<Role>, stamped: bool, product: bool) -> Option<Party> {
    match role? {
        Role::Fabricd | Role::HouseReader => None,
        _ if product => Some(Party::Product),
        Role::Carried => Some(Party::Agent),
        _ if stamped => Some(Party::Agent),
        // Every other local role, one added later included, is the owner's only when unstamped.
        _ => Some(Party::Owner),
    }
}

/// The principal a call is made for, as the judged caller on it says (`Caller::on_behalf`), when the SDK's admission
/// put one there: `None` otherwise, and when no token proved one.
#[must_use]
pub fn principal_of(extensions: &http::Extensions) -> Option<&Principal> {
    extensions.get::<Caller>().and_then(|caller| caller.on_behalf.principal.as_ref())
}

/// What the plane admitted a call to an offered method at, on the request for the product's handler (read it with
/// `request.extensions().get::<HeldTo>()`): an [`Permission::Ask`] is admitted and then asks, and `why` says
/// `grants-unread` when the grants couldn't be read. Present only on a per-caller product's calls to its own methods.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct HeldTo {
    pub party: Party,
    pub permission: Permission,
    /// Empty, or `grants-unread`.
    pub why: &'static str,
}

#[cfg(test)]
#[path = "per_caller_tests.rs"]
mod tests;
