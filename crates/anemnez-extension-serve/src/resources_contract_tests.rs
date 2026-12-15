//! The Resources contract as compiled (CONTRACT.md §2c; D m/90577, E m/90620): one method, a request whose fields are
//! the CLI's own flags, volumes said once, typed retention, and every time that can be unread said absent, never zero.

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
    assert_eq!(service.method.iter().map(|m| m.name()).collect::<Vec<_>>(), ["Usage"]);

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

/// [an-undeclared-store-is-said] (claim resources/stores-declared; ergon:D/sb-resources-stores-declared): the answer
/// names each directory no declared store claims, as field 7, its bytes optional so a walk that didn't run whole is
/// absent, never zero; and each root it couldn't read, as field 8, apart, so an unread root is never read as holding
/// none. Both lists are whole within their caps. Red with either dropped, renumbered or uncapped, or bytes made plain.
#[test]
fn resources_usage_names_each_undeclared_dir_and_each_unread_root() {
    let set = FileDescriptorSet::decode(FILE_DESCRIPTOR_SET).expect("the contract's descriptor");
    let usage = message(&set, "ResourcesUsage");
    let field = |name: &str| usage.field.iter().find(|f| f.name() == name).unwrap_or_else(|| panic!("{name}"));
    assert_eq!((field("undeclared").number(), field("undeclared").label()), (7, Label::Repeated));
    assert_eq!(field("undeclared").type_name(), ".anemnez.extension.v1.UndeclaredDir");
    assert_eq!((field("roots_unread").number(), field("roots_unread").label()), (8, Label::Repeated));
    let dir = message(&set, "UndeclaredDir");
    let names: Vec<(&str, i32)> = dir.field.iter().map(|f| (f.name(), f.number())).collect();
    assert_eq!(names, [("dir", 1), ("bytes", 2)]);
    let bytes = dir.field.iter().find(|f| f.name() == "bytes").expect("bytes");
    assert!(bytes.proto3_optional(), "bytes is optional: a walk that didn't run whole is absent");
    let capped = anemnez_extension::at_most::capped_fields(FILE_DESCRIPTOR_SET).expect("the caps read");
    let cap =
        |f: &str| capped.iter().find(|c| c.message.ends_with("ResourcesUsage") && c.field == f).map(|c| c.at_most);
    assert_eq!((cap("undeclared"), cap("roots_unread")), (Some(64), Some(8)), "each list is whole within its cap");
}
