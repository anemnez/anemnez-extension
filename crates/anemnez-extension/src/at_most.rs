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

/// One field that states its most: its message (`.pkg.Message`), its name, the most it holds, and its number and
/// element as the wire carries them, so a reply's bytes are counted without decoding it ([`past`]).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct CappedField {
    pub message: String,
    pub field: String,
    pub at_most: u32,
    pub number: u32,
    pub element: Element,
}

/// How one element of a list lies on the wire: each a length-delimited record (a string, bytes or a message), or a
/// scalar, sent one by one or packed into one record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Element {
    Delimited,
    Varint,
    Fixed32,
    Fixed64,
}

impl Element {
    fn of(kind: Type) -> Element {
        match kind {
            Type::String | Type::Bytes | Type::Message | Type::Group => Element::Delimited,
            Type::Fixed32 | Type::Sfixed32 | Type::Float => Element::Fixed32,
            Type::Fixed64 | Type::Sfixed64 | Type::Double => Element::Fixed64,
            _ => Element::Varint,
        }
    }
}

/// A reply's list past its cap: the field, how many it holds and the most it states.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Past {
    pub field: String,
    pub holds: u64,
    pub at_most: u32,
}

/// A reply's bytes that don't read as protobuf's wire, so its lists couldn't be counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Unread;

/// The first of `capped` that `message` (one reply as encoded, its top level) holds past its most, or `None` when
/// every list is within it (J m/88829: a cap nothing checks is no bound). Counted on the wire, never decoded: a
/// length-delimited element is one, a scalar sent alone is one, and a packed record holds as many as it reads.
/// Pure.
///
/// # Errors
/// [`Unread`]: the bytes don't read as the wire (a key, a length or a packed record cut short, or a group), so nothing
/// was counted and a caller treats the reply as unchecked, never as within.
pub fn past(message: &[u8], capped: &[CappedField]) -> Result<Option<Past>, Unread> {
    use prost::encoding::{WireType, decode_key, decode_varint};
    let mut counts = vec![0_u64; capped.len()];
    let mut buf = message;
    while !buf.is_empty() {
        let (number, wire) = decode_key(&mut buf).map_err(|_| Unread)?;
        let field = capped.iter().position(|f| f.number == number);
        let one = match wire {
            WireType::Varint => decode_varint(&mut buf).map(|_| 1).map_err(|_| Unread)?,
            WireType::SixtyFourBit => taken(&mut buf, 8).map(|_| 1)?,
            WireType::ThirtyTwoBit => taken(&mut buf, 4).map(|_| 1)?,
            WireType::LengthDelimited => {
                let len = usize::try_from(decode_varint(&mut buf).map_err(|_| Unread)?).map_err(|_| Unread)?;
                let record = taken(&mut buf, len)?;
                field.map_or(Ok(1), |i| packed(record, capped[i].element))?
            }
            WireType::StartGroup | WireType::EndGroup => return Err(Unread),
        };
        if let Some(i) = field {
            counts[i] += one;
        }
    }
    Ok(capped.iter().zip(counts).find(|(f, n)| *n > u64::from(f.at_most)).map(|(f, holds)| Past {
        field: f.field.clone(),
        holds,
        at_most: f.at_most,
    }))
}

/// The next `len` bytes of `buf`, taken off it.
fn taken<'a>(buf: &mut &'a [u8], len: usize) -> Result<&'a [u8], Unread> {
    if buf.len() < len {
        return Err(Unread);
    }
    let (record, rest) = buf.split_at(len);
    *buf = rest;
    Ok(record)
}

/// How many elements one length-delimited record of a list of `element` holds: one for a delimited element, else
/// as many scalars as the packed record reads.
fn packed(record: &[u8], element: Element) -> Result<u64, Unread> {
    let whole = |width: usize| record.len().is_multiple_of(width).then(|| (record.len() / width) as u64).ok_or(Unread);
    match element {
        Element::Delimited => Ok(1),
        Element::Fixed32 => whole(4),
        Element::Fixed64 => whole(8),
        Element::Varint if record.last().is_some_and(|b| b & 0x80 != 0) => Err(Unread),
        Element::Varint => Ok(record.iter().filter(|b| *b & 0x80 == 0).count() as u64),
    }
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
        found.push(CappedField {
            message: tagged.message,
            field: tagged.field.name().to_owned(),
            at_most,
            number: u32::try_from(tagged.field.number()).unwrap_or(0),
            element: Element::of(tagged.field.r#type()),
        });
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
/// Every refusal [`crate::descriptor::check_descriptor`] or [`capped_fields`] makes of the set: a census of a set the
/// check refuses would be one of nothing walked, so it is never said as empty (E's should
/// a-refused-set-is-not-an-empty-census, m/90002).
pub fn uncapped_nested(file_descriptor_set: &[u8]) -> Result<Vec<String>, Vec<DescriptorRefusal>> {
    let methods = crate::descriptor::check_descriptor(file_descriptor_set)?;
    let set = FileDescriptorSet::decode(file_descriptor_set)
        .map_err(|e| vec![DescriptorRefusal::Malformed(e.to_string())])?;
    let capped: BTreeSet<(String, String)> =
        capped_fields(file_descriptor_set)?.into_iter().map(|f| (f.message, f.field)).collect();
    let messages = messages_by_name(&set);
    let one_replies = methods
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
pub(crate) fn messages_by_name(set: &FileDescriptorSet) -> HashMap<String, &DescriptorProto> {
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
pub(crate) fn field_is_map(
    messages: &HashMap<String, &DescriptorProto>,
    field: &prost_types::FieldDescriptorProto,
) -> bool {
    messages.get(field.type_name()).and_then(|m| m.options.as_ref()).is_some_and(|o| o.map_entry())
}

#[cfg(test)]
#[path = "at_most_tests.rs"]
mod tests;
