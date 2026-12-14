//! Whose words a reply's fields are, when its descriptor says (CONTRACT.md `#a-reply-says-its-answer-in-its-own-words`,
//! `#another-partys-words-are-framed`; ergon:M/faces-said-and-foreign, D m/90688): the field options
//! `anemnez_field.said` and `anemnez_field.foreign`.
//!
//! - **said**: the server words its own answer in one string field, and every face shows it whole, never trimmed or
//!   cut. `--json` and Lua still get every field by value: said is shown beside the values, never in place of them.
//! - **foreign**: a field carrying another party's words (a post's text, a comment, a page body). A face shows them
//!   only inside [`crate::frame::foreign`]'s frame, wherever in the reply they sit ([`framed`]).
//! - **Read by the one walk** every field option is read by ([`crate::media`]'s `tagged`; rule 2), and refused by name:
//!   said on a field that isn't a lone string (`said-not-string`), twice in one message (`said-twice`), foreign on a
//!   field that isn't a string or bytes (`foreign-not-text`), and a reply that reaches a foreign field with no said
//!   field of its own (`said-missing`, the must foreign-text-is-marked), each at connect.
//! - **A reply that marks nothing is unchanged** (the should numbers-need-no-words): its [`ReplyMarks`] are empty, and
//!   a face answers it exactly as before.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use prost::Message as _;
use prost_types::field_descriptor_proto::{Label, Type};
use prost_types::{DescriptorProto, FieldDescriptorProto, FileDescriptorSet};
use serde_json::Value;

use crate::descriptor::DescriptorRefusal;

/// One marked field: its message (`.pkg.Message`) and its name.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct MarkedField {
    pub message: String,
    pub field: String,
}

/// Every said and every foreign field in a set, each in descriptor order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Marked {
    pub said: Vec<MarkedField>,
    pub foreign: Vec<MarkedField>,
}

impl Marked {
    /// Whether `field` of `message` (`.pkg.Message`) is marked said.
    #[must_use]
    pub fn is_said(&self, message: &str, field: &str) -> bool {
        self.said.iter().any(|f| f.message == message && f.field == field)
    }

    /// Whether `field` of `message` (`.pkg.Message`) is marked foreign.
    #[must_use]
    pub fn is_foreign(&self, message: &str, field: &str) -> bool {
        self.foreign.iter().any(|f| f.message == message && f.field == field)
    }
}

/// Every said and foreign field in the set, with every refusal: said on a repeated field or one that isn't a string
/// (`said-not-string`), a second said in one message (`said-twice`, naming both), said and foreign on one field (`said-and-foreign`), foreign on a field that isn't a
/// string or bytes (`foreign-not-text`, a `map<K, string>`'s with a fix of its own), and option bytes that don't read (`field-options-malformed`).
///
/// # Errors
/// Every [`DescriptorRefusal`] found, in descriptor order.
pub fn marked_fields(file_descriptor_set: &[u8]) -> Result<Marked, Vec<DescriptorRefusal>> {
    let tagged_fields = crate::media::tagged(file_descriptor_set)?;
    // `tagged` read the same bytes, so the set decodes; its messages tell a map of words from any other message field.
    let set = FileDescriptorSet::decode(file_descriptor_set)
        .map_err(|e| vec![DescriptorRefusal::Malformed(e.to_string())])?;
    let messages = crate::at_most::messages_by_name(&set);
    let mut marked = Marked::default();
    let mut refused = Vec::new();
    for tagged in tagged_fields {
        let field = tagged.field.name().to_owned();
        // Said is shown outside the frame and foreign inside it, so one field marked both is a door for another
        // party's words into the server's own (D m/92900 never-both): neither mark is taken.
        if tagged.options.said && tagged.options.foreign {
            refused.push(DescriptorRefusal::SaidAndForeign(tagged.path));
            continue;
        }
        if tagged.options.said {
            if tagged.field.r#type() != Type::String || tagged.field.label() == Label::Repeated {
                refused.push(DescriptorRefusal::SaidNotString(tagged.path.clone()));
            } else if let Some(first) = marked.said.iter().find(|f| f.message == tagged.message) {
                refused.push(DescriptorRefusal::SaidTwice(
                    tagged.message.trim_start_matches('.').to_owned(),
                    first.field.clone(),
                    field.clone(),
                ));
            } else {
                marked.said.push(MarkedField { message: tagged.message.clone(), field: field.clone() });
            }
        }
        if tagged.options.foreign {
            if matches!(tagged.field.r#type(), Type::String | Type::Bytes) {
                marked.foreign.push(MarkedField { message: tagged.message.clone(), field });
            } else if map_of_text(&messages, &tagged.field) {
                refused.push(DescriptorRefusal::ForeignMapOfText(tagged.path));
            } else {
                refused.push(DescriptorRefusal::ForeignNotText(tagged.path));
            }
        }
    }
    if refused.is_empty() { Ok(marked) } else { Err(refused) }
}

/// Whether `field` is a `map<K, string>` or `map<K, bytes>`: words with no field of their own to mark foreign.
fn map_of_text(messages: &HashMap<String, &DescriptorProto>, field: &FieldDescriptorProto) -> bool {
    crate::at_most::field_is_map(messages, field)
        && messages.get(field.type_name()).is_some_and(|entry| {
            entry.field.iter().any(|v| v.number() == 2 && matches!(v.r#type(), Type::String | Type::Bytes))
        })
}

/// One step from a message to a message its field holds, toward a foreign field: the field, the message it holds,
/// and whether it is a `map<K, V>`, whose values are that message.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Through {
    pub field: String,
    pub message: String,
    pub map: bool,
}

/// What a face reads of one reply's marks: its own said field, and the way to each foreign field it reaches. Empty
/// for a reply that marks nothing, which a face answers exactly as before.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReplyMarks {
    /// The reply's own message (`.pkg.Message`).
    pub reply: String,
    /// Its top-level said field, by name.
    pub said: Option<String>,
    /// Each message the reply reaches that holds a foreign field, with those fields by name.
    pub foreign: BTreeMap<String, Vec<String>>,
    /// Each message the reply reaches, with its fields that lead on to a foreign field.
    pub through: BTreeMap<String, Vec<Through>>,
    /// Each message above, with the proto3 JSON name of each field named above whose JSON name isn't its proto name
    /// (`post_text`'s `postText`): the descriptor's `json_name`, or proto3's lowerCamel when it has none. An answer
    /// may be keyed either way, and [`framed`] finds a field by either (E m/92917, a-mark-found-by-either-name).
    pub json: BTreeMap<String, BTreeMap<String, String>>,
}

impl ReplyMarks {
    /// Whether the reply marks nothing: no said field and no foreign field reached.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.said.is_none() && self.foreign.is_empty()
    }

    /// The keys an answer may hold `field` of `message` (`.pkg.Message`) under: its proto name, then its JSON name
    /// when that differs.
    #[must_use]
    pub fn keys<'a>(&'a self, message: &str, field: &'a str) -> Vec<&'a str> {
        let json = self.json.get(message).and_then(|names| names.get(field)).map(String::as_str);
        std::iter::once(field).chain(json).collect()
    }
}

/// The message graph of a set, as far as foreign fields go: for each message, the messages its fields hold, and
/// whether it reaches a foreign field at all.
pub(crate) struct Graph {
    edges: HashMap<String, Vec<Through>>,
    reaches: BTreeSet<String>,
    /// Each message's fields whose JSON name isn't their proto name, with that JSON name.
    json: HashMap<String, BTreeMap<String, String>>,
}

impl Graph {
    /// The set's graph for `marked`'s foreign fields.
    pub(crate) fn of(set: &FileDescriptorSet, marked: &Marked) -> Graph {
        let messages = crate::at_most::messages_by_name(set);
        let edges: HashMap<String, Vec<Through>> =
            messages.iter().map(|(name, message)| (name.clone(), holds(&messages, message))).collect();
        let json = messages
            .iter()
            .map(|(name, message)| {
                let renamed = message
                    .field
                    .iter()
                    .map(|f| (f.name().to_owned(), json_name(f)))
                    .filter(|(proto, json)| proto != json)
                    .collect();
                (name.clone(), renamed)
            })
            .collect();
        let mut reaches: BTreeSet<String> = marked.foreign.iter().map(|f| f.message.clone()).collect();
        loop {
            let more: Vec<String> = edges
                .iter()
                .filter(|(name, out)| !reaches.contains(*name) && out.iter().any(|t| reaches.contains(&t.message)))
                .map(|(name, _)| name.clone())
                .collect();
            if more.is_empty() {
                break;
            }
            reaches.extend(more);
        }
        Graph { edges, reaches, json }
    }

    /// `reply`'s marks: its own said field, and every way from it to a foreign field.
    pub(crate) fn reply(&self, marked: &Marked, reply: &str) -> ReplyMarks {
        let said = marked.said.iter().find(|f| f.message == reply).map(|f| f.field.clone());
        let mut marks = ReplyMarks { reply: reply.to_owned(), said, ..ReplyMarks::default() };
        if let Some(said) = marks.said.clone() {
            self.renamed(&mut marks, reply, &said);
        }
        let mut below = vec![reply.to_owned()];
        let mut seen = BTreeSet::new();
        while let Some(name) = below.pop() {
            if !self.reaches.contains(&name) || !seen.insert(name.clone()) {
                continue;
            }
            let own: Vec<String> =
                marked.foreign.iter().filter(|f| f.message == name).map(|f| f.field.clone()).collect();
            for field in &own {
                self.renamed(&mut marks, &name, field);
            }
            if !own.is_empty() {
                marks.foreign.insert(name.clone(), own);
            }
            let on: Vec<Through> = self
                .edges
                .get(&name)
                .map(|out| out.iter().filter(|t| self.reaches.contains(&t.message)).cloned().collect())
                .unwrap_or_default();
            below.extend(on.iter().map(|t| t.message.clone()));
            for t in &on {
                self.renamed(&mut marks, &name, &t.field);
            }
            if !on.is_empty() {
                marks.through.insert(name, on);
            }
        }
        marks
    }

    /// Notes `field` of `message`'s JSON name in `marks`, when it isn't its proto name.
    fn renamed(&self, marks: &mut ReplyMarks, message: &str, field: &str) {
        if let Some(json) = self.json.get(message).and_then(|names| names.get(field)) {
            marks.json.entry(message.to_owned()).or_default().insert(field.to_owned(), json.clone());
        }
    }

    /// The must foreign-text-is-marked: each method's reply that reaches a foreign field and has no said field of its
    /// own, refused `said-missing` once, naming the reply and the first foreign field it reaches.
    pub(crate) fn said_missing(&self, set: &FileDescriptorSet, marked: &Marked) -> Vec<DescriptorRefusal> {
        let replies: BTreeSet<&str> = set
            .file
            .iter()
            .flat_map(|file| &file.service)
            .flat_map(|service| &service.method)
            .map(|method| method.output_type())
            .collect();
        replies
            .into_iter()
            .filter(|reply| self.reaches.contains(*reply) && !marked.said.iter().any(|f| f.message == *reply))
            .map(|reply| {
                let marks = self.reply(marked, reply);
                let first = marks
                    .foreign
                    .iter()
                    .next()
                    .and_then(|(message, fields)| fields.first().map(|f| format!("{message}.{f}")))
                    .unwrap_or_default();
                DescriptorRefusal::SaidMissing(
                    reply.trim_start_matches('.').to_owned(),
                    first.trim_start_matches('.').to_owned(),
                )
            })
            .collect()
    }
}

/// `field`'s proto3 JSON name: the descriptor's `json_name` (protoc always writes one), or, when a hand-built set has
/// none, proto3's own lowerCamel of its name, as protoc derives it (each `_` dropped and the letter after it raised).
fn json_name(field: &FieldDescriptorProto) -> String {
    if let Some(json) = field.json_name.as_deref().filter(|j| !j.is_empty()) {
        return json.to_owned();
    }
    let mut out = String::with_capacity(field.name().len());
    let mut raise = false;
    for c in field.name().chars() {
        if c == '_' {
            raise = true;
        } else if raise {
            out.push(c.to_ascii_uppercase());
            raise = false;
        } else {
            out.push(c);
        }
    }
    out
}

/// The messages `message`'s fields hold, a map's by its values' message.
fn holds(messages: &HashMap<String, &DescriptorProto>, message: &DescriptorProto) -> Vec<Through> {
    message
        .field
        .iter()
        .filter(|f| f.r#type() == Type::Message)
        .filter_map(|f| {
            if !crate::at_most::field_is_map(messages, f) {
                return Some(Through { field: f.name().to_owned(), message: f.type_name().to_owned(), map: false });
            }
            let entry = messages.get(f.type_name())?;
            let value = entry.field.iter().find(|v| v.number() == 2).filter(|v| v.r#type() == Type::Message)?;
            Some(Through { field: f.name().to_owned(), message: value.type_name().to_owned(), map: true })
        })
        .collect()
}

/// `answer` (one reply in the proto3 JSON mapping, keyed by proto field names, JSON names, or both) with each foreign
/// value `marks` reaches replaced by `frame(field, words)`: a string, or each string of a list, at any depth the marks
/// lead to, a map's values and a list's messages included. A field is found under either of its names
/// ([`ReplyMarks::keys`]; E m/92917, a-mark-found-by-either-name), so an answer keyed as the proto3 JSON mapping keys
/// it by default never passes through raw. Each key is framed once and walked once as each message, so a key two
/// fields share across the forms (a set protoc refuses) is framed if either field is foreign, never left raw. An
/// empty string holds no words and stays as it is; every other field stays by value. Pure.
///
/// # Errors
/// The first refusal `frame` answers, as it said it.
pub fn framed(
    mut answer: Value,
    marks: &ReplyMarks,
    frame: &impl Fn(&str, &str) -> Result<String, String>,
) -> Result<Value, String> {
    walk(&mut answer, &marks.reply, marks, frame)?;
    Ok(answer)
}

fn walk(
    value: &mut Value,
    message: &str,
    marks: &ReplyMarks,
    frame: &impl Fn(&str, &str) -> Result<String, String>,
) -> Result<(), String> {
    let Some(fields) = value.as_object_mut() else { return Ok(()) };
    let mut framed_keys = BTreeSet::new();
    for field in marks.foreign.get(message).into_iter().flatten() {
        for key in marks.keys(message, field) {
            if !framed_keys.insert(key) {
                continue;
            }
            let words: Vec<&mut Value> = match fields.get_mut(key) {
                Some(Value::Array(list)) => list.iter_mut().collect(),
                Some(one) => vec![one],
                None => Vec::new(),
            };
            for value in words {
                if let Value::String(text) = value
                    && !text.is_empty()
                {
                    *text = frame(field, text)?;
                }
            }
        }
    }
    let mut walked = BTreeSet::new();
    for through in marks.through.get(message).into_iter().flatten() {
        for key in marks.keys(message, &through.field) {
            if !walked.insert((key, through.message.as_str())) {
                continue;
            }
            let held: Vec<&mut Value> = match fields.get_mut(key) {
                Some(Value::Array(list)) => list.iter_mut().collect(),
                Some(Value::Object(map)) if through.map => map.values_mut().collect(),
                Some(one) => vec![one],
                None => Vec::new(),
            };
            for value in held {
                walk(value, &through.message, marks, frame)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "said_tests.rs"]
pub(crate) mod tests;
