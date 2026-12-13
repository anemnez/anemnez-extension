//! The client against the fixture product, over a real socket.

use anemnez_clock::ManualClock;
use std::time::Duration;

use anemnez_extension_fixture::{Variant, pb as fixture, serve};
use prost::Message;

use crate::{CallRefusal, Calls, unary};

fn calls() -> Calls {
    Calls::new(Variant::Good.file_descriptor_set()).expect("the fixture's descriptor reads")
}

const ITEMS: &str = "/anemnez.fixture.v1.Fixture/Items";
const HOLD: &str = "/anemnez.fixture.v1.Fixture/Hold";

/// every-bridge-encodes-a-call-alike: JSON arguments become the request, the call goes over the raw
/// codec, and the reply comes back as JSON with the proto's own field names, defaults included.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_goes_from_json_to_the_product_and_back() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let running = serve(dir.path(), ManualClock::new().clock(), Variant::Good).await.expect("serves");
    let calls = calls();
    let request = calls.encode(ITEMS, r#"{"cursor": ""}"#).expect("encodes");
    let reply =
        unary(running.channel().await.expect("connects"), ITEMS, request, Default::default()).await.expect("answered");
    let json = calls.decode(ITEMS, &reply).expect("decodes");
    assert_eq!(json["items"].as_array().map(Vec::len), Some(5));
    assert_eq!(json["items"][0]["id"], "i00");
    assert_eq!(json["next"], "5");

    let last = calls.encode(ITEMS, r#"{"cursor": "10"}"#).expect("encodes");
    let reply =
        unary(running.channel().await.expect("connects"), ITEMS, last, Default::default()).await.expect("answered");
    assert_eq!(calls.decode(ITEMS, &reply).expect("decodes")["next"], "", "a default field is present, not missing");
}

/// Strict on the way in (D): an unknown key, a value of the wrong type, or not an object is refused by
/// name, never dropped; an unknown method too.
#[test]
fn arguments_that_are_not_the_request_are_refused_by_name() {
    let calls = calls();
    let typo = calls.encode(HOLD, r#"{"repoo": "agora", "why": "x"}"#).expect_err("refused");
    assert_eq!(typo.name(), "args-mismatch");
    assert!(typo.to_string().contains("its fields are repo, why") && !typo.to_string().contains("repoo"), "{typo}");
    let wrong = calls.encode(ITEMS, r#"{"cursor": 5}"#).expect_err("refused");
    assert_eq!(wrong.name(), "args-mismatch");
    let array = calls.encode(ITEMS, r#"["x"]"#).expect_err("refused");
    assert_eq!(array.name(), "args-mismatch");
    let trailing = calls.encode(ITEMS, r#"{"cursor": ""} {}"#).expect_err("refused");
    assert_eq!(trailing.name(), "args-mismatch");
    assert!(matches!(calls.encode("/no.Such/Method", "{}"), Err(CallRefusal::UnknownMethod(_))));
    assert!(matches!(Calls::new(&[0xff, 0xff]), Err(CallRefusal::Malformed(_))));
}

/// The bytes it encodes are the bytes a prost client sends, so a principal token's body digest over
/// them is the digest the product takes as received (D).
#[test]
fn the_encoded_bytes_are_the_requests_own_encoding() {
    let encoded = calls().encode(HOLD, r#"{"repo": "agora", "why": "deploy freeze"}"#).expect("encodes");
    let generated = fixture::HoldRequest { repo: "agora".into(), why: "deploy freeze".into() }.encode_to_vec();
    assert_eq!(encoded, generated);
    assert_eq!(anemnez_extension::principal::grpc_body(&encoded), anemnez_extension::principal::grpc_body(&generated));
}

/// O m/41925: the flattened `events` tool asks only what the contract's EventsRequest holds, so each argument it
/// declares encodes against the contract's own descriptor, through the same Calls::encode every face uses. Red with
/// the `max` the tool once declared and EventsRequest never had (args-mismatch for every call that passed it).
#[test]
fn every_argument_the_events_tool_declares_encodes_against_the_contracts_request() {
    use anemnez_extension::descriptor::{check_descriptor, own_of};
    use anemnez_extension::mcp::{EVENTS_PATH, EVENTS_TOOL, flatten, resolve};
    let fds = Variant::Good.file_descriptor_set();
    let tools = flatten(&own_of(fds).map(|s| s.options).expect("declared"), &check_descriptor(fds).expect("admitted"))
        .expect("flat");
    let events = resolve(&tools, EVENTS_TOOL).expect("the fixture keeps events, so it has the events tool");
    let properties = events.input_schema["properties"].as_object().expect("an object schema");
    let contract =
        Calls::new(anemnez_extension_serve::pb::FILE_DESCRIPTOR_SET).expect("the contract's descriptor reads");
    assert!(!properties.is_empty(), "the tool asks something");
    for (name, schema) in properties {
        // The catalog's arguments are its host's to answer from the registry, never sent: a call naming them parses
        // as a catalog before anything is encoded (CONTRACT.md the-events-tool-lists-the-registry).
        if anemnez_extension::catalog::CATALOG_ARGUMENTS.contains(&name.as_str()) {
            let asked = serde_json::json!({ "catalog": true, "kind": "x" });
            let call = anemnez_extension::catalog::events_call(&asked).expect("parses");
            assert!(matches!(call, anemnez_extension::catalog::EventsCall::Catalog { .. }), "{name}: {call:?}");
            continue;
        }
        let sample = match schema["type"].as_str() {
            Some("string") => serde_json::json!(""),
            Some("array") => serde_json::json!([]),
            Some("integer") => serde_json::json!(1),
            other => panic!("{name}: a type this row doesn't sample: {other:?}"),
        };
        let args = serde_json::json!({ name: sample }).to_string();
        let encoded = contract.encode(EVENTS_PATH, &args);
        assert!(encoded.is_ok(), "{name} isn't a field of EventsRequest: {args}: {encoded:?}");
    }
}

/// E m/41989: a refusal names the key and the kinds of value, never the value, so a token or a person's text passed
/// into the wrong field never reaches the caller's transcript. Serde's own message quotes it (`invalid value: string
/// "…"`). A field that never takes the value's kind is named with both kinds; one that might (a 64-bit number as a
/// string) is said by where serde stopped. Red with serde's message passed on.
#[test]
fn an_args_refusal_names_the_key_and_kinds_never_the_value() {
    const SECRET: &str = "ghp_d0n0tl3akM3pl3as3";
    let wait = calls().encode("/anemnez.fixture.v1.Fixture/Wait", &format!(r#"{{"timeout_ms": "{SECRET}"}}"#));
    let wait = wait.expect_err("not a number").to_string();
    assert!(wait.starts_with("args-mismatch: ") && !wait.contains(SECRET), "{wait}");
    assert!(wait.contains("`timeout_ms` takes a whole number, for"), "named by its field (O's ask): {wait}");

    let contract = Calls::new(anemnez_extension_serve::pb::FILE_DESCRIPTOR_SET).expect("reads");
    let path = anemnez_extension::mcp::EVENTS_PATH;
    let kinds = contract.encode(path, &format!(r#"{{"kinds": "{SECRET}"}}"#)).expect_err("not an array").to_string();
    assert!(!kinds.contains(SECRET), "{kinds}");
    assert!(kinds.contains("`kinds` takes an array, not a string"), "named by key and kinds: {kinds}");
    let nested = contract.encode(path, &format!(r#"{{"kinds": [{{"x": "{SECRET}"}}]}}"#)).expect_err("refused");
    assert!(!nested.to_string().contains(SECRET), "{nested}");

    // D m/42164: a key is the caller's input too, and a bare token is as field-shaped as any key. An unknown key is
    // never echoed; the message's own fields are said instead.
    let keyed = contract.encode(path, &format!(r#"{{"{SECRET}": 1}}"#)).expect_err("no such field").to_string();
    assert!(!keyed.contains(SECRET), "{keyed}");
    assert!(
        keyed.contains("a key that isn't a field of anemnez.extension.v1.EventsRequest; its fields are after, kinds")
    );
}

/// O's ask (E m/85691): a value of a kind an integer field takes (a number, or a number as a string) that isn't one
/// it holds is refused by the field's name, never by serde's line and column, and never echoing the value. A whole
/// number, as a number or a string, still passes. Red with the kind-only check.
#[test]
fn an_integer_field_names_itself_when_the_value_doesnt_fit() {
    const WAIT: &str = "/anemnez.fixture.v1.Fixture/Wait";
    let calls = calls();
    for (args, expected) in [
        (r#"{"timeout_ms": 4688.1}"#, "`timeout_ms` takes a whole number, for"),
        (r#"{"timeout_ms": "4688.1"}"#, "`timeout_ms` takes a whole number, for"),
        (r#"{"timeout_ms": "soon"}"#, "`timeout_ms` takes a whole number, for"),
        (r#"{"timeout_ms": -4688}"#, "`timeout_ms` takes a whole number, 0 or more, for"),
        (r#"{"timeout_ms": "-4688"}"#, "`timeout_ms` takes a whole number, 0 or more, for"),
        (r#"{"timeout_ms": "18446744073709551616"}"#, "`timeout_ms` takes a whole number within uint64, for"),
        // M m/88779: a bare number past u64 is refused, never saturated to u64::MAX as if the caller had sent that.
        (r#"{"timeout_ms": 18446744073709551616}"#, "`timeout_ms` takes a whole number within uint64, for"),
        (r#"{"timeout_ms": 1e20}"#, "`timeout_ms` takes a whole number within uint64, for"),
        // A string is an integer's digits, as the decoder reads it: a whole float spelled as a string isn't one.
        (r#"{"timeout_ms": "4688.0"}"#, "`timeout_ms` takes a whole number, for"),
        (r#"{"timeout_ms": " 4688"}"#, "`timeout_ms` takes a whole number, for"),
        (
            r#"{"timeout_ms": "1000000000000000000000000000000000000000000"}"#,
            "`timeout_ms` takes a whole number within uint64, for",
        ),
    ] {
        let refused = calls.encode(WAIT, args).expect_err(args);
        assert_eq!(refused.name(), "args-mismatch", "{args}");
        let said = refused.to_string();
        assert!(said.contains(expected), "{args}: {said}");
        for value in ["4688", "soon", "18446744073709551616", "1e20", "1000000000"] {
            assert!(!said.contains(value), "never the value: {said}");
        }
    }
    for fits in [
        r#"{"timeout_ms": 4688}"#,
        r#"{"timeout_ms": "4688"}"#,
        r#"{"timeout_ms": 0}"#,
        r#"{"timeout_ms": 4688.0}"#,
        r#"{"timeout_ms": "+4688"}"#,
        r#"{"timeout_ms": 18446744073709551615}"#,
    ] {
        calls.encode(WAIT, fits).expect(fits);
    }
}

/// M m/42248, H m/42238: a product's Events/Events is a server stream, so a bridge reads it as one bounded page: up to
/// `max`, or until its bound on the handed clock, with the cursor to read on from. (An empty `after` is the head:
/// only what's new, so the row reads after a real cursor.)
#[tokio::test(flavor = "multi_thread")]
async fn an_events_page_reads_the_stream_to_its_bound() {
    use crate::{PageEnd, events_page};
    const EVENTS: &str = "/anemnez.extension.v1.Events/Events";
    // The contract's EventsRequest (after = 1, kinds = 2), as a product's own descriptor encodes it. The fixture's
    // descriptor doesn't carry the contract's Events service, so it's encoded here directly.
    #[derive(Clone, PartialEq, prost::Message)]
    struct EventsRequest {
        #[prost(string, tag = "1")]
        after: String,
    }
    let dir = tempfile::tempdir().expect("a temp dir");
    let manual = ManualClock::new();
    let running = serve(dir.path(), manual.clock(), Variant::Good).await.expect("serves");
    let first = running.journal.publish("moved", b"event 0".to_vec());
    for n in 1..4 {
        running.journal.publish("moved", format!("event {n}").into_bytes());
    }
    let channel = running.channel().await.expect("connects");
    let after = |cursor: &str| EventsRequest { after: cursor.into() }.encode_to_vec();

    // A page smaller than what's there is full, and says where to read on.
    // Guarded in real time: a page that ignored its `max` would wait on a clock no one advances, and must be red,
    // never hung.
    let page_clock = manual.clock();
    let reading =
        events_page(channel.clone(), EVENTS, after(&first), Default::default(), &page_clock, 2, Duration::from_secs(5));
    let full = anemnez_clock::Clock::system()
        .timeout(Duration::from_secs(5), reading)
        .await
        .expect("a page of 2 ends at its max, never waits out its bound")
        .expect("a page");
    assert_eq!((full.events.len(), full.ended), (2, PageEnd::Full));
    assert!(!full.next.is_empty(), "it says where to read on");
    assert_eq!(full.read_at, None, "a face that sends no read-at header has none");

    // From there, the page is what arrived within its bound, said as waited, never an error.
    // Other timers may already wait on this clock (the serve's own), so the page's wait is the one past them. Time
    // moves only once the page has read the one event past the first page (its open done), and then waits on its
    // read (ergon:E/extension-events-page-hydramq-b605): moved on a waiting timer alone, the clock could pass while
    // the stream was still opening, and the open's bound, on the same deadline, answered DeadlineExceeded.
    let before = manual.pending();
    let (clock, next) = (manual.clock(), full.next.clone());
    let read = std::sync::Arc::new(tokio::sync::Notify::new());
    let reading = tokio::spawn(crate::PAGE_READ.scope(std::sync::Arc::clone(&read), async move {
        events_page(channel, EVENTS, after(&next), Default::default(), &clock, 10, Duration::from_secs(5)).await
    }));
    let one_read = anemnez_clock::Clock::system().timeout(Duration::from_secs(30), read.notified()).await.is_ok();
    assert!(one_read, "the page read the one event past the first page");
    assert!(manual.until_waiting(before + 1, Duration::from_secs(30)).await, "the page waits on its bound");
    manual.advance(Duration::from_secs(5)).await;
    let page = anemnez_clock::Clock::system()
        .timeout(Duration::from_secs(5), reading)
        .await
        .expect("the page ends once its bound passes")
        .expect("ran")
        .expect("a page");
    assert_eq!((page.events.len(), page.ended), (1, PageEnd::Waited), "the one event past the first page");
}

/// J's should nested-integers-judged: an integer inside a nested message, a list or a map is judged as a top-level one
/// is, never saturated by the decoder unseen, and named by its path. A map's key is the caller's input, never echoed.
#[test]
fn a_nested_integer_is_judged_and_named_by_its_path() {
    use prost_reflect::prost::Message as _;
    use prost_reflect::prost_types::{
        DescriptorProto, FieldDescriptorProto, FileDescriptorProto, FileDescriptorSet, MessageOptions,
        MethodDescriptorProto, ServiceDescriptorProto,
        field_descriptor_proto::{Label, Type},
    };
    let field = |name: &str, number: i32, label: Label, kind: Type, type_name: Option<&str>| FieldDescriptorProto {
        name: Some(name.into()),
        number: Some(number),
        label: Some(label as i32),
        r#type: Some(kind as i32),
        type_name: type_name.map(str::to_owned),
        json_name: Some(name.into()),
        ..FieldDescriptorProto::default()
    };
    let entry = DescriptorProto {
        name: Some("ByEntry".into()),
        field: vec![
            field("key", 1, Label::Optional, Type::String, None),
            field("value", 2, Label::Optional, Type::Uint64, None),
        ],
        options: Some(MessageOptions { map_entry: Some(true), ..MessageOptions::default() }),
        ..DescriptorProto::default()
    };
    let inner = DescriptorProto {
        name: Some("Inner".into()),
        field: vec![field("timeout_ms", 1, Label::Optional, Type::Uint64, None)],
        ..DescriptorProto::default()
    };
    let outer = DescriptorProto {
        name: Some("Outer".into()),
        field: vec![
            field("inner", 1, Label::Optional, Type::Message, Some(".n.v1.Inner")),
            field("waits", 2, Label::Repeated, Type::Int32, None),
            field("by", 3, Label::Repeated, Type::Message, Some(".n.v1.Outer.ByEntry")),
            field("inners", 4, Label::Repeated, Type::Message, Some(".n.v1.Inner")),
        ],
        nested_type: vec![entry],
        ..DescriptorProto::default()
    };
    let file = FileDescriptorProto {
        name: Some("n.proto".into()),
        package: Some("n.v1".into()),
        syntax: Some("proto3".into()),
        message_type: vec![inner, outer],
        service: vec![ServiceDescriptorProto {
            name: Some("N".into()),
            method: vec![MethodDescriptorProto {
                name: Some("M".into()),
                input_type: Some(".n.v1.Outer".into()),
                output_type: Some(".n.v1.Outer".into()),
                ..MethodDescriptorProto::default()
            }],
            ..ServiceDescriptorProto::default()
        }],
        ..FileDescriptorProto::default()
    };
    let calls = Calls::new(&FileDescriptorSet { file: vec![file] }.encode_to_vec()).expect("the descriptor reads");
    const M: &str = "/n.v1.N/M";
    let secret = "tok_0123456789";
    for (args, expected) in [
        (r#"{"inner": {"timeout_ms": 18446744073709551616}}"#, "`inner.timeout_ms` takes a whole number within uint64"),
        (
            r#"{"inners": [{"timeout_ms": 1}, {"timeout_ms": -1}]}"#,
            "`inners[1].timeout_ms` takes a whole number, 0 or more",
        ),
        (r#"{"waits": [1, 2, 2147483648]}"#, "`waits[2]` takes a whole number within int32"),
        (&format!(r#"{{"by": {{"{secret}": 18446744073709551616}}}}"#), "`by[…]` takes a whole number within uint64"),
    ] {
        let refused = calls.encode(M, args).expect_err(args);
        assert_eq!(refused.name(), "args-mismatch", "{args}");
        let said = refused.to_string();
        assert!(said.contains(expected), "{args}: {said}");
        for value in ["18446744073709551616", "2147483648", secret] {
            assert!(!said.contains(value), "never the value or a map's key: {said}");
        }
    }
    calls
        .encode(M, r#"{"inner": {"timeout_ms": 18446744073709551615}, "waits": [1], "by": {"k": 0}, "inners": [{}]}"#)
        .expect("every value fits");
}
