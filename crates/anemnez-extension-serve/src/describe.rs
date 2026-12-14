//! Describe: the extension's descriptor, served by the extension itself
//! (CONTRACT.md `#a-product-describes-itself-from-its-idl`), and what each caller is shown of it
//! (`describe-answers-per-caller`).
//!
//! The descriptor is the extension's own `FileDescriptorSet`, as its build emits it
//! (`tonic_build::configure().file_descriptor_set_path(..)`), with its SHA-256 so a caller
//! re-fetches only when it changes. The reply is the kernel's `describe::reply`, so this face and
//! every product serving Describe itself answer alike (CONTRACT.md `#one-describe-reply-for-every-product`).
//!
//! A product that answers per caller hands [`Describe::per_caller`] its grants. What each caller is shown is then
//! judged by the kernel's `visible::judge` through [`Visible`], the same judgment the API plane admits its calls by
//! (`shown-is-the-admission`), from the caller's party as the plane reads it ([`crate::per_caller::party`]): the
//! methods it would be admitted to, in the descriptor's order, and with [`HIDDEN_METADATA_KEY`] set, every offered
//! method, a hidden one with its why. The reply says the grants' generation it read (`grants_generation`), so a face
//! tells its caller when that moves. The digest stays the descriptor's alone, and fabricd's peer, which has no
//! principal, always gets the list empty and no generation.

use std::sync::Arc;

use anemnez_extension::describe::Seen;
use anemnez_extension::descriptor::DescriptorRefusal;
use anemnez_extension::mcp::STAMP_METADATA_KEY;
use anemnez_extension::visible::{Grants, Judged};

use crate::per_caller::{HIDDEN_METADATA_KEY, Visible, party, principal_of};
use crate::{judged, pb};

/// The `Describe` service over one descriptor.
#[derive(Clone)]
pub struct Describe {
    reply: pb::DescribeReply,
    /// The offered methods and the product's grants, set by [`Describe::per_caller`]: the one judgment Describe and
    /// the plane both read.
    visible: Option<Visible>,
}

impl Describe {
    /// The encoded `FileDescriptorSet` it serves.
    #[must_use]
    pub fn descriptor(&self) -> &[u8] {
        &self.reply.file_descriptor_set
    }

    /// The service for an encoded `FileDescriptorSet`, answering every caller alike (an empty `shown`).
    pub fn new(file_descriptor_set: Vec<u8>) -> Describe {
        let reply = anemnez_extension::describe::reply(file_descriptor_set);
        let reply = pb::DescribeReply {
            file_descriptor_set: reply.file_descriptor_set,
            digest: reply.digest,
            shown: Vec::new(),
            registry: None,
            // The answering instance's id (field 5) is said by the SDK's job host once it serves Jobs (M,
            // ergon:M/jobs-host); built against the published kernel, this names no field it lacks.
            ..Default::default()
        };
        Describe { reply, visible: None }
    }

    /// The same service, answering each caller what it is shown of the descriptor's offered methods, judged by
    /// `visible::judge` with `grants`; and, served by [`serve`](crate::serve::serve), the API plane admitting each
    /// call to an offered method by the same judgment (`shown-is-the-admission`). fabricd's peer is never judged: it
    /// gets the list empty.
    ///
    /// # Errors
    /// The descriptor's refusals, when `check_descriptor` doesn't admit it: a per-caller answer is judged over the
    /// offered methods, so one with no admitted descriptor would come out empty and read as "show everything"
    /// (D m/15110). It is refused here instead, never defaulted.
    pub fn per_caller(self, grants: Arc<dyn Grants>) -> Result<Describe, Vec<DescriptorRefusal>> {
        let visible = Visible::of(&self.reply.file_descriptor_set, grants)?;
        Ok(Describe { visible: Some(visible), ..self })
    }

    /// The judgment its per-caller answer reads, for the plane to admit by: `None` when it answers every caller alike.
    #[must_use]
    pub fn visible(&self) -> Option<&Visible> {
        self.visible.as_ref()
    }

    /// The same service, serving the product's event registry beside its descriptor (CONTRACT.md §1a): `entries` are
    /// the `hydramq.registry.entry` messages its build wrote, one per kind, in its order. They are checked with the
    /// descriptor once, here (`described::registry_of`), each entry's `causes` filled from the methods, and the digest
    /// moved to cover them. The same bytes then answer every caller for the life of the process.
    ///
    /// # Errors
    /// Every refusal `check_described` finds: a product with a bad registry doesn't serve, as one with a bad
    /// descriptor doesn't.
    pub fn with_registry(mut self, entries: Vec<Vec<u8>>) -> Result<Describe, Vec<DescriptorRefusal>> {
        let fds = &self.reply.file_descriptor_set;
        let registry = anemnez_extension::described::registry_of(fds, entries)?;
        self.reply.digest = anemnez_extension::describe::digest_of(fds, Some(&registry));
        self.reply.registry = Some(pb::EventRegistry { entries: registry.entries });
        Ok(self)
    }

    /// The descriptor's SHA-256, lowercase hex: with a registry, the reply's digest over both.
    pub fn digest(&self) -> &str {
        &self.reply.digest
    }

    /// The same service, saying `run` as this serve's run (field 6, D m/87690): the run the SDK minted for this process,
    /// which a park on a per-run kind (STARTED) compares with the run its fact carries. It is outside the digest, so a
    /// caller holding the descriptor by digest still reads it fresh. Empty says no run, never this run.
    #[must_use]
    pub fn with_run(mut self, run: impl Into<String>) -> Describe {
        self.reply.run = run.into();
        self
    }

    /// The run this service says ([`Describe::with_run`]); empty when none was handed.
    #[must_use]
    pub fn run(&self) -> &str {
        &self.reply.run
    }
}

/// The kernel's entry as the generated type, field for field.
fn wire(entry: anemnez_extension::describe::MethodShown) -> pb::MethodShown {
    let seen = entry.seen.map(|seen| match seen {
        Seen::Hidden(_) => pb::method_shown::Seen::Hidden(pb::Hidden {}),
        Seen::Shown(s) => pb::method_shown::Seen::Shown(pb::Shown { presence: s.presence, permission: s.permission }),
    });
    pb::MethodShown { path: entry.path, seen, why: entry.why }
}

#[tonic::async_trait]
impl pb::describe_server::Describe for Describe {
    async fn get(
        &self,
        request: tonic::Request<pb::DescribeRequest>,
    ) -> Result<tonic::Response<pb::DescribeReply>, tonic::Status> {
        let mut reply = self.reply.clone();
        let role = judged(&request).map(|j| j.role);
        let stamped = request.metadata().contains_key(STAMP_METADATA_KEY);
        // A Describe call is never a product method's, so no allow-list admitted it as a product.
        if let (Some(visible), Some(party)) = (&self.visible, party(role, stamped, false)) {
            let hidden_too = request.metadata().contains_key(HIDDEN_METADATA_KEY);
            let (generation, every) = visible.every(party, principal_of(request.extensions()));
            reply.grants_generation = Some(generation);
            reply.shown = every
                .into_iter()
                .filter(|(_, seen)| hidden_too || matches!(seen, Judged::Shown { .. }))
                .map(|(path, seen)| wire(seen.entry(path)))
                .collect();
        }
        Ok(tonic::Response::new(reply))
    }
}
