//! The Logs contract as compiled (CONTRACT.md §2b; D m/87899): its two methods, and requests whose fields are the CLI's
//! own flags, one for one, so every face generated from them takes the same arguments by the same names (rule 15).

use prost::Message as _;
use prost_types::FileDescriptorSet;

use crate::pb::FILE_DESCRIPTOR_SET;

/// The `(name, number)` of each field of `message`, in declared order.
fn fields(set: &FileDescriptorSet, message: &str) -> Vec<(String, i32)> {
    let file = set.file.iter().find(|f| f.name() == "anemnez/extension/v1/logs.proto").expect("logs.proto compiled");
    let found = file.message_type.iter().find(|m| m.name() == message).unwrap_or_else(|| panic!("{message}"));
    found.field.iter().map(|f| (f.name().to_owned(), f.number())).collect()
}

/// Tail and Query read the same choice of lines by the CLI's flags, numbered alike, and Query adds only its cursor. Red
/// with a field renamed away from its flag, or Query's renumbered.
#[test]
fn the_logs_requests_are_the_clis_flags_one_for_one() {
    let set = FileDescriptorSet::decode(FILE_DESCRIPTOR_SET).expect("the contract's descriptor");
    let flags = ["since", "until", "level", "trace", "contains", "limit"];
    let tail = fields(&set, "LogsTailRequest");
    let named: Vec<&str> = tail.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(named, flags, "Tail's fields are the flags");
    let mut query = fields(&set, "LogsQueryRequest");
    assert_eq!(query.pop(), Some(("after".to_owned(), 7)), "Query adds its cursor last");
    assert_eq!(query, tail, "Query's choice is Tail's, numbered alike");

    let file = set.file.iter().find(|f| f.name() == "anemnez/extension/v1/logs.proto").expect("logs.proto");
    let service = file.service.iter().find(|s| s.name() == "Logs").expect("service Logs");
    let methods: Vec<&str> = service.method.iter().map(|m| m.name()).collect();
    assert_eq!(methods, ["Tail", "Query"]);
}
