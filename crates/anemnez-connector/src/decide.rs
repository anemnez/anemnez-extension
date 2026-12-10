//! decide: may this call go out, and through which binding (CONNECTOR.md §6a, §6d; approved by D m/66083).
//!
//! Pure over what the host hands in: the judged caller, the method, its target, consent's answer for (caller,
//! capability, target), the bindings, and facts the host read from the arguments (which text fields they carry, whether
//! a title matched the binding's anchored pattern, whether a person's act rode along). Iris never sees a token and
//! this never calls consent. A refusal names every unmet precondition with its fix and whose it is (rule 15).

/// How the caller was judged (`caller::judge`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strength {
    Verified,
    Claimed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caller {
    /// The Ladon registry the caller acts in (`personal`, `work`).
    pub registry: String,
    pub strength: Strength,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Read,
    Write,
    /// A merge: a person's act where the binding's policy says so.
    Merge,
    /// Mapping a vendor user to a person: a person's act always (github INIT §3b, D m/9).
    MapPerson,
}

impl Kind {
    fn writes(self) -> bool {
        match self {
            Kind::Read => false,
            Kind::Write | Kind::Merge | Kind::MapPerson => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Method {
    pub name: String,
    pub capability: String,
    pub kind: Kind,
}

/// A call's target: the vendor's host and the owner (github) or project (jira) it acts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub host: String,
    pub owner: String,
}

/// anemnez-consent's answer for (caller, capability, target).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Consent {
    Allow { grant: String },
    Ask { card: String },
    Deny,
}

/// The registry whose writes need a verified caller (github INIT §3d).
pub const WORK_REGISTRY: &str = "work";

/// One binding, as `accounts.toml` was loaded and checked (§6a).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub id: String,
    pub host: String,
    /// The owners or projects it reaches, case-folded.
    pub scope: Vec<String>,
    /// Read from the credential's reference, never stated twice.
    pub registry: String,
    /// The vendor-bound text fields it allows (D's [mirror-opts-in-to-words]); none by default.
    pub words: Vec<String>,
    /// The policy has a `title_pattern`.
    pub title_rule: bool,
    /// The policy says a merge is a person's act.
    pub merge_by_person: bool,
}

/// What the host read from the call's arguments.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Args {
    /// The vendor-bound text fields the call carries (jira's `outcome`, `why`).
    pub fields: Vec<String>,
    /// Whether the title matched the binding's pattern: `None` when the call has no title.
    pub title_matches: Option<bool>,
    /// A person's act (an answered Iris card) rides with the call.
    pub person_act: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request<'a> {
    pub caller: Caller,
    pub method: Method,
    pub target: Target,
    pub consent: Consent,
    pub bindings: &'a [Binding],
    pub args: Args,
}

/// One unmet precondition (§6d's table).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unmet {
    NoGrant {
        capability: String,
        resource: String,
    },
    GrantAsks {
        card: String,
    },
    NoBinding {
        host: String,
        owner: String,
    },
    /// Two bindings reach the target: never decided by order. `load` refuses it at load for one target; a chat adapter
    /// (`load_per_bot`, where two agents' bots may share a chat) hands decide only the caller's own bot's bindings, so
    /// here it is one bot bound twice to the target.
    TwoBindings {
        ids: Vec<String>,
    },
    CrossesRegistry {
        binding: String,
        caller_registry: String,
    },
    NeedsVerified {
        binding: String,
    },
    TitleUnmatched {
        binding: String,
    },
    /// A write through a binding with a `title_pattern` that the host never checked: fail closed (D m/66444).
    TitleUnchecked {
        binding: String,
    },
    PersonActOnly {
        method: String,
    },
    WordsNotAllowed {
        fields: Vec<String>,
    },
}

impl Unmet {
    /// What fixes it.
    pub fn fix(&self) -> String {
        match self {
            Unmet::NoGrant { capability, resource } => format!("ask the person: iris raise {capability} {resource}"),
            Unmet::GrantAsks { card } => format!("the person answers card {card}"),
            Unmet::NoBinding { host, owner } => {
                format!("no credential serves {host}/{owner}: a person adds a binding in accounts.toml")
            }
            Unmet::TwoBindings { ids } => format!(
                "bindings {} both reach the target: a person narrows their scopes so one does (for a chat adapter, one \
                 bot is bound twice here: take one binding out)",
                ids.join(", ")
            ),
            Unmet::CrossesRegistry { binding, caller_registry } => {
                format!("binding {binding} is outside the {caller_registry} registry: refused by design")
            }
            Unmet::NeedsVerified { binding } => {
                format!("a write through {binding} needs a verified principal (Agora, Prosopon); until then refused")
            }
            Unmet::TitleUnmatched { binding } => format!("the title must match {binding}'s title_pattern"),
            Unmet::TitleUnchecked { binding } => {
                format!("the host didn't check the title against {binding}'s title_pattern: the extension's bug")
            }
            Unmet::PersonActOnly { method } => format!("{method} is a person's act: the person answers its card"),
            Unmet::WordsNotAllowed { fields } => format!(
                "the binding doesn't allow {} to reach the vendor: its owner lists them in words, or drop them",
                fields.join(", ")
            ),
        }
    }

    /// Whose act the fix is.
    pub fn whose(&self) -> &'static str {
        match self {
            Unmet::NoGrant { .. }
            | Unmet::GrantAsks { .. }
            | Unmet::NoBinding { .. }
            | Unmet::TwoBindings { .. }
            | Unmet::PersonActOnly { .. } => "the person",
            Unmet::CrossesRegistry { .. } => "none: by design",
            Unmet::NeedsVerified { .. } => "I and M (verified principals)",
            Unmet::TitleUnmatched { .. } => "the caller",
            Unmet::TitleUnchecked { .. } => "the extension's host",
            Unmet::WordsNotAllowed { .. } => "the binding's owner, or the caller",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Out through `binding`, under consent's `grant`, carrying `fields` (always a subset of the binding's words).
    Allow { binding: String, grant: String, fields: Vec<String> },
    /// Every unmet precondition, never just the first; never empty.
    Refuse(Vec<Unmet>),
}

/// The bindings whose scope holds `target`.
pub fn bindings_for<'a>(bindings: &'a [Binding], target: &Target) -> Vec<&'a Binding> {
    let owner = target.owner.to_ascii_lowercase();
    bindings.iter().filter(|b| b.host == target.host && b.scope.contains(&owner)).collect()
}

/// The decision (§6d).
pub fn decide(request: &Request<'_>) -> Decision {
    let mut unmet = Vec::new();
    let grant = match &request.consent {
        Consent::Allow { grant } => Some(grant.clone()),
        Consent::Ask { card } => {
            unmet.push(Unmet::GrantAsks { card: card.clone() });
            None
        }
        Consent::Deny => {
            unmet.push(Unmet::NoGrant {
                capability: request.method.capability.clone(),
                resource: format!("{}/{}", request.target.host, request.target.owner),
            });
            None
        }
    };
    let kind = request.method.kind;
    if kind == Kind::MapPerson && !request.args.person_act {
        unmet.push(Unmet::PersonActOnly { method: request.method.name.clone() });
    }
    let found = bindings_for(request.bindings, &request.target);
    let binding = match found.as_slice() {
        [] => {
            unmet.push(Unmet::NoBinding { host: request.target.host.clone(), owner: request.target.owner.clone() });
            None
        }
        [one] => Some(*one),
        [_, _, ..] => {
            unmet.push(Unmet::TwoBindings { ids: found.iter().map(|b| b.id.clone()).collect() });
            None
        }
    };
    if let Some(b) = binding {
        if b.registry != request.caller.registry {
            unmet.push(Unmet::CrossesRegistry {
                binding: b.id.clone(),
                caller_registry: request.caller.registry.clone(),
            });
        }
        if kind.writes() && b.registry == WORK_REGISTRY && request.caller.strength == Strength::Claimed {
            unmet.push(Unmet::NeedsVerified { binding: b.id.clone() });
        }
        if kind.writes() && b.title_rule && request.args.title_matches == Some(false) {
            unmet.push(Unmet::TitleUnmatched { binding: b.id.clone() });
        }
        if kind.writes() && b.title_rule && request.args.title_matches.is_none() {
            unmet.push(Unmet::TitleUnchecked { binding: b.id.clone() });
        }
        if kind == Kind::Merge && b.merge_by_person && !request.args.person_act {
            unmet.push(Unmet::PersonActOnly { method: request.method.name.clone() });
        }
        let off: Vec<String> = request.args.fields.iter().filter(|f| !b.words.contains(f)).cloned().collect();
        if !off.is_empty() {
            unmet.push(Unmet::WordsNotAllowed { fields: off });
        }
    }
    match (binding, grant) {
        (Some(b), Some(grant)) if unmet.is_empty() => {
            Decision::Allow { binding: b.id.clone(), grant, fields: request.args.fields.clone() }
        }
        (Some(_) | None, Some(_) | None) => Decision::Refuse(unmet),
    }
}

/// Why a set of bindings can't be loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BindingError {
    DuplicateId {
        id: String,
    },
    /// A host or scope entry not in lowercase: one form, so matching and overlap compare the same (D m/66444).
    NotLowercase {
        id: String,
        entry: String,
    },
    EmptyScope {
        id: String,
    },
    /// Two bindings reach the same owner on the same host (§6a: one binding per target).
    Overlap {
        a: String,
        b: String,
        host: String,
        owner: String,
    },
}

/// The load-time checks every adapter runs on its bindings (§6a), after anemnez-config's parse: two bindings reaching
/// one owner on one host overlap, whoever's they are, since [`decide`] picks a binding by its target.
pub fn check_bindings(bindings: &[Binding]) -> Result<(), BindingError> {
    check_bindings_by(bindings, |_, _| true)
}

/// [`check_bindings`], with overlap judged only between two bindings `same` pairs. A chat adapter picks the caller's own
/// bot, never a binding by target (CHAT.md §2; D m/78188), so two agents' bots may share a chat: its overlap is judged
/// per bot, and `same` says whether two bindings are one bot.
pub fn check_bindings_by(bindings: &[Binding], same: impl Fn(&Binding, &Binding) -> bool) -> Result<(), BindingError> {
    for (i, a) in bindings.iter().enumerate() {
        if a.scope.is_empty() {
            return Err(BindingError::EmptyScope { id: a.id.clone() });
        }
        if let Some(entry) = std::iter::once(&a.host).chain(&a.scope).find(|e| e.to_ascii_lowercase() != **e) {
            return Err(BindingError::NotLowercase { id: a.id.clone(), entry: entry.clone() });
        }
        for b in &bindings[i + 1..] {
            if a.id == b.id {
                return Err(BindingError::DuplicateId { id: a.id.clone() });
            }
            if a.host == b.host
                && same(a, b)
                && let Some(owner) = a.scope.iter().find(|s| b.scope.contains(s))
            {
                return Err(BindingError::Overlap {
                    a: a.id.clone(),
                    b: b.id.clone(),
                    host: a.host.clone(),
                    owner: owner.clone(),
                });
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "decide_tests.rs"]
mod tests;
