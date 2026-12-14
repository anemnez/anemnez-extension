//! `anemnez_field.at_most`'s rows (ergon:M/forge-open-reply-said): a one-result reply may carry a list of its own one
//! thing that states its cap, every misplaced cap is refused by name, and the nested lists a one-result reply reaches
//! are counted, never refused.

use prost::Message;
use prost_types::field_descriptor_proto::{Label, Type};
use prost_types::{FileDescriptorProto, ServiceDescriptorProto};

use super::{CappedField, Element, Past, Unread, capped_fields, past, uncapped_nested};
use crate::descriptor::tests::{good, ld, method};
use crate::descriptor::{DescriptorRefusal, check_descriptor, wire};
use crate::media::tests::{message, tagged_field};
use crate::media::wire::FieldOptions;

fn at_most(n: u32) -> Option<FieldOptions> {
    Some(FieldOptions { media: String::new(), filled: 0, at_most: Some(n), ..FieldOptions::default() })
}

fn list(name: &str, number: i32, options: Option<FieldOptions>) -> Vec<u8> {
    tagged_field(name, number, (Type::String, Label::Repeated), options)
}

/// One file of `messages` (raw, so field options travel) and one service `Forge` of `methods`.
fn file(messages: Vec<Vec<u8>>, methods: Vec<Vec<u8>>) -> Vec<u8> {
    let mut file = FileDescriptorProto {
        name: Some("forge.proto".into()),
        package: Some("forge.v1".into()),
        ..Default::default()
    }
    .encode_to_vec();
    for m in messages {
        file.extend(ld(4, &m));
    }
    let mut service = ServiceDescriptorProto { name: Some("Forge".into()), ..Default::default() }.encode_to_vec();
    for m in methods {
        service.extend(ld(2, &m));
    }
    file.extend(ld(6, &service));
    ld(1, &file)
}

fn open(result: wire::Shape) -> Vec<u8> {
    let options = wire::MethodOptions { result: Some(wire::Result { shape: Some(result) }), ..good() };
    method("Open", ".forge.v1.OpenRequest", ".forge.v1.OpenReply", Some(&options))
}

fn one() -> wire::Shape {
    wire::Shape::One(wire::Empty {})
}

fn request() -> Vec<u8> {
    message("OpenRequest", vec![tagged_field("title", 1, (Type::String, Label::Optional), None)], vec![])
}

/// The settled shape (c): a one-result reply whose list states its cap is admitted, the method stays `one`, and the
/// cap reaches the method as written; the same list with no cap is still an unbounded collection. Red with the cap
/// unread by the collection check.
#[test]
fn a_one_result_reply_may_carry_a_capped_list() {
    let capped = message("OpenReply", vec![list("said", 5, at_most(8))], vec![]);
    let methods = check_descriptor(&file(vec![request(), capped], vec![open(one())])).expect("admitted");
    assert_eq!(methods[0].options.result, crate::options::ResultShape::One);
    assert_eq!(methods[0].output_at_most, vec![("said".to_owned(), 8)]);
    let uncapped = message("OpenReply", vec![list("said", 5, None)], vec![]);
    let refused = check_descriptor(&file(vec![request(), uncapped], vec![open(one())])).expect_err("refused");
    assert_eq!(refused, vec![DescriptorRefusal::UnboundedCollection("/forge.v1.Forge/Open".into())]);
}

/// E m/88894: a cap of 0, a cap on a field that isn't repeated, and a cap on a reply whose method says `bound` are
/// each refused by name. Red with each check left out.
#[test]
fn a_misplaced_cap_is_refused_by_name() {
    let reply = message(
        "OpenReply",
        vec![list("none", 1, at_most(0)), tagged_field("one", 2, (Type::String, Label::Optional), at_most(3))],
        vec![],
    );
    let refused = capped_fields(&file(vec![reply], vec![])).expect_err("refused");
    assert_eq!(
        refused,
        vec![
            DescriptorRefusal::AtMostZero("forge.v1.OpenReply.none".into()),
            DescriptorRefusal::AtMostNotRepeated("forge.v1.OpenReply.one".into()),
        ]
    );
    assert_eq!((refused[0].name(), refused[1].name()), ("at-most-zero", "at-most-not-repeated"));
    let bound = message("OpenReply", vec![list("said", 5, at_most(8))], vec![]);
    let refused =
        check_descriptor(&file(vec![request(), bound], vec![open(wire::Shape::Bound(20))])).expect_err("bound");
    assert_eq!(refused, vec![DescriptorRefusal::AtMostOnBound("/forge.v1.Forge/Open".into(), "said".into())]);
    assert_eq!(refused[0].to_string(), "/forge.v1.Forge/Open: at-most-on-bound: said");
}

/// The option round-trips by its message's full name, nested messages too, and the proto says field 3.
#[test]
fn a_cap_is_read_where_it_is_written() {
    let fds = file(
        vec![message(
            "Lost",
            vec![list("theirs", 1, at_most(4))],
            vec![message("Inner", vec![list("x", 1, at_most(2))], vec![])],
        )],
        vec![],
    );
    let found = capped_fields(&fds).expect("read");
    assert_eq!(
        found,
        vec![
            capped(".forge.v1.Lost", "theirs", 4, 1, Element::Delimited),
            capped(".forge.v1.Lost.Inner", "x", 2, 1, Element::Delimited),
        ]
    );
    assert!(crate::protos::OPTIONS.contains("optional uint32 at_most = 3;"), "at_most is field 3, with presence");
}

/// A field holding one message of `type_name`.
fn holding(name: &str, number: i32, type_name: &str) -> Vec<u8> {
    let raw = tagged_field(name, number, (Type::Message, Label::Optional), None);
    let mut field = prost_types::FieldDescriptorProto::decode(raw.as_slice()).unwrap_or_else(|e| panic!("{e}"));
    field.type_name = Some(type_name.into());
    field.encode_to_vec()
}

/// J's census: each uncapped list inside a message a one-result reply reaches is named, below its top level, and
/// nothing is refused for it; a capped one and one only a `bound` reply reaches are not named. Red with the walk
/// stopped at the reply's own fields.
#[test]
fn nested_lists_a_one_result_reply_reaches_are_counted_never_refused() {
    let reply = message("OpenReply", vec![holding("opened", 1, ".forge.v1.PullRequest")], vec![]);
    let pull = message(
        "PullRequest",
        vec![list("labels", 1, None), list("reviewers", 2, at_most(16)), holding("review", 3, ".forge.v1.Review")],
        vec![],
    );
    let review = message("Review", vec![list("comments", 1, None)], vec![]);
    let fds = file(vec![request(), reply, pull, review], vec![open(one())]);
    assert!(check_descriptor(&fds).is_ok(), "nothing refused for a nested list");
    let named = vec!["forge.v1.PullRequest.labels".to_owned(), "forge.v1.Review.comments".to_owned()];
    assert_eq!(uncapped_nested(&fds), Ok(named), "two levels down, and never the capped one");
}

/// E's should a-refused-set-is-not-an-empty-census (m/90002): a set the check refuses is said by its refusals, never
/// as a census of nothing nested. Red with the check's refusals read as no methods (the census answered `Ok([])`).
#[test]
fn a_refused_set_is_not_an_empty_census() {
    let reply =
        message("OpenReply", vec![holding("opened", 1, ".forge.v1.PullRequest"), list("said", 2, None)], vec![]);
    let pull = message("PullRequest", vec![list("labels", 1, None)], vec![]);
    let fds = file(vec![request(), reply, pull], vec![open(one())]);
    assert_eq!(uncapped_nested(&fds), Err(vec![DescriptorRefusal::UnboundedCollection("/forge.v1.Forge/Open".into())]));
}

fn capped(message: &str, field: &str, at_most: u32, number: u32, element: Element) -> CappedField {
    CappedField { message: message.into(), field: field.into(), at_most, number, element }
}

/// A reply's bytes: `said` strings (5), `nums` (6) packed and then one by one, `fx` (7) packed fixed32, among fields no
/// cap names (1 and 9).
fn reply(said: usize, packed: &[u32], loose: &[u32], fx: &[u32]) -> Vec<u8> {
    use prost::encoding::{fixed32, string, uint32};
    let mut buf = Vec::new();
    string::encode(1, &"title".to_owned(), &mut buf);
    for i in 0..said {
        string::encode(5, &format!("field-{i} unread"), &mut buf);
    }
    uint32::encode_packed(6, packed, &mut buf);
    uint32::encode_repeated(6, loose, &mut buf);
    fixed32::encode_packed(7, fx, &mut buf);
    uint32::encode(9, &300, &mut buf);
    buf
}

/// J m/88829 and E m/88894's second condition: a reply's capped lists are counted on its wire as any reader decodes
/// them, a string each, a packed record by what it holds, scalars sent one by one each, and a list sent both ways as
/// their sum; past its most is said by field, never cut. Bytes that don't read are `Unread`, never within. Red with a
/// packed record counted as one, scalars sent alone uncounted, and a cut record read as within.
#[test]
fn a_reply_past_its_cap_is_counted_on_the_wire() {
    let caps = [
        capped(".r", "said", 2, 5, Element::Delimited),
        capped(".r", "nums", 3, 6, Element::Varint),
        capped(".r", "fx", 2, 7, Element::Fixed32),
    ];
    let over = |field: &str, holds, at_most| Ok(Some(Past { field: field.into(), holds, at_most }));
    assert_eq!(past(&reply(2, &[1, 300, 70_000], &[], &[1, 2]), &caps), Ok(None), "each at its most");
    assert_eq!(past(&reply(0, &[], &[], &[]), &caps), Ok(None), "empty lists");
    assert_eq!(past(&reply(3, &[], &[], &[]), &caps), over("said", 3, 2));
    assert_eq!(past(&reply(0, &[1, 300, 70_000, 4], &[], &[]), &caps), over("nums", 4, 3), "a packed record");
    assert_eq!(past(&reply(0, &[], &[1, 2, 3, 4], &[]), &caps), over("nums", 4, 3), "one by one");
    assert_eq!(past(&reply(0, &[1, 300], &[7, 8], &[]), &caps), over("nums", 4, 3), "sent both ways");
    assert_eq!(past(&reply(0, &[], &[], &[1, 2, 3]), &caps), over("fx", 3, 2), "packed fixed32");
    let whole = reply(2, &[1, 300], &[], &[1]);
    assert_eq!(past(&whole[..whole.len() - 1], &caps), Err(Unread), "a record cut short");
    assert_eq!(past(&[0x2a, 0x05, b'a', b'b'], &caps), Err(Unread), "a string said as 5 bytes, 2 sent");
    assert_eq!(past(&[0x32, 0x01, 0x80], &caps), Err(Unread), "a packed varint left open");
    assert_eq!(past(&[0x3a, 0x03, 1, 2, 3], &caps), Err(Unread), "a packed fixed32 of three bytes");
}
