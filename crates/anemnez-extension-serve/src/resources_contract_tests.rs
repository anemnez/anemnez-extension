//! The Resources contract as compiled (CONTRACT.md §2c; D m/90577, E m/90620): Usage and Gc, requests whose fields are
//! the CLI's own flags, volumes said once, typed retention, every time and count that can be unread said absent, never
//! zero, and Gc long work its product holds as a job (PRODUCT_ARCHITECTURE §5.5; claim resources/gc-limits).

use prost::Message as _;
use prost_types::field_descriptor_proto::Label;
use prost_types::{DescriptorProto, FileDescriptorSet};

use crate::pb::FILE_DESCRIPTOR_SET;

const FILE: &str = "anemnez/extension/v1/resources.proto";

fn message<'a>(set: &'a FileDescriptorSet, name: &str) -> &'a DescriptorProto {
    let file = set.file.iter().find(|f| f.name() == FILE).expect("resources.proto compiled");
    file.message_type.iter().find(|m| m.name() == name).unwrap_or_else(|| panic!("{name}"))
}

/// Usage takes `--store` alone; the answer names whose it is, says each volume once and names its stores' mounts;
/// retention is one typed choice; and each Wall time a walk may not have read, and each count, is optional, so unread
/// is absent and never zero (D's musts a-volume-is-said-once, policy-is-typed, usage-says-whose). Red with any of
/// them dropped or made plain.
#[test]
fn resources_usage_says_whose_each_volume_once_and_unread_as_absent() {
    let set = FileDescriptorSet::decode(FILE_DESCRIPTOR_SET).expect("the contract's descriptor");
    let file = set.file.iter().find(|f| f.name() == FILE).expect("resources.proto");
    let service = file.service.iter().find(|s| s.name() == "Resources").expect("service Resources");
    assert_eq!(service.method.iter().map(|m| m.name()).collect::<Vec<_>>(), ["Usage", "Gc"]);

    let request: Vec<&str> = message(&set, "ResourcesUsageRequest").field.iter().map(|f| f.name()).collect();
    assert_eq!(request, ["store"], "the CLI's flags, one for one");

    let usage = message(&set, "ResourcesUsage");
    let names: Vec<&str> = usage.field.iter().map(|f| f.name()).collect();
    for whose in ["host", "instance", "volumes", "stores"] {
        assert!(names.contains(&whose), "{whose}: {names:?}");
    }
    let store = message(&set, "StoreUsage");
    let field = |name: &str| store.field.iter().find(|f| f.name() == name).unwrap_or_else(|| panic!("{name}"));
    assert_eq!(field("mount").type_name(), "", "a store names its volume's mount, a string");
    for unread in ["bytes", "files", "oldest_unix_ms", "newest_unix_ms", "measured_unix_ms", "budget_bytes"] {
        assert!(field(unread).proto3_optional(), "{unread} is optional: unread is absent");
        assert_eq!(field(unread).label(), Label::Optional);
    }
    assert!(field("cut").name() == "cut" && field("walk_ms").name() == "walk_ms", "a cut walk is said (E m/90620)");
    assert_eq!(field("retention").type_name(), ".anemnez.extension.v1.Retention");
    let retention = message(&set, "Retention");
    assert_eq!(retention.oneof_decl.len(), 1, "one typed choice");
    let keeps: Vec<&str> = retention.field.iter().map(|f| f.name()).collect();
    assert_eq!(keeps, ["keep", "max_age_secs", "max_bytes", "max_count"]);
}

/// Backup says a read no copy covers, apart from one it couldn't read: NOT_COVERED is 3, and UNREAD stays 0, the
/// one that means ask again (D m/92660, E m/92638). Red with NOT_COVERED dropped or renumbered.
#[test]
fn resources_backup_says_not_covered_apart_from_unread() {
    let set = FileDescriptorSet::decode(FILE_DESCRIPTOR_SET).expect("the contract's descriptor");
    let file = set.file.iter().find(|f| f.name() == FILE).expect("resources.proto");
    let backup = file.enum_type.iter().find(|e| e.name() == "Backup").expect("enum Backup");
    let values: Vec<(&str, i32)> = backup.value.iter().map(|v| (v.name(), v.number())).collect();
    assert_eq!(
        values,
        [("BACKUP_UNREAD", 0), ("BACKUP_COVERED", 1), ("BACKUP_EXCLUDED", 2), ("BACKUP_NOT_COVERED", 3)]
    );
    assert_eq!(crate::pb::Backup::NotCovered as i32, 3);
}

/// [resources/gc-limits] (PRODUCT_ARCHITECTURE §5.5; ergon:M/resources-face head 5a): the descriptor says Gc is long work
/// (`runs_to_completion`, with its own bound), so a face starts it through `Jobs.Start` and holds no job itself, and a
/// write, so a carried read never reaches it; its one reply is the outcome `Jobs.Get` answers, its stores capped at 64.
/// Read as a product stating `resources_served` and `jobs_served` describes it, the one that lists it. Red with the long
/// mark dropped or its effect made a read.
#[test]
fn gc_is_described_as_long_work_and_a_write() {
    use anemnez_extension::options::{Effect, ResultShape};
    let methods = anemnez_extension::descriptor::check_descriptor(&product(true, true)).expect("the product admitted");
    let gc = methods.iter().find(|m| m.path == "/anemnez.extension.v1.Resources/Gc").expect("Gc is described");
    assert!(gc.options.runs_to_completion, "long work, held as a job: {:?}", gc.options);
    assert!(gc.options.bound_secs.is_some(), "a long method states its own bound");
    assert_eq!(gc.options.effect, Effect::Write, "a GC frees bytes, a dry run included: one shape");
    assert_eq!(gc.options.result, ResultShape::One);
    assert_eq!(gc.output_type, ".anemnez.extension.v1.ResourcesGcOutcome", "Jobs.Get's reply is the outcome itself");
    assert_eq!(gc.output_at_most, [("stores".to_owned(), 64)]);
}

/// The Gc outcome is read by value (PRODUCT_ARCHITECTURE §5.5): the request is the CLI's two flags; each store says what
/// it freed (on a dry run, would free) and kept, each count optional so unread is absent and never 0; why it kept and
/// how it was collected are enums whose zero is unread, and state and data are each kept by their own name. Red with a
/// count made plain or an enum's zero made a judgment.
#[test]
fn a_gc_outcome_says_freed_and_kept_by_value() {
    let set = FileDescriptorSet::decode(FILE_DESCRIPTOR_SET).expect("the contract's descriptor");
    let request: Vec<&str> = message(&set, "ResourcesGcRequest").field.iter().map(|f| f.name()).collect();
    assert_eq!(request, ["store", "dry_run"], "the CLI's flags, one for one");
    let outcome: Vec<&str> = message(&set, "ResourcesGcOutcome").field.iter().map(|f| f.name()).collect();
    assert_eq!(outcome, ["host", "instance", "stores", "dry_run", "said"]);

    let store = message(&set, "StoreGc");
    let field = |name: &str| store.field.iter().find(|f| f.name() == name).unwrap_or_else(|| panic!("{name}"));
    for unread in ["freed_bytes", "freed_files", "kept_bytes"] {
        assert!(field(unread).proto3_optional(), "{unread} is optional: unread is absent");
    }
    assert_eq!(field("class").type_name(), ".anemnez.extension.v1.StoreClass");
    assert_eq!(field("kept_why").type_name(), ".anemnez.extension.v1.GcKept");
    assert_eq!(field("how").type_name(), ".anemnez.extension.v1.GcHow");

    let file = set.file.iter().find(|f| f.name() == FILE).expect("resources.proto");
    let values = |name: &str| -> Vec<(String, i32)> {
        let found = file.enum_type.iter().find(|e| e.name() == name).unwrap_or_else(|| panic!("{name}"));
        found.value.iter().map(|v| (v.name().to_owned(), v.number())).collect()
    };
    let kept = values("GcKept");
    assert_eq!(kept[0], ("GC_KEPT_UNREAD".to_owned(), 0), "zero is unread, never safe to free");
    for never in ["GC_KEPT_STATE_NEVER", "GC_KEPT_DATA_NEVER", "GC_KEPT_NOT_ON_REMOTE", "GC_KEPT_LAST_USE_UNREAD"] {
        assert!(kept.iter().any(|(n, _)| n == never), "{never}: {kept:?}");
    }
    let how = values("GcHow");
    assert_eq!(how[0], ("GC_HOW_UNREAD".to_owned(), 0), "zero is unread, never collected");
    // E's must a-budget-trim-has-a-name (m/94057): a store trimmed to its budget, or for the volume's floor, while every
    // entry was inside its retention, is said as such, never as retention or unread.
    for way in [
        "GC_HOW_RETENTION",
        "GC_HOW_BUDGET",
        "GC_HOW_FLOOR",
        "GC_HOW_LOG_COMPACTION",
        "GC_HOW_SNAPSHOT",
        "GC_HOW_NOT_RUN",
    ] {
        assert!(how.iter().any(|(n, _)| n == way), "{way}: {how:?}");
    }
}

const GC: &str = "/anemnez.extension.v1.Resources/Gc";

/// `field`'s key and `bytes`, length-delimited: how a descriptor's raw parts are written.
fn ld(field: u32, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 8);
    prost::encoding::encode_key(field, prost::encoding::WireType::LengthDelimited, &mut out);
    prost::encoding::encode_varint(bytes.len() as u64, &mut out);
    out.extend_from_slice(bytes);
    out
}

/// A product taking the contract's protos as they compile, its own service `herald.v2.Herald` beside `Resources`
/// stating `resources_served` and `jobs_served` as asked, and its own method named `Gc` too: what the product's
/// `Describe` would serve.
fn product(resources_served: bool, jobs_served: bool) -> Vec<u8> {
    let own = crate::pb::ServiceOptions {
        contract: "herald".into(),
        version: "2.0.0".into(),
        cursor_scope: crate::pb::CursorScope::Instance as i32,
        resources_served,
        jobs_served,
        ..Default::default()
    };
    let own_gc = crate::pb::MethodOptions {
        description: "Collect the trains this product holds.".into(),
        result: Some(crate::pb::Result { shape: Some(crate::pb::result::Shape::One(crate::pb::result::One {})) }),
        effect: crate::pb::Effect::Read as i32,
        presence: crate::pb::Presence::Full as i32,
        permission: crate::pb::Permission::Allow as i32,
        callers: crate::pb::Callers::Agent as i32,
        ..Default::default()
    };
    let method = [
        ld(1, b"Gc"),
        ld(2, b".anemnez.extension.v1.ResourcesGcRequest"),
        ld(3, b".anemnez.extension.v1.ResourcesGcOutcome"),
        ld(4, &ld(anemnez_extension::descriptor::METHOD_OPTIONS_FIELD, &own_gc.encode_to_vec())),
    ]
    .concat();
    let service = [
        ld(1, b"Herald"),
        ld(2, &method),
        ld(3, &ld(anemnez_extension::descriptor::SERVICE_OPTIONS_FIELD, &own.encode_to_vec())),
    ]
    .concat();
    let file = [ld(1, b"herald/v2/herald.proto"), ld(2, b"herald.v2"), ld(6, &service)].concat();
    [FILE_DESCRIPTOR_SET, &ld(1, &file)].concat()
}

/// What `product`'s agents are offered: every tool's name, flattened as Agora and every bridge flatten it.
fn tools(fds: &[u8]) -> Vec<String> {
    let served = anemnez_extension::descriptor::services_of(fds).expect("its contracts read");
    let methods = anemnez_extension::descriptor::check_descriptor(fds).expect("the product admitted");
    let registry = anemnez_extension::describe::Registry::Undeclared;
    let tools = anemnez_extension::mcp::flatten_served(&served, &methods, &registry).expect("its face flattens");
    tools.into_iter().map(|tool| tool.name).collect()
}

/// D's must [a-shared-method-says-its-contract] (m/94616): `Resources` is a shared contract, `resources`, so its `Gc`
/// is the tool `resources_gc`, as `config_set` reads `config set`, by the one `mcp::tool_name`; never `gc`, which says
/// nothing of what is collected, and the product's own method may still be `Gc`, its tool `gc`. Red with `Resources`
/// unmarked: both flatten to `gc` and the product is refused `flattened-name-twice`.
#[test]
fn a_shared_method_says_its_contract() {
    let fds = product(true, true);
    let served = anemnez_extension::descriptor::services_of(&fds).expect("its contracts read");
    let resources = served.iter().find(|s| s.service == "anemnez.extension.v1.Resources").expect("Resources declares");
    assert!(resources.options.shared, "a contract served by many products: {:?}", resources.options);
    assert_eq!(resources.options.contract, "resources");
    assert_eq!(anemnez_extension::mcp::tool_name(GC, &served), "resources_gc");
    assert_eq!(anemnez_extension::mcp::tool_name("/herald.v2.Herald/Gc", &served), "gc", "the product's own");
    let own = anemnez_extension::descriptor::own_of(&fds).expect("the product's own");
    assert_eq!(own.service, "herald.v2.Herald", "a shared contract never names the namespace");
}

/// D's must [listed-only-where-it-runs] (m/94616): a product whose own service states both `resources_served` and
/// `jobs_served` lists `resources_gc`, long work a write, and describes Gc as the contract says it: long, its own bound,
/// a write, its one reply the outcome `Jobs.Get` answers. Red with `Resources` unmarked (no `resources_gc`).
#[test]
fn a_product_stating_both_lists_resources_gc() {
    let fds = product(true, true);
    let listed = tools(&fds);
    assert!(listed.contains(&"resources_gc".to_owned()), "{listed:?}");
    assert!(listed.contains(&"gc".to_owned()), "the product's own: {listed:?}");
    let methods = anemnez_extension::descriptor::check_descriptor(&fds).expect("the product admitted");
    assert!(methods.iter().any(|m| m.path == GC), "Gc is described");
}

/// D's must [listed-only-where-it-runs] (m/94616): a product stating only one of `resources_served` and `jobs_served`,
/// or neither, neither lists nor describes Gc, since its agents would meet a write that answers Unimplemented; its own
/// `gc` stays. Red with check_descriptor admitting every annotated method in the set.
#[test]
fn a_product_stating_one_or_neither_lists_no_resources_gc() {
    for (resources_served, jobs_served) in [(true, false), (false, true), (false, false)] {
        let fds = product(resources_served, jobs_served);
        let listed = tools(&fds);
        let stated = format!("resources_served {resources_served}, jobs_served {jobs_served}");
        assert!(!listed.iter().any(|t| t.contains("gc") && t != "gc"), "{stated}: {listed:?}");
        assert!(listed.contains(&"gc".to_owned()), "{stated}: the product's own stays: {listed:?}");
        let methods = anemnez_extension::descriptor::check_descriptor(&fds).expect("the product admitted");
        assert!(!methods.iter().any(|m| m.path == GC), "{stated}: Gc isn't described");
    }
}
