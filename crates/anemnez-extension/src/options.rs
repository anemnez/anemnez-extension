//! The options an extension writes on its methods and services (CONTRACT.md
//! `#a-product-describes-itself-from-its-idl`), as plain Rust values.

use serde::{Deserialize, Serialize};

/// What a call does (D, 2026-11-07); `person_act` is orthogonal (who confirms, not what happens).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[non_exhaustive]
pub enum Effect {
    /// Changes nothing.
    Read,
    /// Changes state this product owns and stores, visible in its data afterwards.
    Write,
    /// Causes something outside the call's own data: runs a gate, sends a notification, moves a
    /// channel, starts a process.
    Act,
}

/// How prominently a caller's tool surface lists a method (Substrate's four tiers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Presence {
    Full,
    Minimal,
    Index,
    Hidden,
}

/// The extension's suggested permission, read by an agent with no grant of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Permission {
    Allow,
    Ask,
    Deny,
}

impl Presence {
    /// Its number in the options proto's `Presence` (the decoder in `descriptor` reads the same numbers back).
    #[must_use]
    pub fn wire(self) -> i32 {
        match self {
            Presence::Full => 1,
            Presence::Minimal => 2,
            Presence::Index => 3,
            Presence::Hidden => 4,
        }
    }

    /// The `Presence` numbered `n` in the options proto, or `None` (unspecified, or a number this build doesn't know).
    #[must_use]
    pub fn from_wire(n: i32) -> Option<Presence> {
        [Presence::Full, Presence::Minimal, Presence::Index, Presence::Hidden].into_iter().find(|p| p.wire() == n)
    }
}

impl Permission {
    /// Its number in the options proto's `Permission`.
    #[must_use]
    pub fn wire(self) -> i32 {
        match self {
            Permission::Allow => 1,
            Permission::Ask => 2,
            Permission::Deny => 3,
        }
    }

    /// The `Permission` numbered `n` in the options proto, or `None`.
    #[must_use]
    pub fn from_wire(n: i32) -> Option<Permission> {
        [Permission::Allow, Permission::Ask, Permission::Deny].into_iter().find(|p| p.wire() == n)
    }
}

/// Who may call a method. Only `Agent` methods get an agent face (Lua, MCP).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Callers {
    Agent,
    Product,
    Owner,
}

/// For state that outlives one call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Session {
    /// Answers a session id.
    Opens,
    /// Takes one.
    Within,
    /// Takes one, and ends it.
    Closes,
}

/// Where a cursor means something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CursorScope {
    /// The events are replicated: a cursor resumes at any instance.
    Swarm,
    /// A cursor carries its issuing instance and is refused elsewhere (`cursor-not-mine`).
    Instance,
}

/// What a product's service declares of itself (`anemnez_service`): the contract it serves and its
/// version, where its cursors mean something, how deep its health parts nest, and how many events
/// it keeps. A bridge reads it with [`crate::descriptor::services_of`] (every contract) or [`crate::descriptor::own_of`]: the contract is the
/// namespace agents see, and the version is what a caller's required range is checked against.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ServiceOptions {
    /// The contract served: the namespace agents see (`herald`).
    pub contract: String,
    /// Its version, `MAJOR.MINOR.PATCH`.
    pub version: String,
    /// Where a cursor means something.
    pub cursor_scope: CursorScope,
    /// How deep health parts nest.
    pub parts_depth: u32,
    /// How many events it keeps.
    pub events_kept: u32,
    /// What the product is to an agent working beside it, and how to learn the rest (ORIENTATION.md
    /// `#guidance-is-a-service-option`): byte-stable per build, naming no state. Empty says nothing yet.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub guidance: String,
    /// A contract written to be served by many products (forge.v1), beside the product's own: it names no
    /// namespace and carries none of the product's own options (CONTRACT.md `#one-describe-serves-several-contracts`).
    /// False, the default, is the product's own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared: bool,
    /// The product runs routes and serves `Routes` (events.proto; ROUTER-WIRE §6): its flattened face lists the
    /// [`crate::mcp::ROUTES_TOOL`]. The product's own option. False, the default, lists none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub routes_served: bool,
    /// The product serves its configuration capability, `Config` (config.proto; anemnez-service CONFIG_STANDARD
    /// §2c): its flattened face lists the [`crate::mcp::CONFIG_SET_TOOL`]. The product's own option. False, the
    /// default, lists none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub config_served: bool,
    /// The product holds its own long calls as jobs, serving `Jobs` (jobs.proto; CONTRACT.md §7, D m/87209): a face
    /// starts a long method's job there and holds none itself. The product's own option. False, the default, leaves
    /// the face holding the job, as before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub jobs_served: bool,
    /// The product serves its instances' own logs, `Logs` (logs.proto; CONTRACT.md §2b, D m/87899): a face asks the
    /// instance first and reads its files only when it doesn't answer. The product's own option. False, the default,
    /// leaves a face reading the files on this host.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub logs_served: bool,
    /// The product serves what its instances' stores hold, `Resources` (resources.proto; CONTRACT.md §2c, D m/90577):
    /// a face asks the instance for `resources usage`. The product's own option. False, the default, leaves no face
    /// for it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resources_served: bool,
    /// A shared contract whose methods flatten without its contract's prefix (D m/99508): only the SDK's Manage
    /// ([`crate::descriptor::UNPREFIXED_SERVICE`]), so its shared verbs read the same on every product and face.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unprefixed: bool,
}

/// The most characters a product's guidance may hold (`guidance-too-long`).
pub const GUIDANCE_MAX_CHARS: usize = 1_200;
/// The most characters guidance's first line, its summary, may hold (`guidance-summary-too-long`).
pub const GUIDANCE_SUMMARY_MAX_CHARS: usize = 160;
/// The most characters an orient's reply text may hold: the product's own cap, cut with a pointer to the rest
/// (ORIENTATION.md §2, AGENTIC_EXPERIENCE.md AX6). Its `result` is a count, `bound: 1`, one reply (K m/31487).
pub const ORIENT_TEXT_MAX: usize = 1_500;

/// Read as a reply count, it was never one: an orient states `bound: 1` ([`ORIENT_TEXT_MAX`] is its text's cap).
#[deprecated(note = "an orient's result is bound: 1; its text's cap is ORIENT_TEXT_MAX")]
pub const ORIENT_BOUND_MAX: u32 = 1_500;

impl ServiceOptions {
    /// The guidance's summary: its first line, split by rule and never by finding a sentence's end, so it is
    /// byte-stable (C). What a caller shows at Minimal. Empty when there is no guidance.
    #[must_use]
    pub fn summary(&self) -> &str {
        self.guidance.lines().next().unwrap_or_default()
    }
}

/// How a method's result comes back: a collection is a cursor or capped, never unbounded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResultShape {
    Cursor,
    Bound(u32),
    One,
}

/// Where a call goes. Non-exhaustive: a router matching it handles a variant it doesn't know as [`Route::Unknown`]
/// does, refusing the call by name, never routing it another way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Route {
    /// The instance leading this election group.
    Leader(String),
    /// This host's instance first.
    #[default]
    LocalFirst,
    Any,
    /// The instance holding this call's `key` in `group`: one leader per key. `key` names a
    /// top-level string field of the method's input ([`check_route_key`] at connect); the bridge
    /// resolves its value's holder on every call, and refuses an empty value with
    /// [`crate::refusal::NO_KEY`].
    Keyed {
        group: String,
        key: String,
    },
    /// This host's instance, or the node the caller's address pins (D m/22425): the only route a pin is taken on.
    Node,
    /// Keyed through a residency fact first: the holder of `key`'s resident in `group`, read through `via`
    /// (D m/22509). `key` is checked at connect as [`Route::Keyed`]'s is.
    KeyedVia {
        group: String,
        key: String,
        via: String,
    },
    /// A route the descriptor declared in a variant this build doesn't know: a newer product's. The call is refused
    /// [`crate::refusal::ROUTE_UNKNOWN`], naming the method, never sent local-first or anywhere (D m/22441).
    Unknown,
}

impl Route {
    /// The key field a keyed route reads, for either keyed variant.
    #[must_use]
    pub fn key(&self) -> Option<&str> {
        match self {
            Route::Keyed { key, .. } | Route::KeyedVia { key, .. } => Some(key),
            _ => None,
        }
    }
}

/// The field a keyed route reads its key from, as [`check_route_key`] found it: the name, and the
/// field number, so a bridge reading wire bytes finds the key without decoding the whole call.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct RouteKey {
    pub name: String,
    pub number: i32,
}

/// Why a keyed route's descriptor is refused at connect. Each names the method's input message and
/// the key, so the product's author knows what to fix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteKeyRefusal {
    /// The input message has no top-level field by that name. Nested paths are not supported yet.
    NoSuchField { message: String, key: String },
    /// The field is not a string.
    NotAString { message: String, key: String },
    /// The field is repeated: a call must carry exactly one key.
    Repeated { message: String, key: String },
}

impl std::fmt::Display for RouteKeyRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RouteKeyRefusal::NoSuchField { message, key } => {
                write!(f, "route key '{key}' is not a top-level field of {message}")
            }
            RouteKeyRefusal::NotAString { message, key } => {
                write!(f, "route key '{key}' of {message} is not a string")
            }
            RouteKeyRefusal::Repeated { message, key } => {
                write!(f, "route key '{key}' of {message} is repeated")
            }
        }
    }
}

impl std::error::Error for RouteKeyRefusal {}

/// The connect-time check for a keyed route (CONTRACT.md `#a-keyed-route-names-a-string-field`): `key`
/// must be a top-level, non-repeated string field of the method's `input` message. proto3 has no
/// `required`, so a present-but-empty key is the bridge's refusal per call, not this one's. One pure
/// function, so every bridge refuses a descriptor alike.
pub fn check_route_key(input: &prost_types::DescriptorProto, key: &str) -> Result<RouteKey, RouteKeyRefusal> {
    use prost_types::field_descriptor_proto::{Label, Type};
    let message = input.name().to_owned();
    let field = input
        .field
        .iter()
        .find(|f| f.name() == key)
        .ok_or_else(|| RouteKeyRefusal::NoSuchField { message: message.clone(), key: key.to_owned() })?;
    if field.r#type() != Type::String {
        return Err(RouteKeyRefusal::NotAString { message, key: key.to_owned() });
    }
    if field.label() == Label::Repeated {
        return Err(RouteKeyRefusal::Repeated { message, key: key.to_owned() });
    }
    Ok(RouteKey { name: key.to_owned(), number: field.number() })
}

/// One worked call: the method's request as a JSON argument object, and a one-line caption. A bridge
/// type-checks `args_json` against the method's parameters and renders it its own way (Lua, JSON).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Example {
    pub args_json: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub caption: String,
}

impl Example {
    pub fn new(args_json: impl Into<String>, caption: impl Into<String>) -> Example {
        Example { args_json: args_json.into(), caption: caption.into() }
    }
}

/// Everything written on one method. `#[non_exhaustive]`, so a new option is a minor release
/// rather than a break for every bridge (D): build one with [`MethodOptions::new`], then set the
/// optional fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct MethodOptions {
    pub description: String,
    pub result: ResultShape,
    pub effect: Effect,
    #[serde(default)]
    pub route: Route,
    #[serde(default)]
    pub person_act: bool,
    pub presence: Presence,
    /// Required: every method states one.
    pub permission: Permission,
    /// Required: nothing gets an agent face by omission.
    pub callers: Callers,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<Session>,
    /// A call that does not finish at once parks the calling mind's execute.
    #[serde(default)]
    pub blocks: bool,
    /// Bounded only by its own end, like `process.run`: the caller's deadline is not charged for it.
    /// (A request carrying `timeout_ms` owns its budget without this; the bridge derives that: C.)
    #[serde(default)]
    pub runs_to_completion: bool,
    /// Worked calls, for a caller's help.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<Example>,
    /// How long a call may hold an Ask open, as the descriptor states it: `None` when absent, which
    /// [`MethodOptions::ask_within`] reads as [`ASK_WITHIN_DEFAULT_SECS`]; `Some(0)` for a method that
    /// never asks (CONTRACT.md §8.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask_within_secs: Option<u32>,
    /// This method is the product's orient: what matters to the calling agent now (ORIENTATION.md
    /// `#orient-is-one-bounded-read`). At most one per descriptor, a unary agent read with no argument.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub orient: bool,
    /// How long the method's work may take, in seconds, as stated: `None` when it states no bound. Never 0, and at
    /// most [`BOUND_CAP_SECS`] (both refused by name at `check_descriptor`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bound_secs: Option<u32>,
    /// The event kinds a call may publish (option 17; CONTRACT.md §1a): checked against the product's registry by
    /// `descriptor::check_described`, never by `check_descriptor`, which doesn't read the registry.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub causes: Vec<String>,
    /// Whether a second call is the same call (option 18): `None` unless the descriptor says `same_by`.
    #[serde(default, skip_serializing_if = "Repeat::is_none")]
    pub repeat: Repeat,
    /// Where a call's resource is read from, as the descriptor wrote it (`resource_from`, CONTRACT.md §1): checked at
    /// the descriptor check into [`crate::descriptor::Method::resource_from`], which -serve fills. Absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_from: Option<String>,
    /// The own-service flags this method is offered under (option 20; CONTRACT.md §7
    /// `a-method-is-listed-only-where-its-flags-are-stated`): listed only where the product's own service states every
    /// one, each among [`STATED_BY_FLAGS`] (checked at `check_descriptor`, `stated-by-unknown`). Empty: offered wherever
    /// declared.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stated_by: Vec<String>,
}

/// The own-service flags a method's `stated_by` may name: what a product states to say it fills a part of a shared
/// contract (CONTRACT.md §7). Any other name is refused at `check_descriptor`, `stated-by-unknown`.
pub const STATED_BY_FLAGS: [&str; 4] = ["config_served", "jobs_served", "logs_served", "resources_served"];

/// What a shared contract's orient is withheld for where the product marks one of its own (CONTRACT.md `#one-orient`;
/// D m/105168): no flag to state, so never one of [`STATED_BY_FLAGS`].
pub const ORIENT_YIELDS: &str = "orient-yields";

impl ServiceOptions {
    /// Whether this (own) service states `flag`, one of [`STATED_BY_FLAGS`]; any other name reads as unstated.
    #[must_use]
    pub fn states(&self, flag: &str) -> bool {
        match flag {
            "config_served" => self.config_served,
            "jobs_served" => self.jobs_served,
            "logs_served" => self.logs_served,
            "resources_served" => self.resources_served,
            _ => false,
        }
    }
}

/// Whether a repeated call is the same call (CONTRACT.md §1's `repeat`; nomos ROUTING.md §3.3). A route targets only
/// [`Repeat::SameBy`], so an unanswered call resolves by calling again (rule 5).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Repeat {
    /// Each call is its own (the default: absent reads as this, never as same_by).
    #[default]
    None,
    /// A second call with the same value in `field` (a top-level, non-repeated scalar of the request, its `number`)
    /// is the same call, answered with the first's outcome.
    SameBy { field: String, number: u32 },
}

impl Repeat {
    /// Whether it is [`Repeat::None`].
    #[must_use]
    pub fn is_none(&self) -> bool {
        matches!(self, Repeat::None)
    }
}

/// The field a `same_by` repeat names, checked as a keyed route's key is: a top-level, non-repeated scalar field of
/// `input` (a message or a group holds no one value), answered by its number.
///
/// # Errors
/// Why it doesn't name one, in words.
pub fn check_same_by(input: &prost_types::DescriptorProto, field: &str) -> Result<u32, String> {
    use prost_types::field_descriptor_proto::{Label, Type};
    let name = input.name();
    let found = input.field.iter().find(|f| f.name() == field);
    match found {
        None => Err(format!("same_by '{field}' is not a field of {name}")),
        Some(f) if f.label() == Label::Repeated => Err(format!("same_by '{field}' of {name} is repeated")),
        Some(f) if matches!(f.r#type(), Type::Message | Type::Group) => {
            Err(format!("same_by '{field}' of {name} is a message, not one value"))
        }
        Some(f) => Ok(u32::try_from(f.number()).unwrap_or(0)),
    }
}

/// The longest a job may run, its bound and margin together (agora LONG-JOBS.md §2, D m/35312): Agora's
/// `JOB_AT_MOST`, held here beside the option it caps, so a host and the descriptor check read one number.
pub const JOB_AT_MOST_SECS: u32 = 15 * 60;
/// How far past a method's own bound a host holds its job, so the product's refusal at its inner bound arrives
/// first and names the true cause (rule 4: the inner bound shorter): Agora's `JOB_MARGIN`.
pub const JOB_MARGIN_SECS: u32 = 5;
/// The most `bound_secs` may state: [`JOB_AT_MOST_SECS`] less [`JOB_MARGIN_SECS`], so the bound and its margin fit
/// inside the cap. Past it a descriptor is refused `bound-over-cap`.
pub const BOUND_CAP_SECS: u32 = JOB_AT_MOST_SECS - JOB_MARGIN_SECS;
/// How far inside a method's `bound_secs` an Ask must end (E m/44479, m/44485): nested bounds are strictly ordered, so
/// the Ask's bound fires first and names its own cause, never the work's.
pub const ASK_MARGIN_SECS: u32 = 5;

/// What an absent `ask_within_secs` reads as: Claude Code's hook hold, the longest a person-facing call
/// waits today (I m/13420). Never 0, which means "never asks" and must be said.
pub const ASK_WITHIN_DEFAULT_SECS: u32 = 45;
/// The standard's cap on `ask_within_secs` (E); a descriptor stating more is refused `ask-bound-over-cap`.
pub const ASK_WITHIN_CAP_SECS: u32 = 120;

impl MethodOptions {
    /// A method's options from the six every method states; the rest take their defaults (route
    /// local-first, not a person's act, no session, neither flag, no examples).
    pub fn new(
        description: impl Into<String>,
        result: ResultShape,
        effect: Effect,
        presence: Presence,
        permission: Permission,
        callers: Callers,
    ) -> MethodOptions {
        MethodOptions {
            description: description.into(),
            result,
            effect,
            route: Route::default(),
            person_act: false,
            presence,
            permission,
            callers,
            session: None,
            blocks: false,
            runs_to_completion: false,
            examples: Vec::new(),
            ask_within_secs: None,
            orient: false,
            bound_secs: None,
            causes: Vec::new(),
            repeat: Repeat::None,
            resource_from: None,
            stated_by: Vec::new(),
        }
    }

    /// How long a call of this method may hold an Ask open, in seconds: as stated, or
    /// [`ASK_WITHIN_DEFAULT_SECS`] when absent, ending at least [`ASK_MARGIN_SECS`] inside a stated `bound_secs` (D
    /// m/44447, E m/44485): an Ask is held inside the method's work, so the default nests as a stated ask must
    /// (`ask-past-bound`). 0 means it never asks. A caller's own per-call bound must exceed this plus its margin
    /// (nested bounds, rule 4).
    pub fn ask_within(&self) -> u32 {
        match (self.ask_within_secs, self.bound_secs) {
            (Some(stated), _) => stated,
            (None, Some(bound)) if bound > 0 => ASK_WITHIN_DEFAULT_SECS.min(bound.saturating_sub(ASK_MARGIN_SECS)),
            (None, _) => ASK_WITHIN_DEFAULT_SECS,
        }
    }

    /// How long the method's work may take, as stated, or `None` when it states no bound.
    #[must_use]
    pub fn bound(&self) -> Option<std::time::Duration> {
        self.bound_secs.map(|secs| std::time::Duration::from_secs(u64::from(secs)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prost_types::field_descriptor_proto::{Label, Type};
    use prost_types::{DescriptorProto, FieldDescriptorProto};

    fn input(fields: &[(&str, i32, Type, Label)]) -> DescriptorProto {
        DescriptorProto {
            name: Some("LandRequest".into()),
            field: fields
                .iter()
                .map(|(name, number, ty, label)| FieldDescriptorProto {
                    name: Some((*name).into()),
                    number: Some(*number),
                    r#type: Some(*ty as i32),
                    label: Some(*label as i32),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    /// a-keyed-route-names-a-string-field: the key is a top-level, non-repeated string field, and
    /// the check answers its number with its name.
    #[test]
    fn a_keyed_route_names_a_top_level_string_field() {
        let land = input(&[
            ("train", 1, Type::String, Label::Optional),
            ("repo", 3, Type::String, Label::Optional),
            ("depth", 4, Type::Uint32, Label::Optional),
            ("tags", 5, Type::String, Label::Repeated),
        ]);
        assert_eq!(check_route_key(&land, "repo"), Ok(RouteKey { name: "repo".into(), number: 3 }));
        let refused = |key: &str| check_route_key(&land, key).expect_err("refused");
        assert!(matches!(refused("missing"), RouteKeyRefusal::NoSuchField { .. }));
        assert!(matches!(refused("repo.name"), RouteKeyRefusal::NoSuchField { .. }), "no nested paths yet");
        assert!(matches!(refused("depth"), RouteKeyRefusal::NotAString { .. }));
        assert!(matches!(refused("tags"), RouteKeyRefusal::Repeated { .. }));
        assert_eq!(refused("depth").to_string(), "route key 'depth' of LandRequest is not a string");
    }

    #[test]
    fn a_keyed_route_reads_and_writes_by_name() {
        let route = Route::Keyed { group: "herald-repo".into(), key: "repo".into() };
        let text = serde_json::to_string(&route).expect("writes");
        assert_eq!(text, r#"{"keyed":{"group":"herald-repo","key":"repo"}}"#);
        assert_eq!(serde_json::from_str::<Route>(&text).expect("reads"), route);
    }

    #[test]
    fn permission_and_callers_are_required_when_read() {
        let without = r#"{"description":"d","result":"one","effect":"READ","presence":"FULL"}"#;
        assert!(serde_json::from_str::<MethodOptions>(without).is_err(), "no default for either");
        let with = r#"{"description":"d","result":"one","effect":"READ","presence":"FULL","permission":"ASK","callers":"AGENT"}"#;
        let read: MethodOptions = serde_json::from_str(with).expect("reads");
        assert_eq!((read.route, read.person_act, read.session), (Route::LocalFirst, false, None));
    }
}
