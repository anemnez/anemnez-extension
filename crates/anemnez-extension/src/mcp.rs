//! The flattened face: what a descriptor's methods are as MCP tools, once (CONTRACT.md §7; B, C, D,
//! E, H, 2026-11-13). Agora calls it for every product it hosts, and a product serving its own MCP
//! face calls it too, so a hand-written face is checked against this function's output. Pure: no
//! clock, no store, no runtime.

use serde_json::{Value, json};

use crate::descriptor::{Field, FieldKind, Method};
use crate::exposure::{Face, exposure};
use crate::options::{Effect, Permission, ResultShape, ServiceOptions, Session};

/// The tool every flattened face has: the product's `Events`, read as one bounded batch.
pub const EVENTS_TOOL: &str = "events";

/// The path the events tool reads (`events.proto`).
pub const EVENTS_PATH: &str = "/anemnez.extension.v1.Events/Events";

/// The tool every face with kept events has beside [`EVENTS_TOOL`]: the product's event log read by cursor, through
/// the contract's one `Call` (ergon:O/ask/agora-events-call; CONTRACT.md `#a-products-events-are-read-through-one-call`).
pub const LOG_TOOL: &str = "log_read";

/// The path the log tool calls (`events.proto`): its request and reply are hydramq-events' wire, carried opaquely.
pub const LOG_PATH: &str = "/anemnez.extension.v1.Events/Call";

/// The tool a face lists when its product runs routes (`routes_served`): the routes and where each stands.
pub const ROUTES_TOOL: &str = "routes";

/// The path the routes tool calls (`events.proto`).
pub const ROUTES_PATH: &str = "/anemnez.extension.v1.Routes/Routes";

/// The tool a face lists when its product serves its configuration (`config_served`): set or unset one knob.
pub const CONFIG_SET_TOOL: &str = "config_set";

/// The path the config_set tool calls (`config.proto`).
pub const CONFIG_SET_PATH: &str = "/anemnez.extension.v1.Config/Set";

/// The SDK's Manage's own `ConfigSet`: the one method this face's config_set tool gives way to, by its path (D m/104744).
pub const MANAGE_CONFIG_SET_PATH: &str = "/anemnez.service.v1.Manage/ConfigSet";

/// How long a knob's set may take, said as the tool's bound: the product's wait for its instances to show it (20 s,
/// anemnez-service's `SET_ANSWER_WITHIN`) with room for the write, under MCP's 60 s call bound.
pub const CONFIG_SET_BOUND_SECS: u32 = 30;

/// What a tool is to its host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ToolKind {
    /// One unary call of the method.
    Call,
    /// The product's `Events`, read once from a cursor, bounded by the face's own page (O m/41925: the contract's
    /// `EventsRequest` is `after` and `kinds`, so the tool asks nothing else).
    Events,
    /// The product's event log, read from a position (`log`, `from`, `max`) through the contract's `Call`: the host
    /// encodes hydramq-events' wire read for it, so the arguments name no proto (O's ask, D's ruling on
    /// ergon:O/o-history-face: history is read by cursor, never by an rpc beside Events).
    Log,
    /// The product's routes and where each stands, through `Routes` (ROUTER-WIRE §6): one unary call, `route` naming
    /// one or none for all.
    Routes,
    /// Set or unset one knob, through `Config.Set` (CONFIG_STANDARD §2c): one unary call, judged by the product
    /// against the call's proven actor.
    ConfigSet,
}

/// One MCP tool, unqualified: the host names it `<namespace>__<name>`.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Tool {
    pub name: String,
    pub kind: ToolKind,
    /// The method's path, which a call's arguments are encoded for.
    pub path: String,
    pub description: String,
    /// A JSON Schema object for the tool's `arguments`.
    pub input_schema: Value,
    /// A JSON Schema object for its `structuredContent`, derived from the reply's fields ([`output_schema`]): listed only
    /// for a plain call, whose structured content is its reply as decoded. `None` for a long tool (a job), a page tool
    /// (a cursor), a reply with said or foreign marks (framed) or with media fields (lifted as images), a stream and the
    /// face's own tools, each left unlisted
    /// until its shape has a schema (D m/100458).
    pub output_schema: Option<Value>,
    pub effect: Effect,
    /// The method's default consent (`exposure`).
    pub consent: Permission,
    /// `blocks` or `runs_to_completion`: work that can outlast a turn, answered with a job and its outcome
    /// as an event, never a wait (CONTRACT.md `#long-work-flattens-to-a-job-and-an-event`).
    pub long: bool,
    /// The method's result: a `cursor` result is a page tool, whose request carries the cursor and
    /// whose reply the next one.
    pub result: ResultShape,
    /// The method's part in a session: `opens` answers an id that `within` and `closes` take as a
    /// field of their request.
    pub session: Option<Session>,
    /// The product's orient (ORIENTATION.md `#orient-is-one-bounded-read`): the one tool a host calls to say
    /// what matters to this caller now (Agora's `agora__orient`).
    pub orient: bool,
    /// How long the method's work may take (`bound_secs`), as stated: a host bounds a long tool's job by it.
    pub bound_secs: Option<u32>,
    /// The reply's said field and the way to its foreign fields ([`crate::said`]): what [`tool_result`] shows whole
    /// and what it frames. Empty for a reply that marks neither, and for the face's own tools. Never listed, so no
    /// tool's listing moves.
    pub reply: crate::said::ReplyMarks,
}

impl Tool {
    /// The tool as `tools/list` lists it, unqualified: MCP's hints from the effect, and what the
    /// schema cannot say under `_meta.anemnez`.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let read_only = self.effect == Effect::Read;
        let mut tool = json!({
            "name": self.name,
            "description": self.description,
            "inputSchema": self.input_schema,
            "annotations": {
                "readOnlyHint": read_only,
                "destructiveHint": !read_only,
                "openWorldHint": self.effect == Effect::Act,
            },
            "_meta": { "anemnez": {
                "path": self.path,
                "effect": self.effect,
                "consent": self.consent,
                "long": self.long,
                "result": self.result,
                "session": self.session,
            } },
        });
        // Said only on the orient tool, so every other tool's listing stays byte for byte as it was.
        if self.orient {
            tool["_meta"]["anemnez"]["orient"] = json!(true);
        }
        // Likewise said only when stated.
        if let Some(secs) = self.bound_secs {
            tool["_meta"]["anemnez"]["bound_secs"] = json!(secs);
        }
        if let Some(schema) = &self.output_schema {
            tool["outputSchema"] = schema.clone();
        }
        tool
    }
}

/// Why a descriptor has no flattened face. Each names what it refuses.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum FlattenRefusal {
    /// Two methods flatten to one name: the name, and both paths.
    NameCollision(String, String, String),
    /// A method flattens to a reserved name: the path and the name.
    ReservedName(String, String),
}

impl FlattenRefusal {
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::NameCollision(..) => "name-collision",
            Self::ReservedName(..) => "reserved-name",
        }
    }
}

/// Each refusal says the paths it's about, its name, then why (the house's name-before-why form, M m/41343), as [`crate::descriptor::DescriptorRefusal`] does, so every face
/// (Agora's log, a gate row) says the same words and none words them twice (E m/41309).
impl std::fmt::Display for FlattenRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NameCollision(name, a, b) => write!(f, "{a} and {b}: {}: both flatten to {name}", self.name()),
            Self::ReservedName(path, name) => write!(f, "{path}: {}: flattens to {name}, a reserved name", self.name()),
        }
    }
}

/// Why a call has no tool.
pub const NO_SUCH_TOOL: &str = "no-such-tool";

/// A method's op name: its last path segment in snake case (`GetURL` → `get_url`, `URLParser` →
/// `url_parser`), the name a Lua mount gives the op too.
#[must_use]
pub fn op_name(path: &str) -> String {
    let name: Vec<char> = path.rsplit('/').next().unwrap_or_default().chars().collect();
    let mut out = String::with_capacity(name.len() + 4);
    for (i, &c) in name.iter().enumerate() {
        if c.is_uppercase() && i > 0 {
            let prev = name[i - 1];
            let next_lower = name.get(i + 1).is_some_and(|n| n.is_lowercase());
            if prev.is_lowercase() || prev.is_ascii_digit() || (prev.is_uppercase() && next_lower) {
                out.push('_');
            }
        }
        out.extend(c.to_lowercase());
    }
    out
}

/// A method's tool name among `served`, the services its product's descriptor declares (CONTRACT.md
/// `#one-describe-serves-several-contracts`): a method of a shared contract is `<contract>_<op>`
/// (`forge_repos`), so a caller sees which contract it calls; any other is its [`op_name`], as is a shared contract
/// that states `unprefixed` (the SDK's Manage alone: `metrics`, D m/99508). The one naming that
/// [`flatten_served`] lists and `check_descriptor` refuses twice by (`flattened-name-twice`).
#[must_use]
pub fn tool_name(path: &str, served: &[crate::descriptor::Served]) -> String {
    let service = path.trim_start_matches('/').split('/').next().unwrap_or_default();
    match served.iter().find(|s| s.options.shared && !s.options.unprefixed && s.service == service) {
        Some(shared) => format!("{}_{}", shared.options.contract, op_name(path)),
        None => op_name(path),
    }
}

/// Every agent method as a tool among the product's `served` services, each named by [`tool_name`], with the events
/// and log tools when its own service keeps events or a registry is declared: [`flatten_with`] for a product serving
/// several contracts.
///
/// # Errors
/// Every refusal, in the methods' order; `own-missing` (as a name collision would be, never silently) is
/// [`crate::descriptor::own_of`]'s to say, so `served` without an own service flattens with no events tool.
pub fn flatten_served(
    served: &[crate::descriptor::Served],
    methods: &[Method],
    registry: &crate::describe::Registry,
) -> Result<Vec<Tool>, Vec<FlattenRefusal>> {
    let own = served.iter().find(|s| !s.options.shared);
    let events = own.is_some_and(|own| own.options.events_kept > 0);
    let routes = own.is_some_and(|own| own.options.routes_served);
    let config = own.is_some_and(|own| own.options.config_served);
    flatten_named(methods, (events, routes, config), registry, |path| tool_name(path, served))
}

/// Every agent method as a tool, then the events tool when the service keeps events
/// (`events_kept` > 0); or every refusal, in the methods' order.
pub fn flatten(service: &ServiceOptions, methods: &[Method]) -> Result<Vec<Tool>, Vec<FlattenRefusal>> {
    flatten_with(service, methods, &crate::describe::Registry::Undeclared)
}

/// [`flatten`], for a product whose `Describe` served `registry`: the events tool is there when the service keeps
/// events or declares a registry, so a product that tells events it doesn't keep still lists them (CONTRACT.md §7
/// `the-events-tool-lists-the-registry`). The registry's kinds never enter a tool: `catalog` reaches them.
pub fn flatten_with(
    service: &ServiceOptions,
    methods: &[Method],
    registry: &crate::describe::Registry,
) -> Result<Vec<Tool>, Vec<FlattenRefusal>> {
    let own = (service.events_kept > 0, service.routes_served, service.config_served);
    flatten_named(methods, own, registry, op_name)
}

fn flatten_named(
    methods: &[Method],
    (keeps_events, runs_routes, serves_config): (bool, bool, bool),
    registry: &crate::describe::Registry,
    named: impl Fn(&str) -> String,
) -> Result<Vec<Tool>, Vec<FlattenRefusal>> {
    let mut tools: Vec<Tool> = Vec::new();
    let mut refusals = Vec::new();
    for method in methods {
        let exposed = exposure(&method.options);
        if exposed.face != Face::Agent {
            continue;
        }
        let name = named(&method.path);
        if name == EVENTS_TOOL || name == LOG_TOOL {
            refusals.push(FlattenRefusal::ReservedName(method.path.clone(), name));
            continue;
        }
        if let Some(first) = tools.iter().find(|t| t.name == name) {
            refusals.push(FlattenRefusal::NameCollision(name, first.path.clone(), method.path.clone()));
            continue;
        }
        tools.push(Tool {
            name,
            kind: ToolKind::Call,
            path: method.path.clone(),
            description: description(method),
            input_schema: object(method.input.iter().map(|f| (f.name.clone(), field_schema(f)))),
            output_schema: output_schema(method),
            effect: method.options.effect,
            consent: exposed.consent,
            long: method.options.blocks || method.options.runs_to_completion,
            result: method.options.result,
            session: method.options.session,
            orient: method.options.orient,
            bound_secs: method.options.bound_secs,
            reply: method.output_marks.clone(),
        });
    }
    if !refusals.is_empty() {
        return Err(refusals);
    }
    if keeps_events || matches!(registry, crate::describe::Registry::Declared(_)) {
        tools.push(events_tool());
        tools.push(log_tool());
    }
    if runs_routes {
        tools.push(routes_tool());
    }
    if serves_config {
        match resolve(&tools, CONFIG_SET_TOOL).map(|t| t.path.clone()) {
            None => tools.push(config_set_tool()),
            // Manage's ConfigSet is the tool: the face's own steps aside, for it alone.
            Some(path) if path == MANAGE_CONFIG_SET_PATH => {}
            Some(path) => {
                return Err(vec![FlattenRefusal::NameCollision(CONFIG_SET_TOOL.into(), CONFIG_SET_PATH.into(), path)]);
            }
        }
    }
    Ok(tools)
}

/// The tool a call names, by its unqualified name only: nothing the client sends picks a path.
#[must_use]
pub fn resolve<'a>(tools: &'a [Tool], name: &str) -> Option<&'a Tool> {
    tools.iter().find(|t| t.name == name)
}

fn description(method: &Method) -> String {
    let mut text = method.options.description.clone();
    if !method.options.examples.is_empty() {
        text.push_str("\n\nExamples:");
        for example in &method.options.examples {
            text.push_str(&format!("\n- {}: {}", example.caption, example.args_json));
        }
    }
    text
}

fn events_tool() -> Tool {
    Tool {
        name: EVENTS_TOOL.into(),
        kind: ToolKind::Events,
        path: EVENTS_PATH.into(),
        description: "The product's events after a cursor, one page up to the head: pass the answer's `next` as \
                      `after` to read on. Empty `after` starts at the oldest kept. The product publishes events: \
                      `catalog: true` lists their kinds (with `kind`, one whole), in place of a read."
            .into(),
        input_schema: object([
            ("after".to_owned(), json!({ "type": "string" })),
            ("kinds".to_owned(), json!({ "type": "array", "items": { "type": "string" } })),
            ("catalog".to_owned(), json!({ "type": "boolean" })),
            ("kind".to_owned(), json!({ "type": "string" })),
        ]),
        output_schema: None,
        effect: Effect::Read,
        consent: Permission::Allow,
        long: false,
        result: ResultShape::Cursor,
        session: None,
        orient: false,
        bound_secs: None,
        reply: crate::said::ReplyMarks::default(),
    }
}

fn routes_tool() -> Tool {
    Tool {
        name: ROUTES_TOOL.into(),
        kind: ToolKind::Routes,
        path: ROUTES_PATH.into(),
        description: "The routes this product runs, each with where it stands: its producer and kinds, its layer, \
                      whether this instance holds it, its position, lag and parked count, and why it is held out or \
                      ended. `route` names one; empty lists them all. A name it doesn't run is refused route-unknown, \
                      naming the routes it runs. Naming one also answers its parked facts, one page: `parked_after` \
                      is the `parked_next` of the page before (empty for the first), and `parked_limit` caps the page \
                      (0 for the product's own); the product's cap wins over a larger one, so asking for more answers \
                      fewer with `parked_next`, never an error."
            .into(),
        input_schema: object([
            ("route".to_owned(), json!({ "type": "string" })),
            ("parked_after".to_owned(), json!({ "type": "string" })),
            ("parked_limit".to_owned(), json!({ "type": "integer", "minimum": 0 })),
        ]),
        output_schema: None,
        effect: Effect::Read,
        consent: Permission::Allow,
        long: false,
        result: ResultShape::Bound(1),
        session: None,
        orient: false,
        bound_secs: None,
        reply: crate::said::ReplyMarks::default(),
    }
}

fn config_set_tool() -> Tool {
    let string = || json!({ "type": "string" });
    Tool {
        name: CONFIG_SET_TOOL.into(),
        kind: ToolKind::ConfigSet,
        path: CONFIG_SET_PATH.into(),
        description: "Set or unset one knob of this product: `key` (dotted), `target` swarm, host (with `node`) or \
                      instance (with `instance`), `value` as TOML or `unset`, and `why`. Judged against you as the \
                      caller: a refusal lists every unmet precondition with its fix, and nothing is written. Give \
                      your own `set_id` (any unique string) on the first call and keep it when you ask again after \
                      not-landed, unclear or a call that timed out, so a write that did land reads as yours, never \
                      as lost."
            .into(),
        input_schema: object([
            ("key".to_owned(), string()),
            ("target".to_owned(), json!({ "type": "string", "enum": ["swarm", "host", "instance"] })),
            ("node".to_owned(), string()),
            ("instance".to_owned(), string()),
            ("value".to_owned(), string()),
            ("unset".to_owned(), json!({ "type": "boolean" })),
            ("why".to_owned(), string()),
            ("set_id".to_owned(), string()),
        ]),
        output_schema: None,
        effect: Effect::Write,
        consent: Permission::Allow,
        long: false,
        result: ResultShape::Bound(1),
        session: None,
        orient: false,
        bound_secs: Some(CONFIG_SET_BOUND_SECS),
        reply: crate::said::ReplyMarks::default(),
    }
}

fn log_tool() -> Tool {
    Tool {
        name: LOG_TOOL.into(),
        kind: ToolKind::Log,
        path: LOG_PATH.into(),
        description: "The product's event log from a position, by cursor: `log` names the log (empty for the \
                      product's own; a face serving many logs has no own log, and refuses an empty one \
                      read-needs-its-log), `from` is the offset to read from (0 for the oldest kept), and `max` caps the \
                      page. The face's own reply bound wins over `max`: a page it caps says so, with the `next` to read \
                      on from, so asking for more than fits returns fewer, never an error. Pass the answer's `next` as \
                      `from` to read on. A log compacted below `from` says its floor; a product whose events aren't on \
                      its log refuses events-call-unserved."
            .into(),
        input_schema: object([
            ("log".to_owned(), json!({ "type": "string" })),
            ("from".to_owned(), json!({ "type": "integer", "minimum": 0 })),
            ("max".to_owned(), json!({ "type": "integer", "minimum": 1 })),
        ]),
        output_schema: None,
        effect: Effect::Read,
        consent: Permission::Allow,
        long: false,
        result: ResultShape::Cursor,
        session: None,
        orient: false,
        bound_secs: None,
        reply: crate::said::ReplyMarks::default(),
    }
}

/// One call's answer as an MCP tool result, `{content, structuredContent}`: `answer` is the reply in the proto3 JSON
/// mapping, by its proto field names as `anemnez-extension-client` decodes it, or by its JSON names, each field found
/// by either. Pure: the answer's `nonce` and time are handed in.
///
/// - **foreign** (the must no-unframed-foreign-text-on-mcp): each foreign value the reply reaches is shown only inside
///   [`crate::frame::foreign`]'s frame, in the text content and in `structuredContent` alike, named by its field and
///   the tool's path, `claimed, unverified` (a face knows no proof of the words' author), at the answer's time.
/// - **said** (the must no-face-trims-a-said-field): a non-empty said field opens the text content whole, never
///   trimmed or cut, with the rest of the answer as JSON below it; `structuredContent` keeps it by value.
/// - **neither** (the should numbers-need-no-words): a reply that marks nothing answers exactly as before, its JSON
///   pretty as the text content and the answer itself as `structuredContent`.
///
/// A host adds its own content after the text (Agora's images) as before.
///
/// # Errors
/// [`crate::frame::FRAME_NONCE_UNFIT`] or [`crate::frame::FRAME_NONCE_IN_TEXT`], as the frame said it: the host draws
/// a fresh nonce (`anemnez_extension_client::fresh_nonce`) and asks again.
pub fn tool_result(tool: &Tool, answer: Value, nonce: &str, at_ms: u64) -> Result<Value, String> {
    let pretty = |value: &Value| serde_json::to_string_pretty(value).unwrap_or_default();
    if tool.reply.is_empty() {
        return Ok(json!({ "content": [{ "type": "text", "text": pretty(&answer) }], "structuredContent": answer }));
    }
    let frame = |field: &str, words: &str| {
        let who = format!("the {field} field of {}'s answer", tool.path);
        crate::frame::foreign(&who, crate::frame::Proof::Claimed, at_ms, words, nonce)
    };
    let answer = crate::said::framed(answer, &tool.reply, &frame)?;
    // Said is found by either of its names, as each foreign field is (E m/92917, a-mark-found-by-either-name).
    let said = tool.reply.said.as_deref().and_then(|f| {
        tool.reply
            .keys(&tool.reply.reply, f)
            .into_iter()
            .find_map(|key| answer.get(key)?.as_str().filter(|s| !s.is_empty()).map(|s| (key, s)))
    });
    let text = match said {
        Some((field, said)) => {
            let mut rest = answer.clone();
            if let Some(fields) = rest.as_object_mut() {
                fields.remove(field);
            }
            format!("{said}\n\n{}", pretty(&rest))
        }
        None => pretty(&answer),
    };
    Ok(json!({ "content": [{ "type": "text", "text": text }], "structuredContent": answer }))
}

/// What an MCP server's `instructions` carry for this product: its guidance, whole (ORIENTATION.md §4). `None`
/// when it has none yet. Built from the descriptor alone, never from whether the product answered just now, so it
/// is byte-stable per build and a client's prompt cache keeps it; a host showing guidance at Minimal shows
/// [`ServiceOptions::summary`] instead.
#[must_use]
pub fn instructions(service: &ServiceOptions) -> Option<&str> {
    (!service.guidance.is_empty()).then_some(service.guidance.as_str())
}

/// A closed object schema: no key but these, since a typo must not become a different act.
fn object(properties: impl IntoIterator<Item = (String, Value)>) -> Value {
    let properties: serde_json::Map<String, Value> = properties.into_iter().collect();
    json!({ "type": "object", "properties": properties, "additionalProperties": false })
}

/// The schema of a plain call's `structuredContent`: its reply's fields as the face decodes them (each by its proto name,
/// every one present), open to a field a newer build adds (rule 8). `None` for anything else, as [`Tool::output_schema`]
/// says. Pure.
fn output_schema(method: &Method) -> Option<Value> {
    let plain = !(method.options.blocks || method.options.runs_to_completion)
        && method.options.result != ResultShape::Cursor
        && method.output_marks.is_empty()
        // A face lifts a media field out as image content and leaves a note in its place (Agora's lift_images), so a
        // reply with one isn't its decode either: unlisted until the lift has a schema.
        && method.output_media.is_empty()
        && !method.client_streaming
        && !method.server_streaming;
    plain.then(|| {
        let properties: serde_json::Map<String, Value> =
            method.output.iter().map(|f| (f.name.clone(), field_schema(f))).collect();
        json!({ "type": "object", "properties": properties })
    })
}

/// A field in the proto3 JSON mapping: a map is an object, a repeated field an array.
fn field_schema(field: &Field) -> Value {
    if field.map {
        return json!({ "type": "object" });
    }
    let one = kind_schema(&field.kind);
    if field.repeated { json!({ "type": "array", "items": one }) } else { one }
}

fn kind_schema(kind: &FieldKind) -> Value {
    match kind {
        FieldKind::Double | FieldKind::Float => json!({ "type": "number" }),
        FieldKind::Int32 | FieldKind::Uint32 | FieldKind::Sint32 | FieldKind::Fixed32 | FieldKind::Sfixed32 => {
            json!({ "type": "integer" })
        }
        FieldKind::Int64 | FieldKind::Uint64 | FieldKind::Sint64 | FieldKind::Fixed64 | FieldKind::Sfixed64 => {
            json!({ "type": ["integer", "string"] })
        }
        FieldKind::Bool => json!({ "type": "boolean" }),
        FieldKind::String => json!({ "type": "string" }),
        FieldKind::Bytes => json!({ "type": "string", "contentEncoding": "base64" }),
        FieldKind::Enum(name) => json!({ "type": ["string", "integer"], "description": format!("enum {name}") }),
        FieldKind::Message(name) => {
            well_known(name).unwrap_or_else(|| json!({ "type": "object", "description": format!("message {name}") }))
        }
    }
}

/// The well-known types the proto3 JSON mapping writes as something other than an object.
fn well_known(name: &str) -> Option<Value> {
    let scalar = |kind: &FieldKind| Some(kind_schema(kind));
    match name.strip_prefix(".google.protobuf.")? {
        "Timestamp" => Some(json!({ "type": "string", "format": "date-time" })),
        "Duration" | "FieldMask" => Some(json!({ "type": "string" })),
        "Struct" => Some(json!({ "type": "object" })),
        "ListValue" => Some(json!({ "type": "array" })),
        "Value" => Some(json!({})),
        "DoubleValue" | "FloatValue" => scalar(&FieldKind::Double),
        "Int32Value" | "UInt32Value" => scalar(&FieldKind::Int32),
        "Int64Value" | "UInt64Value" => scalar(&FieldKind::Int64),
        "BoolValue" => scalar(&FieldKind::Bool),
        "StringValue" => scalar(&FieldKind::String),
        "BytesValue" => scalar(&FieldKind::Bytes),
        _ => None,
    }
}

/// The binary gRPC metadata key a generated face's call carries the caller's stamp on: the JSON
/// `_meta.anemnez.caller` carries over MCP, as bytes.
pub const STAMP_METADATA_KEY: &str = "anemnez-caller-bin";

/// The gRPC metadata key a presenter (Agora) sends on every call it makes, [`MARKS`] its one value: it says that every
/// call this presenter relays carries a stamp ([`STAMP_METADATA_KEY`]), so its unstamped call is its own
/// (ergon:H/presenter-declares-marking; J's should marking-is-checked-not-assumed, m/87806). A presenter that never
/// says it (an older Agora, which relayed a laneless agent unstamped) is never taken at its unstamped word on a call
/// carried from another host. A product's plane believes it from a presenter only, and from no one else.
pub const MARKS_METADATA_KEY: &str = "anemnez-marks";

/// [`MARKS_METADATA_KEY`]'s value: every relayed call is stamped.
pub const MARKS: &str = "stamped";

/// Who called through Agora: always an external agent, never the User. Every part is a claim that
/// attributes a call and authorizes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Stamp {
    /// The lane the client says it works on.
    pub lane: Option<String>,
    /// The caller's directory, when the kernel proved it.
    pub cwd: Option<String>,
    /// The lane's lease on this host, held by the caller's own tree.
    pub lease: Option<StampLease>,
    /// The token Agora verified for the call, as its stamp says it (agora `Near::stamp`, AGORA.md; I m/91833), or why
    /// the stamp's `token` doesn't read as one. Agora's word, believed only by `caller::judge_at` and only from the
    /// near Agora's judged peer; `None` when the stamp carries none.
    pub token: Option<Result<StampToken, String>>,
}

/// What Agora says it proved of a token it stamps: the one word read ([`StampToken::proof`]), agora `near::PROOF`.
pub const NEAR_VERIFIED: &str = "token verified, cnf held";

/// A token the near Agora verified, as its stamp carries it: `{iss, sub, proof, exp}` (agora near.rs `Near::stamp`,
/// 4452ab3). The words as said, never judged here: `caller::judge_at` reads them with `Principal::new`'s checks.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct StampToken {
    pub iss: String,
    pub sub: String,
    /// What Agora proved of it: [`NEAR_VERIFIED`] is the one word that vouches.
    pub proof: String,
    /// The token's own end, unix seconds as the token says it; `None` when the stamp doesn't say (an Agora before
    /// 4452ab3).
    pub exp: Option<i64>,
}

impl StampToken {
    #[must_use]
    pub fn new(
        iss: impl Into<String>,
        sub: impl Into<String>,
        proof: impl Into<String>,
        exp: Option<i64>,
    ) -> StampToken {
        StampToken { iss: iss.into(), sub: sub.into(), proof: proof.into(), exp }
    }

    fn to_json(&self) -> Value {
        let mut token = json!({ "iss": self.iss, "sub": self.sub, "proof": self.proof });
        if let Some(exp) = self.exp {
            token["exp"] = json!(exp);
        }
        token
    }

    /// A stamp's `token`, or why it isn't Agora's shape: an object whose `iss`, `sub` and `proof` are strings and whose
    /// `exp`, when said, is whole seconds. Fields it doesn't know are left unread (readers first).
    fn from_json(value: &Value) -> Result<StampToken, String> {
        let Some(token) = value.as_object() else { return Err("not an object".to_owned()) };
        let word = |key: &str| {
            token
                .get(key)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| format!("{key}: missing or not a string"))
        };
        let exp = match token.get("exp") {
            None => None,
            Some(exp) => Some(exp.as_i64().ok_or_else(|| format!("exp: {exp} is not whole seconds"))?),
        };
        Ok(StampToken { iss: word("iss")?, sub: word("sub")?, proof: word("proof")?, exp })
    }
}

/// The lane's lease as a stamp carries it: its fencing token, and whether it is lapsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct StampLease {
    pub token: u64,
    pub lapsed: bool,
}

impl StampLease {
    #[must_use]
    pub fn new(token: u64, lapsed: bool) -> StampLease {
        StampLease { token, lapsed }
    }
}

/// A value read from a peer that nothing has vouched for. It has no accessor but
/// [`Untrusted::vouched_by_peer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Untrusted<T>(T);

impl Untrusted<Stamp> {
    /// The stamp, trusted. Call this ONLY once the peer that sent it is known to be Agora's daemon:
    /// its one caller is the closed constructor that reads the peer at accept (CONTRACT.md
    /// `#an-external-caller-is-parsed-here-and-trusted-only-from-its-peer`). From any other peer a
    /// call is [`Stamp::unvouched`].
    #[must_use]
    pub fn vouched_by_peer(self) -> Stamp {
        self.0
    }

    /// The lane it claims, kept a claim: what a product records as `claimed via <node>` for a carried call its plane
    /// admitted as a claimed write (D m/28960), never a vouched stamp. `None` when it names no lane.
    #[must_use]
    pub fn claimed_lane(&self) -> Option<&str> {
        self.0.lane.as_deref()
    }

    /// Whether it carries a token, said for a note only: a token is never read from a stamp nothing vouched for.
    #[must_use]
    pub fn carries_token(&self) -> bool {
        self.0.token.is_some()
    }
}

impl Stamp {
    /// External, with no lane, place or lease: what a call from any peer but Agora's daemon reads as.
    #[must_use]
    pub fn unvouched() -> Stamp {
        Stamp { lane: None, cwd: None, lease: None, token: None }
    }

    /// The stamp Agora writes. A lease with no lane is dropped.
    #[must_use]
    pub fn new(lane: Option<String>, cwd: Option<String>, lease: Option<StampLease>) -> Stamp {
        let lease = lease.filter(|_| lane.is_some());
        Stamp { lane, cwd, lease, token: None }
    }

    /// The same, carrying the token Agora verified for the call.
    #[must_use]
    pub fn with_token(self, token: StampToken) -> Stamp {
        Stamp { token: Some(Ok(token)), ..self }
    }

    /// The stamp as `_meta.anemnez.caller` carries it.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let place = match &self.cwd {
            Some(cwd) => json!({ "cwd": cwd, "proven": true }),
            None => json!({ "proven": false }),
        };
        let mut stamp = json!({ "class": "external", "place": place });
        if let Some(lane) = &self.lane {
            stamp["lane"] = json!(lane);
            if let Some(lease) = self.lease {
                stamp[if lease.lapsed { "lease_lapsed" } else { "leased" }] = json!(true);
                stamp["lease"] = json!(lease.token);
            }
        }
        if let Some(Ok(token)) = &self.token {
            stamp["token"] = token.to_json();
        }
        stamp
    }

    /// The stamp as [`STAMP_METADATA_KEY`] carries it.
    #[must_use]
    pub fn to_metadata(&self) -> Vec<u8> {
        self.to_json().to_string().into_bytes()
    }

    /// A peer's `_meta.anemnez.caller`, parsed and not trusted. Whatever does not read as Agora writes
    /// it reads as no lane, failing closed: not `external`, a lane that is not a `plain_label`, a
    /// lease with no lane or a token of 0. A `token` that isn't Agora's shape is kept as why, so the one judge that
    /// reads it refuses it by name rather than reading it as none.
    #[must_use]
    pub fn from_json(value: &Value) -> Untrusted<Stamp> {
        if value.get("class").and_then(Value::as_str) != Some("external") {
            return Untrusted(Stamp::unvouched());
        }
        let lane = value
            .get("lane")
            .and_then(Value::as_str)
            .filter(|l| crate::label::plain_label(l).is_ok())
            .map(str::to_owned);
        let place = value.get("place");
        let cwd = place
            .filter(|p| p.get("proven").and_then(Value::as_bool) == Some(true))
            .and_then(|p| p.get("cwd").and_then(Value::as_str))
            .map(str::to_owned);
        let flag = |key: &str| value.get(key).and_then(Value::as_bool) == Some(true);
        let lease = match (flag("leased"), flag("lease_lapsed"), value.get("lease").and_then(Value::as_u64)) {
            (true, false, Some(token)) if token > 0 => Some(StampLease::new(token, false)),
            (false, true, Some(token)) if token > 0 => Some(StampLease::new(token, true)),
            _ => None,
        };
        let token = value.get("token").map(StampToken::from_json);
        Untrusted(Stamp { token, ..Stamp::new(lane, cwd, lease) })
    }

    /// A call's [`STAMP_METADATA_KEY`] bytes, parsed and not trusted; bytes that are not a stamp read
    /// as no lane.
    #[must_use]
    pub fn from_metadata(bytes: &[u8]) -> Untrusted<Stamp> {
        match serde_json::from_slice::<Value>(bytes) {
            Ok(value) => Stamp::from_json(&value),
            Err(_) => Untrusted(Stamp::unvouched()),
        }
    }
}

#[cfg(test)]
#[path = "mcp_tests.rs"]
mod tests;
