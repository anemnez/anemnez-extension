//! The Rust types and the protos say the same thing: every enum here has exactly its proto's values.

use crate::health::State;
use crate::protos;

/// The lines inside `<kind> <name> { … }` in `proto` that assign a number, comments skipped.
fn assignments<'a>(proto: &'a str, kind: &str, name: &str) -> Vec<&'a str> {
    let start = proto.find(&format!("{kind} {name} {{")).unwrap_or_else(|| panic!("{kind} {name} is in the proto"));
    let body = &proto[start..];
    let body = &body[body.find('{').unwrap_or(0) + 1..body.find('}').unwrap_or(body.len())];
    body.lines()
        .map(str::trim)
        .filter(|l| !l.starts_with("//") && l.contains('='))
        .filter_map(|l| l.split('=').next())
        .collect()
}

/// The value names of `enum <name> { … }` in `proto`, without the `*_UNSPECIFIED` zero.
fn proto_enum(proto: &str, name: &str) -> Vec<String> {
    assignments(proto, "enum", name)
        .into_iter()
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.ends_with("_UNSPECIFIED"))
        .collect()
}

fn names<T: serde::Serialize>(values: &[T]) -> Vec<String> {
    values
        .iter()
        .map(|v| serde_json::to_value(v).ok().and_then(|j| j.as_str().map(String::from)).unwrap_or_default())
        .collect()
}

#[test]
fn every_health_state_is_the_protos() {
    let rust: Vec<String> = State::ALL.iter().map(|s| s.proto_name().to_owned()).collect();
    assert_eq!(rust, proto_enum(protos::HEALTH, "State"));
    assert_eq!(names(&State::ALL), rust, "serde writes the proto's names");
}

#[test]
fn every_option_enum_is_the_protos() {
    use crate::options::*;
    assert_eq!(names(&[Effect::Read, Effect::Write, Effect::Act]), proto_enum(protos::OPTIONS, "Effect"));
    assert_eq!(
        names(&[Presence::Full, Presence::Minimal, Presence::Index, Presence::Hidden]),
        proto_enum(protos::OPTIONS, "Presence")
    );
    assert_eq!(
        names(&[Permission::Allow, Permission::Ask, Permission::Deny]),
        proto_enum(protos::OPTIONS, "Permission")
    );
    assert_eq!(names(&[Callers::Agent, Callers::Product, Callers::Owner]), proto_enum(protos::OPTIONS, "Callers"));
    assert_eq!(names(&[Session::Opens, Session::Within, Session::Closes]), proto_enum(protos::OPTIONS, "Session"));
    assert_eq!(names(&[CursorScope::Swarm, CursorScope::Instance]), proto_enum(protos::OPTIONS, "CursorScope"));
    use crate::settle::Settle;
    assert_eq!(names(&[Settle::ByReadBack, Settle::Resend]), proto_enum(protos::OPTIONS, "Settle"));
}

#[test]
fn the_protos_are_the_extension_package() {
    for proto in [protos::OPTIONS, protos::EVENTS, protos::HEALTH, protos::TEACHING] {
        assert!(proto.contains("package anemnez.extension.v1;"), "one package, renamed once");
        let code = proto.lines().filter(|l| !l.trim_start().starts_with("//")).any(|l| l.contains("fabric"));
        assert!(!code, "no platform in the contract (a comment may say where it came from)");
    }
}

#[test]
fn every_proto_is_written_where_its_import_names_it() {
    let root = std::env::temp_dir().join(format!("anemnez-extension-protos-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&root));
    protos::write_all(&root).expect("written");
    for (path, text) in protos::FILES {
        assert_eq!(std::fs::read_to_string(root.join(path)).expect("read"), text, "{path}");
    }
    protos::write_all(&root).expect("idempotent");
    drop(std::fs::remove_dir_all(&root));
}

/// The field names of `message <name> { … }` in `proto`.
fn proto_fields(proto: &str, name: &str) -> Vec<String> {
    assignments(proto, "message", name)
        .into_iter()
        .filter_map(|l| l.split_whitespace().last().map(str::to_owned))
        .collect()
}

/// The keys serde writes for `value`, every optional one present.
fn keys<T: serde::Serialize>(value: &T) -> Vec<String> {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_object().map(|o| o.keys().cloned().collect()))
        .unwrap_or_default()
}

#[test]
fn health_and_restart_cost_carry_the_protos_fields() {
    use crate::health::{Health, Part, RestartCost};
    let cost = RestartCost { line: "l".into(), secs: Some(1) };
    let mut ours = keys(&cost);
    ours.sort();
    let mut theirs = proto_fields(protos::HEALTH, "RestartCost");
    theirs.sort();
    assert_eq!(ours, theirs, "RestartCost");
    let health = Health {
        state: State::Serving,
        parts: vec![Part { name: "p".into(), state: State::Serving, detail: "d".into(), since: 1 }],
        as_of: "c".into(),
        detail: "d".into(),
        restart_cost: Some(cost),
    };
    let mut ours = keys(&health);
    // `groups` is read by `health::groups_of` over the same bytes (wire::HealthGroups, J m/39914), as DescribeEvents
    // reads DescribeReply's registry: Health holds every other field.
    ours.push("groups".into());
    ours.sort();
    let mut theirs = proto_fields(protos::HEALTH, "HealthReply");
    theirs.sort();
    assert_eq!(ours, theirs, "HealthReply");
}

/// `describe::DescribeReply` is the proto's message, field for field and number for number.
#[test]
fn the_describe_reply_is_the_protos() {
    let fields: Vec<String> = assignments(protos::OPTIONS, "message", "DescribeReply")
        .into_iter()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    assert_eq!(
        fields,
        [
            "bytes file_descriptor_set",
            "string digest",
            "repeated MethodShown shown",
            "optional EventRegistry registry",
            "string instance",
            "string run",
            "optional uint64 grants_generation"
        ],
        "DescribeReply holds 1 to 3; DescribeEvents holds 4 over the same bytes (CONTRACT.md §1a); 5 is the answering \
         instance, 6 this serve's run and 7 the grants' generation a per-caller answer read, all outside the digest \
         (§7, §1a, shown-is-the-admission)"
    );
    let events: Vec<String> = assignments(protos::OPTIONS, "message", "EventRegistry")
        .into_iter()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    assert_eq!(events, ["repeated bytes entries"]);
    let declared = crate::describe::reply_with(vec![7], Some(crate::describe::EventRegistry::new(vec![vec![1]])));
    assert_eq!(declared.last_chunk::<5>(), Some(&[0x22, 3, 0x0a, 1, 1]), "registry is 4, entries is 1");
    let reply = crate::describe::reply(vec![7]);
    let bytes = reply.to_bytes();
    assert_eq!((bytes[0], bytes[3]), (0x0a, 0x12), "file_descriptor_set is 1, digest is 2");
}

/// `describe::MethodShown`, its `seen` oneof and `Shown` are the proto's, field for field and number for number;
/// `Hidden` is empty in both. (The numbers themselves are held on the wire by describe's own row.)
#[test]
fn the_method_shown_messages_are_the_protos() {
    let fields = |message: &str| -> Vec<String> {
        assignments(protos::OPTIONS, "message", message)
            .into_iter()
            .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect()
    };
    assert_eq!(fields("MethodShown"), ["string path", "Hidden hidden", "Shown shown"], "to the oneof's end");
    assert_eq!(fields("Shown"), ["Presence presence", "Permission permission"]);
    assert!(fields("Hidden").is_empty());
    let proto = protos::OPTIONS;
    let method = &proto[proto.find("message MethodShown {").expect("MethodShown")..];
    let why = method.lines().find(|l| l.contains("string why")).expect("why is in MethodShown");
    assert_eq!(why.trim(), "string why = 4;");
}

/// `describe::CallRequest` and `CallReply` are the proto's messages, each one bytes field numbered 1.
#[test]
fn the_events_call_messages_are_the_protos() {
    let field = |message: &str| -> Vec<String> {
        assignments(protos::EVENTS, "message", message)
            .into_iter()
            .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect()
    };
    assert_eq!(field("CallRequest"), ["bytes request"]);
    assert_eq!(field("CallReply"), ["bytes reply"]);
    assert_eq!(field("WatchRequest"), ["bytes request"]);
    assert_eq!(field("WatchFrame"), ["bytes frame"]);
    use prost::Message;
    let bytes = crate::describe::CallRequest { request: vec![9] }.encode_to_vec();
    assert_eq!(bytes, [0x0a, 1, 9], "request is field 1");
}

/// The outcome types' enums are teaching.proto's, value for value: RetryClass by its proto names (its serde names
/// are Substrate's own, `Blanket` and `Scoped`, which stored gate decisions carry), and Holder likewise.
#[test]
fn every_teaching_enum_is_the_protos() {
    use crate::teaching::{Holder, RetryClass};
    let retry: Vec<String> = RetryClass::ALL.iter().map(|c| c.proto_name().to_owned()).collect();
    assert_eq!(retry, proto_enum(protos::TEACHING, "RetryClass"));
    let holders: Vec<String> = Holder::ALL.iter().map(|h| h.proto_name().to_owned()).collect();
    assert_eq!(holders, proto_enum(protos::TEACHING, "Holder"));
}
