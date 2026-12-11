use prost_types::field_descriptor_proto::{Label, Type};

use super::{Filled, FilledField, filled_fields};
use crate::descriptor::DescriptorRefusal;
use crate::media::tests::{message, set, tagged_field};
use crate::media::wire::FieldOptions;

fn filled(number: i32) -> Option<FieldOptions> {
    Some(FieldOptions { media: String::new(), filled: number })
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
                Some(FieldOptions { media: "image/png".into(), filled: 0 }),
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

/// Closed: a number this build doesn't know, `filled` on a repeated or message field, and CALLER on a field that isn't
/// a string are each refused by name, all at once. SEEN RED with the checks removed.
#[test]
fn a_misplaced_or_unknown_filled_is_refused_by_name() {
    let fds = set(vec![message(
        "PostRequest",
        vec![
            tagged_field("who", 1, (Type::String, Label::Optional), filled(7)),
            tagged_field("ids", 2, (Type::String, Label::Repeated), filled(2)),
            tagged_field("item", 3, (Type::Message, Label::Optional), filled(2)),
            tagged_field("member", 4, (Type::Uint64, Label::Optional), filled(1)),
        ],
        vec![],
    )]);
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
