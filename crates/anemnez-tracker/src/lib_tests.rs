//! The contract's rows: tracker.v1 compiles beside extension.v1's options, and every method passes check_descriptor as
//! a product serves it, beside a product's own service (its three services are shared, so alone they would be
//! own-missing), with the options TRACKER.md gives each. The descriptor set is protoc's own, built in a temp directory
//! from the text a consumer gets.

use anemnez_extension::descriptor::{Method, check_descriptor};
use anemnez_extension::options::{Callers, Effect, Permission, Presence, Repeat, ResultShape};
use prost::Message as _;
use prost_types::{DescriptorProto, FileDescriptorProto, FileDescriptorSet};

/// The least a product serving tracker.v1 says of itself: its own contract, scope and guidance, which the shared ones
/// take from it.
const PRODUCT: (&str, &str) = (
    "tracker/fixture/v1/fixture.proto",
    r#"syntax = "proto3";
package tracker.fixture.v1;
import "anemnez/extension/v1/options.proto";
service Fixture {
  option (anemnez.extension.v1.anemnez_service) = {
    contract: "tracker-fixture" version: "0.1.0" cursor_scope: INSTANCE guidance: "A product serving tracker.v1."
  };
}
"#,
);

/// protoc's FileDescriptorSet, imports included, of tracker.v1 as `write_files` writes it, with `beside` (a product's
/// own protos) compiled in the same run.
fn compiled(beside: &[(&str, &str)]) -> Vec<u8> {
    let temp = tempfile::tempdir().expect("a temp dir");
    let include = temp.path().join("include");
    anemnez_extension::protos::write_all(&include).expect("extension.v1's protos written");
    anemnez_extension::protos::write_files(&include, &super::protos::FILES).expect("tracker.v1 written");
    anemnez_extension::protos::write_files(&include, beside).expect("the product's own written");
    let set = temp.path().join("tracker.fds");
    let mut args = vec![
        format!("--proto_path={}", include.display()),
        "--include_imports".to_owned(),
        format!("--descriptor_set_out={}", set.display()),
    ];
    args.extend(beside.iter().chain(&super::protos::FILES).map(|(path, _)| (*path).to_owned()));
    let protoc = std::env::var_os("PROTOC").unwrap_or_else(|| "protoc".into());
    let done = std::process::Command::new(protoc).args(&args).output().expect("protoc runs");
    assert!(done.status.success(), "protoc refused tracker.v1: {}", String::from_utf8_lossy(&done.stderr));
    std::fs::read(&set).expect("protoc wrote the set")
}

/// tracker.v1 as a product serves it, every method checked.
fn served() -> Vec<Method> {
    check_descriptor(&compiled(&[PRODUCT])).unwrap_or_else(|refusals| panic!("tracker.v1 refused: {refusals:#?}"))
}

/// tracker.v1's own file in protoc's set.
fn tracker_file(set: &FileDescriptorSet) -> &FileDescriptorProto {
    set.file.iter().find(|f| f.package() == "anemnez.tracker.v1").expect("tracker.v1 in its own set")
}

fn message<'a>(file: &'a FileDescriptorProto, name: &str) -> &'a DescriptorProto {
    file.message_type.iter().find(|m| m.name() == name).unwrap_or_else(|| panic!("{name} is declared"))
}

/// TRACKER.md every-tracker-method-passes-the-descriptor-check: every method of Issues, Comments and Transitions passes
/// the extension contract's descriptor check beside a product's own, and nothing else is offered (no Intake, D m/79437
/// ruling 1). Red with a method's effect, permission or result dropped.
#[test]
fn every_tracker_method_passes_the_extension_contracts_descriptor_check() {
    let mut offered: Vec<String> = served().into_iter().map(|m| m.path).collect();
    offered.sort_unstable();
    assert_eq!(
        offered,
        [
            "/anemnez.tracker.v1.Comments/Add",
            "/anemnez.tracker.v1.Comments/List",
            "/anemnez.tracker.v1.Issues/Get",
            "/anemnez.tracker.v1.Transitions/Apply",
            "/anemnez.tracker.v1.Transitions/List",
        ],
        "every Issues, Comments and Transitions method is offered, and no other"
    );
}

/// tracker.v1 alone is no product: with no own service beside it, it's refused as own-missing, never served as one.
#[test]
fn tracker_alone_is_refused_as_no_products_own() {
    let refused = check_descriptor(&compiled(&[])).expect_err("tracker.v1 alone is refused");
    assert!(format!("{refused:?}").contains("OwnMissing"), "{refused:#?}");
}

/// What a consumer writes with the one writer is the text this crate exports, each file where its import names it.
#[test]
fn every_tracker_proto_is_written_where_its_import_names_it() {
    let at = tempfile::tempdir().expect("a temp dir");
    anemnez_extension::protos::write_files(at.path(), &super::protos::FILES).expect("written");
    for (path, text) in super::protos::FILES {
        let written = std::fs::read_to_string(at.path().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
        assert_eq!(written, text, "{path} is written as exported");
    }
    let declared = super::protos::FILES.iter().filter(|(path, _)| path.starts_with("anemnez/tracker/v1/")).count();
    assert_eq!(declared, 1, "tracker.proto, under the include path its package names");
}

/// TRACKER.md §3 and §4: every method is an agent's own call (callers AGENT, FULL); the reads are READ and ALLOW, Get
/// one issue, Comments.List a cursor and Transitions.List at most 32; the writes change the tracker (ACT) and ask
/// (ASK), each one result, and each is the same call by its `intent`, so an unanswered write settles by reading for it
/// and is never sent twice. Red with any of them changed or dropped.
#[test]
fn every_tracker_method_carries_the_options_its_contract_gives_it() {
    let methods = served();
    let tracker: Vec<&Method> = methods.iter().filter(|m| m.path.starts_with("/anemnez.tracker.v1.")).collect();
    let wanted = [
        ("Issues/Get", Effect::Read, Permission::Allow, ResultShape::One, None),
        ("Comments/List", Effect::Read, Permission::Allow, ResultShape::Cursor, None),
        ("Comments/Add", Effect::Act, Permission::Ask, ResultShape::One, Some("intent")),
        ("Transitions/List", Effect::Read, Permission::Allow, ResultShape::Bound(32), None),
        ("Transitions/Apply", Effect::Act, Permission::Ask, ResultShape::One, Some("intent")),
    ];
    assert_eq!(tracker.len(), wanted.len(), "a row for every tracker method");
    for (op, effect, permission, result, same_by) in wanted {
        let path = format!("/anemnez.tracker.v1.{op}");
        let o = &tracker.iter().find(|m| m.path == path).unwrap_or_else(|| panic!("{op} is offered")).options;
        assert_eq!((o.effect, o.permission, o.result), (effect, permission, result), "{op}");
        let repeat = match &o.repeat {
            Repeat::SameBy { field, .. } => Some(field.as_str()),
            _ => None,
        };
        assert_eq!(repeat, same_by, "{op}'s repeat: {:?}", o.repeat);
        assert_eq!((o.callers, o.presence, o.person_act), (Callers::Agent, Presence::Full, false), "{op}");
    }
}

/// TRACKER.md every-answer-carries-the-current-key: each reply carries the issue's key as the tracker answers it now,
/// Get's in its Issue and every other at its top. Red with a reply's key dropped.
#[test]
fn every_tracker_answer_carries_the_current_key() {
    let set = FileDescriptorSet::decode(compiled(&[]).as_slice()).expect("protoc's set");
    let file = tracker_file(&set);
    for reply in ["Issue", "ListCommentsReply", "AddCommentReply", "ListTransitionsReply", "ApplyReply"] {
        let key = message(file, reply).field.iter().find(|f| f.name() == "key");
        assert_eq!(key.map(|f| f.number()), Some(1), "{reply} carries the current key first");
    }
    let get = message(file, "GetReply");
    assert!(get.field.iter().any(|f| f.type_name() == ".anemnez.tracker.v1.Issue"), "Get answers an Issue");
}

/// TRACKER.md a-status-with-no-category-is-refused-by-name, every-refusal-names-its-cause-and-fix and
/// the-same-intent-with-other-words-is-refused: the categories are Jira's three (D m/79437 ruling 3) with no category
/// apart from NEW, and a refusal is one of §5's seven causes, each with its fix and what it names, `intent-taken` the
/// first request's digest (E m/93368). Red with a fourth category, or a cause or the digest dropped.
#[test]
fn every_tracker_refusal_names_its_cause_and_a_status_its_category() {
    let set = FileDescriptorSet::decode(compiled(&[]).as_slice()).expect("protoc's set");
    let file = tracker_file(&set);
    let values = |name: &str| -> Vec<String> {
        let found = file.enum_type.iter().find(|e| e.name() == name).unwrap_or_else(|| panic!("{name}"));
        found.value.iter().filter(|v| v.number() != 0).map(|v| v.name().to_owned()).collect()
    };
    assert_eq!(values("Category"), ["NEW", "IN_PROGRESS", "DONE"], "three categories, and none of them unset");
    let causes = [
        "NOT_FOUND",
        "NO_SUCH_TRANSITION",
        "REQUIRED_FIELD_MISSING",
        "NOT_GRANTED",
        "UNCATEGORIZED",
        "THROTTLED",
        "INTENT_TAKEN",
    ];
    assert_eq!(values("UnmetKind"), causes, "every cause TRACKER.md §5 names");
    let unmet: Vec<&str> = message(file, "Unmet").field.iter().map(|f| f.name()).collect();
    for said in ["kind", "subject", "fix", "moves", "fields", "capability", "retry_after_secs", "first_digest"] {
        assert!(unmet.contains(&said), "Unmet says {said}: {unmet:?}");
    }
    let capped = anemnez_extension::at_most::capped_fields(&compiled(&[])).expect("every cap reads");
    let cap = anemnez_extension::at_most::of(&capped, ".anemnez.tracker.v1.Refused");
    assert_eq!(cap, [("unmet".to_owned(), u32::try_from(causes.len()).expect("seven"))], "at most one of each cause");
}

/// TRACKER.md §4: Apply's outcome says each reading of the issue apart, landed (with `already` when it was in `to`
/// before any call), theirs, lost, unclear and refused, and Add's landed, unclear and refused, so a caller never reads
/// someone else's move as its own landing, nor an unclear write as lost. Lost's `from` can be absent, as it is when a
/// retry finds its own intent on an issue moved since and reads no `from` (E m/93368). Red with an outcome dropped, or
/// `from` made a plain field.
#[test]
fn a_tracker_write_says_each_reading_apart() {
    let set = FileDescriptorSet::decode(compiled(&[]).as_slice()).expect("protoc's set");
    let file = tracker_file(&set);
    let outcome = |reply: &str| -> Vec<&str> {
        let m = message(file, reply);
        m.field.iter().filter(|f| f.oneof_index.is_some()).map(|f| f.name()).collect()
    };
    assert_eq!(outcome("ApplyReply"), ["landed", "theirs", "lost", "unclear", "refused"]);
    assert_eq!(outcome("AddCommentReply"), ["landed", "unclear", "refused"]);
    let landed: Vec<&str> = message(file, "Landed").field.iter().map(|f| f.name()).collect();
    assert!(landed.contains(&"already"), "landed says it was already in `to`, no call made: {landed:?}");
    let from = message(file, "Lost").field.iter().find(|f| f.name() == "from").expect("lost says from");
    assert_eq!(from.type_name(), ".anemnez.tracker.v1.Status", "lost's from is a Status, which can be absent");
    let unclear: Vec<&str> = message(file, "Unclear").field.iter().map(|f| f.name()).collect();
    assert!(unclear.contains(&"intent"), "unclear is said with its intent: {unclear:?}");
}

/// Every list a one-result answer reaches states its own most, below its top level too: J's census of uncapped nested
/// lists is empty for tracker.v1, so the rule it will become finds nothing here. Red with a cap dropped.
#[test]
fn every_list_a_tracker_answer_carries_is_capped() {
    let uncapped = anemnez_extension::at_most::uncapped_nested(&compiled(&[PRODUCT])).expect("the census walks");
    let tracker: Vec<&String> = uncapped.iter().filter(|f| f.starts_with("anemnez.tracker.v1.")).collect();
    assert!(tracker.is_empty(), "uncapped lists in tracker.v1's one-result answers: {tracker:?}");
}
