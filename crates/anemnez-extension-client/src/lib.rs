//! Calling an Anemnez extension from its own descriptor, one way for every bridge (Substrate's Lua
//! mount, Agora's MCP face): JSON arguments to the request's exact bytes, the call over a raw-bytes
//! codec, and the reply's bytes back to JSON (CONTRACT.md `#every-bridge-encodes-a-call-alike`).
//!
//! Two rules (D, 2026-11-07):
//!
//! - **Strict on the way in.** A key the request message has no field for, or a value of the wrong
//!   type, is refused by name (`args-mismatch`), never dropped: an agent's typo (`repoo`) must not
//!   quietly become a call without that argument, which for a write is a different act.
//! - **The bytes it encodes are the bytes it sends.** [`Calls::encode`] answers the bytes, and the
//!   caller hands those same bytes to the principal token's body digest and to [`unary`], never
//!   re-encoding, so the digest is over exactly what the product receives.

pub mod cursor;
pub mod events;
pub mod health;
#[cfg(test)]
mod test_socket;

pub use health::{HEALTH_PATH, HealthUnread, health};

use bytes::{Buf, BufMut};
use prost::Message;
use prost_reflect::{DescriptorPool, DynamicMessage, MethodDescriptor, SerializeOptions};

/// Why a call could not be built or read, each by name.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CallRefusal {
    /// The descriptor is not a `FileDescriptorSet` these types can read.
    Malformed(String),
    /// No method at that path in the descriptor.
    UnknownMethod(String),
    /// The arguments are not the request message: an unknown key, a wrong type, not an object.
    ArgsMismatch(String),
    /// The reply bytes are not the method's reply message.
    ReplyMismatch(String),
}

impl CallRefusal {
    /// The refusal's name.
    pub fn name(&self) -> &'static str {
        match self {
            CallRefusal::Malformed(_) => "malformed",
            CallRefusal::UnknownMethod(_) => "unknown-method",
            CallRefusal::ArgsMismatch(_) => "args-mismatch",
            CallRefusal::ReplyMismatch(_) => "reply-mismatch",
        }
    }
}

impl std::fmt::Display for CallRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let why = match self {
            CallRefusal::Malformed(why)
            | CallRefusal::UnknownMethod(why)
            | CallRefusal::ArgsMismatch(why)
            | CallRefusal::ReplyMismatch(why) => why,
        };
        write!(f, "{}: {why}", self.name())
    }
}

impl std::error::Error for CallRefusal {}

/// An extension's methods, read from the descriptor it serves (`Describe/Get`).
#[derive(Clone)]
pub struct Calls {
    pool: DescriptorPool,
}

impl Calls {
    /// The methods of an encoded `FileDescriptorSet`.
    ///
    /// # Errors
    /// [`CallRefusal::Malformed`] when it can't be read.
    pub fn new(file_descriptor_set: &[u8]) -> Result<Calls, CallRefusal> {
        DescriptorPool::decode(file_descriptor_set)
            .map(|pool| Calls { pool })
            .map_err(|e| CallRefusal::Malformed(e.to_string()))
    }

    /// The method at `path` (`/<package>.<Service>/<Method>`).
    ///
    /// # Errors
    /// [`CallRefusal::UnknownMethod`].
    pub fn method(&self, path: &str) -> Result<MethodDescriptor, CallRefusal> {
        let unknown = || CallRefusal::UnknownMethod(format!("no method {path} in the descriptor"));
        let (service, method) = path.strip_prefix('/').and_then(|p| p.split_once('/')).ok_or_else(unknown)?;
        self.pool
            .get_service_by_name(service)
            .and_then(|s| s.methods().find(|m| m.name() == method))
            .ok_or_else(unknown)
    }

    /// `args_json` (a JSON object of the request's fields, proto3 JSON mapping) as the request's bytes:
    /// the bytes to digest for a principal token AND to send, never re-encoded in between.
    ///
    /// # Errors
    /// [`CallRefusal::UnknownMethod`], or [`CallRefusal::ArgsMismatch`] for an unknown key or a value of
    /// the wrong type, never a silently dropped one.
    pub fn encode(&self, path: &str, args_json: &str) -> Result<Vec<u8>, CallRefusal> {
        let method = self.method(path)?;
        // An integer field is judged before the decode as well as after a failure (M m/88779): the decoder saturates a
        // bare number past u64 to u64::MAX, a value the caller never sent, and would write it as if they had.
        if let Some(unfit) = integer_unfit_in(&method.input(), args_json, path) {
            return Err(CallRefusal::ArgsMismatch(unfit));
        }
        let mut json = serde_json::Deserializer::from_str(args_json);
        let message = DynamicMessage::deserialize(method.input(), &mut json)
            .map_err(|e| CallRefusal::ArgsMismatch(args_mismatch(&method.input(), args_json, &e, path)))?;
        json.end().map_err(|e| CallRefusal::ArgsMismatch(where_in(&e, path)))?;
        Ok(message.encode_to_vec())
    }

    /// The reply's bytes as JSON, with the proto's own field names and every field present, so an agent
    /// reads `next: ""` rather than a missing key.
    ///
    /// # Errors
    /// [`CallRefusal::UnknownMethod`] or [`CallRefusal::ReplyMismatch`].
    pub fn decode(&self, path: &str, reply: &[u8]) -> Result<serde_json::Value, CallRefusal> {
        let method = self.method(path)?;
        let message =
            DynamicMessage::decode(method.output(), reply).map_err(|e| CallRefusal::ReplyMismatch(e.to_string()))?;
        let options = SerializeOptions::new().use_proto_field_name(true).skip_default_fields(false);
        message
            .serialize_with_options(serde_json::value::Serializer, &options)
            .map_err(|e| CallRefusal::ReplyMismatch(e.to_string()))
    }
}

/// The OS's random source didn't answer a nonce's draw: the face answers this call's error rather than frame with a
/// weaker nonce.
pub const NONCE_UNREAD: &str = "nonce-unread";

/// A nonce for one answer's frames (`anemnez_extension::frame::foreign`, `anemnez_extension::mcp::tool_result`): 16
/// bytes from the OS's own random source (`getrandom`), as 32 lowercase hex digits (`frame::nonce_of`). The open crate
/// takes the nonce as a value and holds no source of randomness; a face draws one here for each answer, and again on
/// `frame-nonce-in-text` (E m/92917, the-nonce-is-the-os-own).
///
/// # Errors
/// [`NONCE_UNREAD`], with the OS's reason, when the source doesn't answer.
pub fn fresh_nonce() -> Result<String, String> {
    let mut draw = [0_u8; 16];
    getrandom::getrandom(&mut draw)
        .map_err(|e| format!("{NONCE_UNREAD}: the OS's random source didn't answer ({e})"))?;
    Ok(anemnez_extension::frame::nonce_of(draw))
}

/// Why `args_json` isn't `input`, naming a key and the kinds of value only, never a value (E m/41989): serde quotes a
/// mistyped value (`invalid type: string "…"`), and a token or a person's text passed into the wrong field would reach
/// the caller's transcript. A top-level key the message lacks, or whose JSON kind the field can never take, is named;
/// anything deeper is said by where it is (serde's line and column), never by what it holds.
fn args_mismatch(
    input: &prost_reflect::MessageDescriptor,
    args_json: &str,
    e: &serde_json::Error,
    path: &str,
) -> String {
    let message = input.full_name();
    let Ok(serde_json::Value::Object(args)) = serde_json::from_str::<serde_json::Value>(args_json) else {
        return format!("the arguments aren't a JSON object of {message}'s fields, for {path} ({})", place(e));
    };
    for (key, value) in &args {
        let Some(field) = input.get_field_by_json_name(key).or_else(|| input.get_field_by_name(key)) else {
            // A key is the caller's input too, and a token reads as a field name as well as any key does (D m/42164): an
            // unknown key is never echoed. The message's own fields teach the fix better than the typo would.
            let fields: Vec<String> = input.fields().map(|f| f.json_name().to_owned()).collect();
            return format!("a key that isn't a field of {message}; its fields are {}, for {path}", fields.join(", "));
        };
        if let Some(expected) = never_takes(&field, value) {
            return format!("`{key}` takes {expected}, not {}, for {path}", json_kind(value));
        }
    }
    integer_unfit_in(input, args_json, path)
        .unwrap_or_else(|| format!("an argument doesn't fit {message}, for {path} ({})", place(e)))
}

/// The refusal of the first integer in `args_json` whose value doesn't fit its field ([`integer_unfit`]), at any depth
/// (J's should nested-integers-judged): a nested message's fields, a list's elements and a map's values each judged,
/// named by their path (`inner.timeout_ms`, `waits[2]`, a map's value as `by[…]`, its key never echoed). In the words
/// [`args_mismatch`] uses; `None` when each fits, or the arguments aren't an object (the decode says that).
fn integer_unfit_in(input: &prost_reflect::MessageDescriptor, args_json: &str, path: &str) -> Option<String> {
    let Ok(args @ serde_json::Value::Object(_)) = serde_json::from_str::<serde_json::Value>(args_json) else {
        return None;
    };
    unfit_in_message(input, &args, "").map(|(at, expected)| format!("`{at}` takes {expected}, for {path}"))
}

/// The first unfit integer in `value`, an object of `message`'s fields, with its path under `at`. A key the message
/// lacks, or a value of a kind the field never takes, is left to the decode, which refuses it.
fn unfit_in_message(
    message: &prost_reflect::MessageDescriptor,
    value: &serde_json::Value,
    at: &str,
) -> Option<(String, &'static str)> {
    let serde_json::Value::Object(fields) = value else { return None };
    fields.iter().find_map(|(key, value)| {
        let field = message.get_field_by_json_name(key).or_else(|| message.get_field_by_name(key))?;
        let here = if at.is_empty() { key.clone() } else { format!("{at}.{key}") };
        if field.is_map() {
            let serde_json::Value::Object(entries) = value else { return None };
            let kind = field.kind().as_message()?.map_entry_value_field().kind();
            entries.values().find_map(|v| unfit_in_kind(&kind, v, &format!("{here}[…]")))
        } else if field.is_list() {
            let serde_json::Value::Array(items) = value else { return None };
            items.iter().enumerate().find_map(|(i, v)| unfit_in_kind(&field.kind(), v, &format!("{here}[{i}]")))
        } else {
            unfit_in_kind(&field.kind(), value, &here)
        }
    })
}

/// The first unfit integer in one value of `kind` at `at`: the value itself when `kind` is an integer, else inside it
/// when it is a message.
fn unfit_in_kind(kind: &prost_reflect::Kind, value: &serde_json::Value, at: &str) -> Option<(String, &'static str)> {
    match kind {
        prost_reflect::Kind::Message(inner) => unfit_in_message(inner, value, at),
        _ => integer_unfit(kind, value).map(|expected| (at.to_owned(), expected)),
    }
}

/// The JSON kind of `value`, never the value.
fn json_kind(value: &serde_json::Value) -> &'static str {
    match value {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "a boolean",
        serde_json::Value::Number(_) => "a number",
        serde_json::Value::String(_) => "a string",
        serde_json::Value::Array(_) => "an array",
        serde_json::Value::Object(_) => "an object",
    }
}

/// What `field` takes, when the JSON kind of `value` is one proto3's JSON mapping never accepts for it; `None` when it
/// may (a 64-bit number as a string, an enum by name or number, a message whose JSON form is its own).
fn never_takes(field: &prost_reflect::FieldDescriptor, value: &serde_json::Value) -> Option<&'static str> {
    use prost_reflect::Kind;
    use serde_json::Value;
    if value.is_null() {
        return None;
    }
    if field.is_map() {
        return (!value.is_object()).then_some("an object");
    }
    if field.is_list() {
        return (!value.is_array()).then_some("an array");
    }
    match field.kind() {
        Kind::String | Kind::Bytes => (!value.is_string()).then_some("a string"),
        Kind::Bool => (!value.is_boolean()).then_some("a boolean"),
        Kind::Enum(_) => (!matches!(value, Value::String(_) | Value::Number(_))).then_some("an enum name or number"),
        Kind::Message(_) => None,
        _ => (!matches!(value, Value::String(_) | Value::Number(_))).then_some("a number"),
    }
}

/// What an integer of `kind` takes, when `value` is of a kind it takes (a number, or a number as a string) but isn't
/// one it holds: a fraction, a string that isn't a number, a negative for an unsigned kind, or past the kind's range
/// (O's ask, E m/85691). Judged by the value, never said with it (E m/41989). `None` for a value that fits, or any kind
/// but an integer: a list's elements and a map's values are each handed in alone ([`unfit_in_message`]).
fn integer_unfit(kind: &prost_reflect::Kind, value: &serde_json::Value) -> Option<&'static str> {
    use prost_reflect::Kind;
    use serde_json::Value;
    let (min, max, unsigned, range): (i128, i128, bool, &'static str) = match kind {
        Kind::Int32 | Kind::Sint32 | Kind::Sfixed32 => {
            (i32::MIN.into(), i32::MAX.into(), false, "a whole number within int32")
        }
        Kind::Int64 | Kind::Sint64 | Kind::Sfixed64 => {
            (i64::MIN.into(), i64::MAX.into(), false, "a whole number within int64")
        }
        Kind::Uint32 | Kind::Fixed32 => (0, u32::MAX.into(), true, "a whole number within uint32"),
        Kind::Uint64 | Kind::Fixed64 => (0, u64::MAX.into(), true, "a whole number within uint64"),
        _ => return None,
    };
    let whole = match value {
        Value::Number(n) => whole_of(n.as_i64().map(i128::from).or_else(|| n.as_u64().map(i128::from)), n.as_f64()),
        // A string is an integer's digits, as the decoder reads it (M m/88779): never a float's spelling.
        Value::String(s) => match s.parse::<i128>() {
            Ok(n) => Whole::Is(n),
            Err(_) if is_digits(s) => Whole::Past,
            Err(_) => Whole::Not,
        },
        _ => return None,
    };
    match whole {
        Whole::Not => Some("a whole number"),
        Whole::Is(n) if unsigned && n < 0 => Some("a whole number, 0 or more"),
        Whole::Is(n) if n < min || n > max => Some(range),
        Whole::Past => Some(range),
        Whole::Is(_) => None,
    }
}

/// Whether a value read as an integer, as a float, or both, is whole.
enum Whole {
    /// Whole, and this.
    Is(i128),
    /// Whole, but past every integer field's range.
    Past,
    /// Not a whole number: a fraction, not finite, or not a number at all.
    Not,
}

fn whole_of(integer: Option<i128>, float: Option<f64>) -> Whole {
    if let Some(n) = integer {
        return Whole::Is(n);
    }
    match float {
        Some(f) if f.is_finite() && f.fract() == 0.0 => {
            // A whole float within i128 is that integer; one past it is past every field's range.
            if f.abs() < 1.0e38 {
                #[expect(clippy::cast_possible_truncation, reason = "a whole float under 1e38 fits i128")]
                Whole::Is(f as i128)
            } else {
                Whole::Past
            }
        }
        _ => Whole::Not,
    }
}

/// Whether `s` is an integer's digits, signed or not: one too long for i128 is past every field's range.
fn is_digits(s: &str) -> bool {
    let digits = s.strip_prefix(['-', '+']).unwrap_or(s);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// Where serde stopped, never what it read.
fn place(e: &serde_json::Error) -> String {
    format!("line {}, column {}", e.line(), e.column())
}

/// A trailing-input refusal, by where it is.
fn where_in(e: &serde_json::Error, path: &str) -> String {
    format!("more than one JSON value, for {path} ({})", place(e))
}

/// What a call rides: a tonic `Channel`, or anything that carries a gRPC call as one does, such as a channel wrapped by a
/// layer that stamps each request (the SDK's traced channel, METRICS.md §6). Implemented for every such service, never by
/// hand, so a call is traced by what it is handed and no caller forks one to wrap it (Q's ask, 2026-11-30).
pub trait Carries:
    tonic::client::GrpcService<
        tonic::body::BoxBody,
        ResponseBody: tonic::codegen::Body<Data = bytes::Bytes, Error: Into<tonic::codegen::StdError>> + Send + 'static,
        Error: Into<tonic::codegen::StdError>,
        Future: Send,
    > + Clone
    + Send
    + Sync
    + 'static
{
}

impl<C> Carries for C where
    C: tonic::client::GrpcService<
            tonic::body::BoxBody,
            ResponseBody: tonic::codegen::Body<Data = bytes::Bytes, Error: Into<tonic::codegen::StdError>>
                              + Send
                              + 'static,
            Error: Into<tonic::codegen::StdError>,
            Future: Send,
        > + Clone
        + Send
        + Sync
        + 'static
{
}

/// Why a channel isn't ready for a call: the transport's words, unavailable.
pub(crate) fn not_ready(e: impl Into<tonic::codegen::StdError>) -> tonic::Status {
    tonic::Status::unavailable(e.into().to_string())
}

/// A unary call to `path` with `request`, exactly the bytes [`Calls::encode`] answered, and `metadata`
/// (the principal token, when minted), answering the reply's bytes.
///
/// # Errors
/// The product's status, or the transport's (boxed: a `Status` is large).
pub async fn unary(
    channel: impl Carries,
    path: &str,
    request: Vec<u8>,
    metadata: tonic::metadata::MetadataMap,
) -> Result<Vec<u8>, Box<tonic::Status>> {
    let path: http::uri::PathAndQuery =
        path.parse().map_err(|_| Box::new(tonic::Status::invalid_argument(format!("{path} is not a method path"))))?;
    let mut grpc = tonic::client::Grpc::new(channel);
    grpc.ready().await.map_err(|e| Box::new(not_ready(e)))?;
    let mut call = tonic::Request::new(request);
    *call.metadata_mut() = metadata;
    grpc.unary(call, path, Raw).await.map(tonic::Response::into_inner).map_err(Box::new)
}

/// The most events one [`events_page`] reads, whatever the caller asks: the client's own page, never the arguments'.
pub const EVENTS_PAGE_MAX: usize = 200;

/// One page of a product's `Events` stream (a flattened face's `events` tool, ToolKind::Events), as
/// [`events_page`] read it: each event's message bytes as the product sent it, the cursor to read on from, and why the
/// page ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventsPage {
    /// Each `Event` message, in the order sent.
    pub events: Vec<Vec<u8>>,
    /// The last event's cursor, to pass as `after` to read on; empty when no event was read.
    pub next: String,
    /// Why the page ended: the stream ended, the page was full, or its bound passed (with or without events).
    pub ended: PageEnd,
    /// Where the face read from, as its [`READ_AT`] response header said (`<node>@<committed end>`), or none when the
    /// face sends none (M m/42397).
    pub read_at: Option<String>,
}

/// The response header a face names the replica and committed end it read at with: the kernel crate's one name.
pub use anemnez_extension::READ_AT_METADATA as READ_AT;

/// Why an [`events_page`] ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageEnd {
    /// The product ended its stream: everything after the cursor was read.
    Ended,
    /// [`EVENTS_PAGE_MAX`], or the caller's smaller `max`, was read: read on from `next`.
    Full,
    /// The bound passed. With events in hand that's a page; with none, nothing new arrived within it (rule 4: said,
    /// never an error).
    Waited,
    /// The stream failed mid-page with the product's status, by its code and message (a follower behind, an expired
    /// token, a drain): the events before it are kept, and nothing says the rest was read. Read on from `next`, here or
    /// at another replica (D m/42486, M m/42499).
    Broken {
        /// The status's code, as tonic's `Code` names it in Debug (`Unavailable`, `FailedPrecondition`).
        code: String,
        /// The status's message: a refusal's name leads it.
        message: String,
    },
}

/// One event's cursor, read leniently from its message (field 1): the rest isn't this reader's.
#[derive(Clone, PartialEq, prost::Message)]
struct EventCursor {
    #[prost(string, tag = "1")]
    cursor: String,
}

/// Read one bounded page of a product's server-streamed `Events` (CONTRACT.md's `Events/Events`), the way a bridge
/// offers it as a tool (M m/42248): `request` is the `EventsRequest` bytes as `Calls::encode` answered them, read
/// until `max` events (at most [`EVENTS_PAGE_MAX`]) or `within` on `clock` (rule 3), and ending early when the stream
/// ends. The stream is dropped at the end, so the producer stops sending. A unary call can't read it: it answers
/// "Missing response message" (H m/42238).
///
/// # Errors
/// The stream couldn't be opened within `within`, or the product refused it: its status.
pub async fn events_page(
    channel: impl Carries,
    path: &str,
    request: Vec<u8>,
    metadata: tonic::metadata::MetadataMap,
    clock: &anemnez_clock::Clock,
    max: usize,
    within: std::time::Duration,
) -> Result<EventsPage, Box<tonic::Status>> {
    use prost::Message as _;
    let path: http::uri::PathAndQuery =
        path.parse().map_err(|_| Box::new(tonic::Status::invalid_argument(format!("{path} is not a method path"))))?;
    let max = max.clamp(1, EVENTS_PAGE_MAX);
    let until = clock.now_mono() + within;
    let left = |clock: &anemnez_clock::Clock| until.saturating_since(clock.now_mono());
    let opened = clock
        .timeout(left(clock), async {
            let mut grpc = tonic::client::Grpc::new(channel);
            grpc.ready().await.map_err(not_ready)?;
            let mut call = tonic::Request::new(request);
            *call.metadata_mut() = metadata;
            grpc.server_streaming(call, path, Raw).await
        })
        .await
        .map_err(|_| {
            Box::new(tonic::Status::deadline_exceeded(format!("the Events stream didn't open within {within:?}")))
        })?
        .map_err(Box::new)?;
    let read_at = opened.metadata().get(READ_AT).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let mut stream = opened.into_inner();
    let mut page = EventsPage { events: Vec::new(), next: String::new(), ended: PageEnd::Waited, read_at };
    loop {
        if page.events.len() >= max {
            page.ended = PageEnd::Full;
            break;
        }
        match clock.timeout(left(clock), stream.message()).await {
            Err(_) => break,
            Ok(Ok(Some(event))) => {
                if let Ok(read) = EventCursor::decode(event.as_slice()) {
                    page.next = read.cursor;
                }
                page.events.push(event);
                #[cfg(test)]
                let _unset_outside_a_row = PAGE_READ.try_with(|read| read.notify_one());
            }
            Ok(Ok(None)) => {
                page.ended = PageEnd::Ended;
                break;
            }
            Ok(Err(status)) if page.events.is_empty() => return Err(Box::new(status)),
            Ok(Err(status)) => {
                page.ended =
                    PageEnd::Broken { code: format!("{:?}", status.code()), message: status.message().to_owned() };
                break;
            }
        }
    }
    drop(stream);
    Ok(page)
}

#[cfg(test)]
tokio::task_local! {
    /// Rung each time a page has read an event (ergon:E/extension-events-page-hydramq-b605): the deterministic word a
    /// row waits on before it moves the page's clock, so the stream's open is done and only the read's wait is left.
    /// Waiting timers can't say it: the open's bound and the read's are on one clock, toward one deadline. Set only
    /// by a row, around its own page's task.
    pub(crate) static PAGE_READ: std::sync::Arc<tokio::sync::Notify>;
}

/// A codec that sends and receives a message's bytes untouched.
#[derive(Debug, Default, Clone, Copy)]
pub struct Raw;

impl tonic::codec::Codec for Raw {
    type Encode = Vec<u8>;
    type Decode = Vec<u8>;
    type Encoder = Raw;
    type Decoder = Raw;

    fn encoder(&mut self) -> Raw {
        Raw
    }

    fn decoder(&mut self) -> Raw {
        Raw
    }
}

impl tonic::codec::Encoder for Raw {
    type Item = Vec<u8>;
    type Error = tonic::Status;

    fn encode(&mut self, item: Vec<u8>, dst: &mut tonic::codec::EncodeBuf<'_>) -> Result<(), tonic::Status> {
        dst.put_slice(&item);
        Ok(())
    }
}

impl tonic::codec::Decoder for Raw {
    type Item = Vec<u8>;
    type Error = tonic::Status;

    fn decode(&mut self, src: &mut tonic::codec::DecodeBuf<'_>) -> Result<Option<Vec<u8>>, tonic::Status> {
        let n = src.remaining();
        Ok(Some(src.copy_to_bytes(n).to_vec()))
    }
}

#[cfg(test)]
mod client_tests;

#[cfg(test)]
#[path = "carries_tests.rs"]
mod carries_tests;

#[cfg(test)]
#[path = "output_schema_tests.rs"]
mod output_schema_tests;

#[cfg(test)]
#[path = "nonce_tests.rs"]
mod nonce_tests;
