//! The most a list of one thing holds, when its descriptor says (CONTRACT.md `#a-one-result-may-carry-a-capped-list`;
//! ergon:M/forge-open-reply-said, S m/88815, settled as (c) by J m/88829, S m/88828 and E m/88894): the field option
//! `anemnez_field.at_most`. A one-result reply may carry a repeated field that belongs to the one thing it answers
//! (what it couldn't fill, a lost write's own value), and states its own cap. Such a field is no collection, so its
//! method's `one` stands; every other repeated field of a one-result reply is still refused `unbounded-collection`.
//!
//! - **Read by the one walk** every field option is read by ([`crate::media`]'s `tagged`; rule 2).
//! - **Refused by name**: `at_most: 0` (`at-most-zero`), on a field that isn't repeated (`at-most-not-repeated`), and
//!   on a reply whose method says `bound` (`at-most-on-bound`, in [`crate::descriptor::check_descriptor`]): `bound` is
//!   the collection's own cap, and `at_most` is never a way around it.
//! - **A cap nothing checks is no bound** (J m/88829): the server's encode is to hold each reply to it (`-serve`, the
//!   next head, released with this one), refusing past it by name and never cutting in silence.
//! - **Nested lists are counted, not refused** ([`uncapped_nested`]): a repeated field inside a message a one-result
//!   reply reaches is listed first, readers first (J's census), and the rule covers it in a later release.

use std::collections::{BTreeSet, HashMap};

use prost::Message;
use prost_types::field_descriptor_proto::{Label, Type};
use prost_types::{DescriptorProto, FileDescriptorSet};

use crate::descriptor::DescriptorRefusal;

/// One field that states its most: its message (`.pkg.Message`), its name, and the most it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct CappedField {
    pub message: String,
    pub field: String,
    pub at_most: u32,
}

/// Every field in the set that states `at_most`, in descriptor order, with every refusal: a cap of 0
/// (`at-most-zero`), one on a field that isn't repeated (`at-most-not-repeated`), and option bytes that don't read
/// (`field-options-malformed`).
///
/// # Errors
/// Every [`DescriptorRefusal`] found, in descriptor order.
pub fn capped_fields(file_descriptor_set: &[u8]) -> Result<Vec<CappedField>, Vec<DescriptorRefusal>> {
    let mut found = Vec::new();
    let mut refused = Vec::new();
    for tagged in crate::media::tagged(file_descriptor_set)? {
        let Some(at_most) = tagged.options.at_most else { continue };
        if at_most == 0 {
            refused.push(DescriptorRefusal::AtMostZero(tagged.path));
            continue;
        }
        if tagged.field.label() != Label::Repeated {
            refused.push(DescriptorRefusal::AtMostNotRepeated(tagged.path));
            continue;
        }
        found.push(CappedField { message: tagged.message, field: tagged.field.name().to_owned(), at_most });
    }
    if refused.is_empty() { Ok(found) } else { Err(refused) }
}

/// The capped top-level fields of message `type_name` (`.pkg.Message`), by field name.
#[must_use]
pub fn of(capped: &[CappedField], type_name: &str) -> Vec<(String, u32)> {
    capped.iter().filter(|f| f.message == type_name).map(|f| (f.field.clone(), f.at_most)).collect()
}

/// J's census: each repeated field with no cap inside a message a one-result reply reaches, below its top level, as
/// `pkg.Message.field`, sorted and each once. Nothing is refused for it yet; it is what the rule will cover next.
///
/// # Errors
/// A set that doesn't decode ([`DescriptorRefusal::Malformed`]), or a field option that doesn't read.
pub fn uncapped_nested(file_descriptor_set: &[u8]) -> Result<Vec<String>, Vec<DescriptorRefusal>> {
    let set = FileDescriptorSet::decode(file_descriptor_set)
        .map_err(|e| vec![DescriptorRefusal::Malformed(e.to_string())])?;
    let capped: BTreeSet<(String, String)> = match capped_fields(file_descriptor_set) {
        Ok(found) => found.into_iter().map(|f| (f.message, f.field)).collect(),
        Err(refused) if refused.iter().all(|r| !matches!(r, DescriptorRefusal::FieldOptionsMalformed(_))) => {
            BTreeSet::new()
        }
        Err(refused) => return Err(refused),
    };
    let messages = messages_by_name(&set);
    let one_replies = crate::descriptor::check_descriptor(file_descriptor_set)
        .unwrap_or_default()
        .into_iter()
        .filter(|m| m.options.result == crate::options::ResultShape::One)
        .map(|m| m.output_type)
        .collect::<BTreeSet<_>>();
    let mut found = BTreeSet::new();
    for reply in &one_replies {
        let mut seen = BTreeSet::new();
        let mut below: Vec<String> = messages.get(reply.as_str()).map(|m| nested_types(m)).unwrap_or_default();
        while let Some(name) = below.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            let Some(message) = messages.get(name.as_str()) else { continue };
            for field in &message.field {
                let is_map = field_is_map(&messages, field);
                if field.label() == Label::Repeated
                    && !is_map
                    && !capped.contains(&(name.clone(), field.name().to_owned()))
                {
                    found.insert(format!("{}.{}", name.trim_start_matches('.'), field.name()));
                }
            }
            below.extend(nested_types(message));
        }
    }
    Ok(found.into_iter().collect())
}

/// Every message in the set by its full name (`.pkg.Outer.Inner`).
fn messages_by_name(set: &FileDescriptorSet) -> HashMap<String, &DescriptorProto> {
    fn add<'a>(parent: &str, message: &'a DescriptorProto, into: &mut HashMap<String, &'a DescriptorProto>) {
        let name = format!("{parent}.{}", message.name());
        for nested in &message.nested_type {
            add(&name, nested, into);
        }
        into.insert(name, message);
    }
    let mut into = HashMap::new();
    for file in &set.file {
        let prefix = if file.package().is_empty() { String::new() } else { format!(".{}", file.package()) };
        for message in &file.message_type {
            add(&prefix, message, &mut into);
        }
    }
    into
}

/// The message types `message`'s fields hold.
fn nested_types(message: &DescriptorProto) -> Vec<String> {
    message.field.iter().filter(|f| f.r#type() == Type::Message).map(|f| f.type_name().to_owned()).collect()
}

/// Whether `field` is a `map<K, V>`: a list of an entry the descriptor marks `map_entry`.
fn field_is_map(messages: &HashMap<String, &DescriptorProto>, field: &prost_types::FieldDescriptorProto) -> bool {
    messages.get(field.type_name()).and_then(|m| m.options.as_ref()).is_some_and(|o| o.map_entry())
}

#[cfg(test)]
#[path = "at_most_tests.rs"]
mod tests;
