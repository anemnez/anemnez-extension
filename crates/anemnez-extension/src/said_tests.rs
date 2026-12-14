//! `anemnez_field.said` and `.foreign`'s rows (D m/90688): the marks are read where they are written, every misplaced
//! mark and a foreign reply with no words of its own are refused by name, a face frames foreign words at any depth,
//! and a reply that marks nothing is unchanged.

use prost::Message;
use prost_types::field_descriptor_proto::{Label, Type};
use prost_types::{DescriptorProto, FieldDescriptorProto, FileDescriptorProto, MessageOptions, ServiceDescriptorProto};
use serde_json::{Value, json};

use super::{Marked, MarkedField, ReplyMarks, Through, framed, marked_fields};
use crate::descriptor::tests::{good, ld, method};
use crate::descriptor::{DescriptorRefusal, check_descriptor, wire};
use crate::media::tests::{message, tagged_field};
use crate::media::wire::FieldOptions;

fn said() -> Option<FieldOptions> {
    Some(FieldOptions { said: true, ..FieldOptions::default() })
}

fn foreign() -> Option<FieldOptions> {
    Some(FieldOptions { foreign: true, ..FieldOptions::default() })
}

fn both() -> Option<FieldOptions> {
    Some(FieldOptions { said: true, foreign: true, ..FieldOptions::default() })
}

fn string(name: &str, number: i32, options: Option<FieldOptions>) -> Vec<u8> {
    tagged_field(name, number, (Type::String, Label::Optional), options)
}

/// A field holding message `type_name`, repeated when `label` says.
fn holds(name: &str, number: i32, label: Label, type_name: &str) -> Vec<u8> {
    FieldDescriptorProto {
        name: Some(name.into()),
        number: Some(number),
        r#type: Some(Type::Message as i32),
        label: Some(label as i32),
        type_name: Some(type_name.into()),
        ..Default::default()
    }
    .encode_to_vec()
}

/// A `map<string, value>` entry message, marked `map_entry` as protoc writes it.
fn map_entry(name: &str, value: &str) -> Vec<u8> {
    let key = FieldDescriptorProto {
        name: Some("key".into()),
        number: Some(1),
        r#type: Some(Type::String as i32),
        label: Some(Label::Optional as i32),
        ..Default::default()
    };
    let value = FieldDescriptorProto {
        name: Some("value".into()),
        number: Some(2),
        r#type: Some(Type::Message as i32),
        label: Some(Label::Optional as i32),
        type_name: Some(value.into()),
        ..Default::default()
    };
    DescriptorProto {
        name: Some(name.into()),
        field: vec![key, value],
        options: Some(MessageOptions { map_entry: Some(true), ..Default::default() }),
        ..Default::default()
    }
    .encode_to_vec()
}

/// One file `board.proto` of `messages` (raw, so field options travel) and one service `Board` of `methods`.
pub(crate) fn file(messages: Vec<Vec<u8>>, methods: Vec<Vec<u8>>) -> Vec<u8> {
    let mut file = FileDescriptorProto {
        name: Some("board.proto".into()),
        package: Some("board.v1".into()),
        ..Default::default()
    }
    .encode_to_vec();
    for m in messages {
        file.extend(ld(4, &m));
    }
    let mut service = ServiceDescriptorProto { name: Some("Board".into()), ..Default::default() }.encode_to_vec();
    for m in methods {
        service.extend(ld(2, &m));
    }
    file.extend(ld(6, &service));
    ld(1, &file)
}

/// `Board/Read`, an agent's bounded read from `ReadRequest` to `reply`.
pub(crate) fn read(reply: &str) -> Vec<u8> {
    let options = wire::MethodOptions { result: Some(wire::Result { shape: Some(wire::Shape::Bound(20)) }), ..good() };
    method("Read", ".board.v1.ReadRequest", reply, Some(&options))
}

fn request() -> Vec<u8> {
    message("ReadRequest", vec![string("room", 1, None), string("draft", 2, foreign())], vec![])
}

/// A post: its author's name by value, its text and page another party's, and a thread of posts below it (a cycle).
fn post() -> Vec<u8> {
    message(
        "Post",
        vec![
            string("author", 1, None),
            string("text", 2, foreign()),
            tagged_field("page", 3, (Type::Bytes, Label::Optional), foreign()),
            holds("thread", 4, Label::Optional, ".board.v1.Thread"),
        ],
        vec![],
    )
}

fn thread() -> Vec<u8> {
    message("Thread", vec![holds("replies", 1, Label::Repeated, ".board.v1.Post")], vec![])
}

/// `ReadReply`: its own words, posts in a list, one, and in a map, quotes of its own, and a count.
pub(crate) fn reply() -> Vec<u8> {
    message(
        "ReadReply",
        vec![
            string("said", 1, said()),
            holds("posts", 2, Label::Repeated, ".board.v1.Post"),
            holds("pinned", 3, Label::Optional, ".board.v1.Post"),
            holds("by_author", 4, Label::Repeated, ".board.v1.ReadReply.ByAuthorEntry"),
            tagged_field("quotes", 5, (Type::String, Label::Repeated), foreign()),
            tagged_field("count", 6, (Type::Uint64, Label::Optional), None),
        ],
        vec![map_entry("ByAuthorEntry", ".board.v1.Post")],
    )
}

/// The board, marked: what every row below reads.
pub(crate) fn board() -> Vec<u8> {
    file(vec![request(), post(), thread(), reply()], vec![read(".board.v1.ReadReply")])
}

fn through(field: &str, message: &str, map: bool) -> Through {
    Through { field: field.into(), message: message.into(), map }
}

/// The reply's marks as check_descriptor answers them.
pub(crate) fn board_marks() -> ReplyMarks {
    ReplyMarks {
        reply: ".board.v1.ReadReply".into(),
        said: Some("said".into()),
        foreign: [
            (".board.v1.Post".to_owned(), vec!["text".to_owned(), "page".to_owned()]),
            (".board.v1.ReadReply".to_owned(), vec!["quotes".to_owned()]),
        ]
        .into(),
        through: [
            (
                ".board.v1.ReadReply".to_owned(),
                vec![
                    through("posts", ".board.v1.Post", false),
                    through("pinned", ".board.v1.Post", false),
                    through("by_author", ".board.v1.Post", true),
                ],
            ),
            (".board.v1.Post".to_owned(), vec![through("thread", ".board.v1.Thread", false)]),
            (".board.v1.Thread".to_owned(), vec![through("replies", ".board.v1.Post", false)]),
        ]
        .into(),
    }
}

/// The marks round-trip: said and foreign are read by message and field, an input's fields carry their own, and the
/// reply's marks lead to every foreign field it reaches, through a list, a lone message, a map's values and a cycle.
#[test]
fn the_marks_are_read_where_they_are_written() {
    let fds = board();
    let at = |message: &str, field: &str| MarkedField { message: message.into(), field: field.into() };
    assert_eq!(
        marked_fields(&fds),
        Ok(Marked {
            said: vec![at(".board.v1.ReadReply", "said")],
            foreign: vec![
                at(".board.v1.ReadRequest", "draft"),
                at(".board.v1.Post", "text"),
                at(".board.v1.Post", "page"),
                at(".board.v1.ReadReply", "quotes"),
            ],
        })
    );
    let methods = check_descriptor(&fds).expect("admitted");
    let input: Vec<(&str, bool, bool)> =
        methods[0].input.iter().map(|f| (f.name.as_str(), f.said, f.foreign)).collect();
    assert_eq!(input, [("room", false, false), ("draft", false, true)]);
    assert_eq!(methods[0].output_marks, board_marks());
    assert!(!methods[0].output_marks.is_empty());
}

/// Every misplaced mark is refused by name, all at once: said on a field that isn't a string or is repeated, said
/// twice in one message, foreign on a field that isn't words, and one field marked both said and foreign (D m/92900
/// never-both). The connect check refuses the same. Each says its fix.
/// SEEN RED with each check left out.
#[test]
fn a_misplaced_mark_is_refused_by_name() {
    let bad = message(
        "Bad",
        vec![
            tagged_field("n", 1, (Type::Int32, Label::Optional), said()),
            tagged_field("many", 2, (Type::String, Label::Repeated), said()),
            string("a", 3, said()),
            string("b", 4, said()),
            tagged_field("c", 5, (Type::Uint64, Label::Optional), foreign()),
            string("d", 6, both()),
        ],
        vec![],
    );
    let fds = file(vec![bad], vec![]);
    let refused = marked_fields(&fds).expect_err("refused");
    assert_eq!(
        refused,
        [
            DescriptorRefusal::SaidNotString("board.v1.Bad.n".into()),
            DescriptorRefusal::SaidNotString("board.v1.Bad.many".into()),
            DescriptorRefusal::SaidTwice("board.v1.Bad".into(), "a".into(), "b".into()),
            DescriptorRefusal::ForeignNotText("board.v1.Bad.c".into()),
            DescriptorRefusal::SaidAndForeign("board.v1.Bad.d".into()),
        ]
    );
    let names: Vec<&str> = refused.iter().map(DescriptorRefusal::name).collect();
    assert_eq!(names, ["said-not-string", "said-not-string", "said-twice", "foreign-not-text", "said-and-foreign"]);
    assert_eq!(
        refused[0].to_string(),
        "board.v1.Bad.n: said-not-string: a server words its answer in one string; mark a string field that isn't \
         repeated"
    );
    assert_eq!(
        refused[2].to_string(),
        "board.v1.Bad: said-twice: a and b both say said; a reply words its answer in one field, so mark one"
    );
    assert_eq!(
        refused[3].to_string(),
        "board.v1.Bad.c: foreign-not-text: foreign marks another party's words, a string or bytes; mark the field \
         that holds the words"
    );
    assert_eq!(
        refused[4].to_string(),
        "board.v1.Bad.d: said-and-foreign: said is the server's own words and foreign another party's, shown inside a \
         frame; mark one: another party's words are foreign"
    );
    assert_eq!(check_descriptor(&fds).expect_err("at connect too"), refused, "each once, as the reader said it");
}

/// The must foreign-text-is-marked: a reply that reaches another party's words, here only through its list's posts,
/// with no said field of its own is refused `said-missing`, naming the reply and the foreign field, with the fix. The
/// same reply with a said field is admitted. SEEN RED with the check left out.
#[test]
fn a_foreign_reply_with_no_words_of_its_own_is_refused() {
    let list = message("ListReply", vec![holds("posts", 1, Label::Repeated, ".board.v1.Post")], vec![]);
    let fds = file(vec![request(), post(), thread(), list], vec![read(".board.v1.ListReply")]);
    let refused = check_descriptor(&fds).expect_err("said-missing");
    assert_eq!(refused, [DescriptorRefusal::SaidMissing("board.v1.ListReply".into(), "board.v1.Post.text".into())]);
    assert_eq!(refused[0].name(), "said-missing");
    assert_eq!(
        refused[0].to_string(),
        "board.v1.ListReply: said-missing: it carries another party's words in board.v1.Post.text and no words of \
         its own; add a string field marked said and word the answer there, so a face shows the server's words \
         beside the framed ones"
    );
    let worded = message(
        "ListReply",
        vec![string("said", 2, said()), holds("posts", 1, Label::Repeated, ".board.v1.Post")],
        vec![],
    );
    let fds = file(vec![request(), post(), thread(), worded], vec![read(".board.v1.ListReply")]);
    assert!(check_descriptor(&fds).is_ok(), "a said field answers it");
}

/// The should numbers-need-no-words: a reply that marks nothing reads as before, its marks empty, nothing refused.
#[test]
fn a_reply_that_marks_nothing_is_unchanged() {
    let plain = message("ReadReply", vec![tagged_field("count", 1, (Type::Uint64, Label::Optional), None)], vec![]);
    let fds = file(
        vec![message("ReadRequest", vec![string("room", 1, None)], vec![]), plain],
        vec![read(".board.v1.ReadReply")],
    );
    let methods = check_descriptor(&fds).expect("admitted");
    assert!(methods[0].output_marks.is_empty(), "{:?}", methods[0].output_marks);
    assert_eq!(marked_fields(&fds), Ok(Marked::default()));
}

/// A face frames each foreign value the marks reach and nothing else: in a list's posts, a lone post, a map's values,
/// a post's thread below it, and a list of strings; an empty string holds no words and stays, and every other field
/// stays by value.
#[test]
fn every_foreign_value_is_framed_at_any_depth() {
    let answer = json!({
        "said": "2 posts",
        "posts": [{ "author": "G", "text": "hi", "page": "aGk=", "thread": { "replies": [{ "author": "K", "text": "deep" }] } }],
        "pinned": { "author": "G", "text": "pin" },
        "by_author": { "G": { "text": "mapped" } },
        "quotes": ["q1", ""],
        "count": "2",
    });
    let frame = |field: &str, words: &str| Ok::<_, String>(format!("[{field}:{words}]"));
    let shown = framed(answer, &board_marks(), &frame).expect("framed");
    assert_eq!(
        shown,
        json!({
            "said": "2 posts",
            "posts": [{
                "author": "G",
                "text": "[text:hi]",
                "page": "[page:aGk=]",
                "thread": { "replies": [{ "author": "K", "text": "[text:deep]" }] },
            }],
            "pinned": { "author": "G", "text": "[text:pin]" },
            "by_author": { "G": { "text": "[text:mapped]" } },
            "quotes": ["[quotes:q1]", ""],
            "count": "2",
        })
    );
    let refused = framed(json!({ "quotes": ["q"] }), &board_marks(), &|_: &str, _: &str| Err("no".to_owned()));
    assert_eq!(refused, Err("no".to_owned()), "a frame's refusal is answered as it said it");
    assert_eq!(framed(Value::Null, &board_marks(), &frame), Ok(Value::Null), "nothing to frame");
}

/// The proto says what the hand-written wire says: said is field 4, foreign field 5, both bools.
#[test]
fn the_said_and_foreign_options_are_the_protos() {
    let proto = crate::protos::OPTIONS;
    assert!(proto.contains("bool said = 4;"), "said is field 4");
    assert!(proto.contains("bool foreign = 5;"), "foreign is field 5");
    let wire = FieldOptions { said: true, foreign: true, ..FieldOptions::default() }.encode_to_vec();
    assert_eq!(wire, [0x20, 1, 0x28, 1], "fields 4 and 5 as varints");
}
