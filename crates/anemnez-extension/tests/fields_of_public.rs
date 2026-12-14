//! ergon:M/descriptor-fields-public: the descriptor's field reader is public, read the consumer's way (from outside the
//! crate), so a face that takes a message from a descriptor set reads its fields here and keeps no copy of the type table.

use anemnez_extension::descriptor::{FieldKind, fields_of};
use prost_types::field_descriptor_proto::{Label, Type};
use prost_types::{DescriptorProto, FieldDescriptorProto};

fn field(name: &str, number: i32, ty: Type, label: Label, type_name: Option<&str>) -> FieldDescriptorProto {
    FieldDescriptorProto {
        name: Some(name.into()),
        number: Some(number),
        r#type: Some(ty as i32),
        label: Some(label as i32),
        type_name: type_name.map(Into::into),
        ..Default::default()
    }
}

#[test]
fn a_consumer_reads_a_messages_fields_through_the_one_reader() {
    let message = DescriptorProto {
        name: Some("UsageRequest".into()),
        field: vec![
            field("store", 1, Type::String, Label::Optional, None),
            field("sizes", 2, Type::Uint64, Label::Repeated, None),
            field("whose", 3, Type::Message, Label::Optional, Some(".pkg.Whose")),
        ],
        ..Default::default()
    };
    let read: Vec<(String, FieldKind, bool)> =
        fields_of(Some(&message)).into_iter().map(|f| (f.name, f.kind, f.repeated)).collect();
    assert_eq!(
        read,
        [
            ("store".to_owned(), FieldKind::String, false),
            ("sizes".to_owned(), FieldKind::Uint64, true),
            ("whose".to_owned(), FieldKind::Message(".pkg.Whose".into()), false),
        ]
    );
    assert!(fields_of(None).is_empty(), "no message, no fields");
}
