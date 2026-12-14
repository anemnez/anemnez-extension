use prost_types::field_descriptor_proto::{Label, Type};

use super::{Filled, FilledField, filled_fields};
use crate::descriptor::DescriptorRefusal;
use crate::media::tests::{message, set, tagged_field};
use crate::media::wire::FieldOptions;

fn filled(number: i32) -> Option<FieldOptions> {
    Some(FieldOptions { media: String::new(), filled: number, at_most: None, ..FieldOptions::default() })
}

/// The option round-trips: CALLER on a string, FACE on a scalar, nested messages too; an untagged field and one tagged
/// only with media say nothing of who fills them.
#[test]
fn a_field_says_who_fills_it() {
    let fds = set(vec![message(
        "PostRequest",
        vec![
            tagged_field("member", 1, (Type::String, Label::Optional), filled(1)),
            tagged_field("now_ms", 2, (Type::Uint64, Label::Optional), filled(2)),
            tagged_field("text", 3, (Type::String, Label::Optional), None),
            tagged_field(
                "png",
                4,
                (Type::Bytes, Label::Optional),
                Some(FieldOptions { media: "image/png".into(), filled: 0, at_most: None, ..FieldOptions::default() }),
            ),
        ],
        vec![message("Lease", vec![tagged_field("lease", 1, (Type::Uint64, Label::Optional), filled(2))], vec![])],
    )]);
    let said =
        |message: &str, field: &str, filled| FilledField { message: message.into(), field: field.into(), filled };
    assert_eq!(
        filled_fields(&fds),
        Ok(vec![
            said(".minion.v1.PostRequest", "member", Filled::Caller),
            said(".minion.v1.PostRequest", "now_ms", Filled::Face),
            said(".minion.v1.PostRequest.Lease", "lease", Filled::Face),
        ])
    );
}

/// Closed: a number this build doesn't know, CALLER on a repeated or message field, and CALLER on a field that isn't a
/// string are each refused by name, all at once; FACE on a repeated or message field is carried (A m/2 direct). SEEN
/// RED with the checks removed, and with FACE still held to scalars.
#[test]
fn a_misplaced_or_unknown_filled_is_refused_by_name() {
    let fds = set(vec![message(
        "PostRequest",
        vec![
            tagged_field("who", 1, (Type::String, Label::Optional), filled(7)),
            tagged_field("ids", 2, (Type::String, Label::Repeated), filled(1)),
            tagged_field("item", 3, (Type::Message, Label::Optional), filled(1)),
            tagged_field("member", 4, (Type::Uint64, Label::Optional), filled(1)),
        ],
        vec![],
    )]);
    let face = set(vec![message(
        "PostRequest",
        vec![
            tagged_field("shown", 1, (Type::String, Label::Repeated), filled(2)),
            tagged_field("from", 2, (Type::Message, Label::Optional), filled(2)),
        ],
        vec![],
    )]);
    let carried = filled_fields(&face).expect("FACE of any shape is the face's");
    assert_eq!(carried.iter().map(|f| f.field.as_str()).collect::<Vec<_>>(), ["shown", "from"]);
    let refused = filled_fields(&fds).expect_err("refused");
    assert_eq!(
        refused,
        [
            DescriptorRefusal::FilledUnknown("minion.v1.PostRequest.who".into(), 7),
            DescriptorRefusal::FilledNotScalar("minion.v1.PostRequest.ids".into()),
            DescriptorRefusal::FilledNotScalar("minion.v1.PostRequest.item".into()),
            DescriptorRefusal::FilledCallerNotString("minion.v1.PostRequest.member".into()),
        ]
    );
    let names: Vec<&str> = refused.iter().map(DescriptorRefusal::name).collect();
    assert_eq!(names, ["filled-unknown", "filled-not-scalar", "filled-not-scalar", "filled-caller-not-string"]);
    assert_eq!(refused[0].to_string(), "minion.v1.PostRequest.who: filled-unknown: 7 is not CALLER (1) or FACE (2)");
    let connect = crate::descriptor::check_descriptor(&fds).expect_err("refused at connect too");
    assert_eq!(connect, refused, "the connect check refuses what the reader refuses, each once");
}

/// The proto says what the hand-written wire and the words say.
#[test]
fn the_filled_option_is_the_protos() {
    let proto = crate::protos::OPTIONS;
    assert!(proto.contains("Filled filled = 2;"), "filled is field 2");
    for f in [Filled::Caller, Filled::Face] {
        let line = format!("FILLED_{} = {};", f.word().to_uppercase(), f.number());
        assert!(proto.contains(&line), "{line}");
    }
}

/// A request's bytes: `member` (1) and `text` (3) as strings, `now_ms` (2) as a varint.
fn request(member: &[&str], now_ms: u64, text: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    for value in member {
        prost::encoding::string::encode(1, &(*value).to_owned(), &mut bytes);
    }
    prost::encoding::uint64::encode(2, &now_ms, &mut bytes);
    prost::encoding::string::encode(3, &text.to_owned(), &mut bytes);
    bytes
}

/// The must caller-never-trusted (D m/83881), pure: a `CALLER` value is admitted only when the caller owns it; absent
/// or empty is the face's to fill; every occurrence is judged, not only the one a decoder keeps; and a value that isn't
/// a string, or bytes that don't read, are refused (fail closed). Only the field's name is said, never its value.
/// SEEN RED with only the last occurrence judged (a second, owned `member` hid the first).
#[test]
fn a_caller_field_is_admitted_only_as_the_callers_own() {
    let fields = vec![(1, "member".to_owned())];
    let owns = |v: &str| v == "lane:M";
    assert_eq!(super::caller_fields_admit(&request(&["lane:M"], 7, "hi"), &fields, owns), Ok(()));
    assert_eq!(super::caller_fields_admit(&request(&[], 7, "lane:E"), &fields, owns), Ok(()), "absent: not said");
    assert_eq!(super::caller_fields_admit(&request(&[""], 7, "hi"), &fields, owns), Ok(()), "empty: the face fills it");
    assert_eq!(super::caller_fields_admit(&request(&["lane:E"], 7, "hi"), &fields, owns), Err("member".to_owned()));
    let twice = request(&["lane:E", "lane:M"], 7, "hi");
    assert_eq!(super::caller_fields_admit(&twice, &fields, owns), Err("member".to_owned()), "every occurrence");
    let as_varint = vec![(2, "now_ms".to_owned())];
    assert_eq!(super::caller_fields_admit(&request(&[], 7, "hi"), &as_varint, owns), Err("now_ms".to_owned()));
    assert_eq!(super::caller_fields_admit(&[0x0a, 0x09, b'x'], &fields, owns), Err("message".to_owned()), "short");
    assert_eq!(super::caller_fields_admit(&[0x0a, 0x09, b'x'], &[], owns), Ok(()), "no field to judge, nothing read");
}

/// A method's input fields, read to the `CALLER` ones by number and name: what a verifier is handed.
#[test]
fn caller_fields_are_the_inputs_the_caller_fills() {
    use crate::descriptor::{Field, FieldKind};
    let field = |name: &str, number, filled| Field {
        name: name.into(),
        number,
        kind: FieldKind::String,
        repeated: false,
        optional: false,
        map: false,
        filled,
        said: false,
        foreign: false,
    };
    let input =
        [field("member", 1, Some(Filled::Caller)), field("now_ms", 2, Some(Filled::Face)), field("text", 3, None)];
    assert_eq!(super::caller_fields(&input), vec![(1, "member".to_owned())]);
}

/// J's nit nested-inputs (m/83933): `filled` counts only on a method's top-level input fields, so one on a message no
/// method takes is refused by name, never ignored in silence. SEEN RED with the inputs' check left out.
#[test]
fn filled_on_a_message_no_method_takes_is_refused_by_name() {
    let fds = set(vec![message(
        "Reply",
        vec![tagged_field("member", 1, (Type::String, Label::Optional), filled(1))],
        vec![],
    )]);
    let refused = crate::descriptor::check_descriptor(&fds).expect_err("refused");
    assert!(refused.contains(&DescriptorRefusal::FilledNotInput(".minion.v1.Reply.member".into())), "{refused:?}");
}
