//! Who fills a field, when its descriptor says (CONTRACT.md `#a-field-may-say-who-fills-it`; D m/83881, E m/83882):
//! the field option `anemnez_field.filled`. A `CALLER` field is the caller's own identity, filled by the face from
//! who is calling; a `FACE` field is one the face computes whole from its own state. Neither is a user's argument, so
//! every face hides it, and AX4's parity check skips it, read here and never from a list (rule 2).
//!
//! Hiding is presentation, never the check: a `CALLER` value a request carries is admitted only when it is the
//! caller's own (-serve). Read by the one walk every field option is read by ([`crate::media`]'s `tagged`). The set is
//! closed: a value this build doesn't know, `filled` on a repeated or message field, or `CALLER` on a field that isn't
//! a string refuses the descriptor by name.

use prost_types::field_descriptor_proto::{Label, Type};

use crate::descriptor::DescriptorRefusal;

/// Who fills a field, as `anemnez_field.filled` says it. Absent (UNSPECIFIED, 0): the caller, as any field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Filled {
    /// The face, from who is calling (`member`): the server admits only the caller's own value.
    Caller,
    /// The face, whole from its own state (`now_ms`, a lease, a session).
    Face,
}

impl Filled {
    /// Its number on the wire (`anemnez.extension.v1.Filled`).
    #[must_use]
    pub fn number(self) -> i32 {
        match self {
            Filled::Caller => 1,
            Filled::Face => 2,
        }
    }

    /// The word a face says it as (describe-cli's `filled`).
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Filled::Caller => "caller",
            Filled::Face => "face",
        }
    }

    fn of(number: i32) -> Option<Option<Filled>> {
        match number {
            0 => Some(None),
            1 => Some(Some(Filled::Caller)),
            2 => Some(Some(Filled::Face)),
            _ => None,
        }
    }
}

/// One field that says who fills it: its message (`.pkg.Message`), its name, and who.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct FilledField {
    pub message: String,
    pub field: String,
    pub filled: Filled,
}

/// Every field in the set that says who fills it, in descriptor order, with every refusal: a value this build
/// doesn't know (`filled-unknown`), `CALLER` on a repeated or message field (`filled-not-scalar`) or on a field that
/// isn't a string (`filled-caller-not-string`), and option bytes that don't read (`field-options-malformed`). `FACE`
/// may mark any field, repeated or a message too: the face computes it whole and the server judges nothing by it, so
/// its shape is the face's (A m/2 direct: Stoa's `shown` marks and `channels_from` resume points).
///
/// # Errors
/// Every [`DescriptorRefusal`] found, in descriptor order.
pub fn filled_fields(file_descriptor_set: &[u8]) -> Result<Vec<FilledField>, Vec<DescriptorRefusal>> {
    let mut found = Vec::new();
    let mut refused = Vec::new();
    for tagged in crate::media::tagged(file_descriptor_set)? {
        let Some(filled) = Filled::of(tagged.options.filled) else {
            refused.push(DescriptorRefusal::FilledUnknown(tagged.path, tagged.options.filled));
            continue;
        };
        let Some(filled) = filled else { continue };
        let ty = tagged.field.r#type();
        let scalar = tagged.field.label() != Label::Repeated && !matches!(ty, Type::Message | Type::Group);
        if filled == Filled::Caller && !scalar {
            refused.push(DescriptorRefusal::FilledNotScalar(tagged.path));
            continue;
        }
        if filled == Filled::Caller && ty != Type::String {
            refused.push(DescriptorRefusal::FilledCallerNotString(tagged.path));
            continue;
        }
        found.push(FilledField { message: tagged.message, field: tagged.field.name().to_owned(), filled });
    }
    if refused.is_empty() { Ok(found) } else { Err(refused) }
}

/// A method input's `CALLER` fields, by number and name: what a verifier checks a request's values against.
#[must_use]
pub fn caller_fields(input: &[crate::descriptor::Field]) -> Vec<(u32, String)> {
    input
        .iter()
        .filter(|f| f.filled == Some(Filled::Caller))
        .filter_map(|f| u32::try_from(f.number).ok().map(|n| (n, f.name.clone())))
        .collect()
}

/// Whether every value `message` (one request message's bytes, as received) carries in a `CALLER` field of `fields`
/// is the caller's own, by `owns`: the must caller-never-trusted (D m/83881), checked where the caller is known and
/// never only hidden by a face. A field absent or empty is admitted: the face fills it, or the product reads the caller
/// from the call. Each occurrence is checked, not only the last a decoder keeps. Pure, so the rule has its rows.
///
/// # Errors
/// The name of the first field whose value isn't the caller's own; `message` itself when its bytes don't read as a
/// message, a value that isn't UTF-8 included (fail closed).
pub fn caller_fields_admit(
    message: &[u8],
    fields: &[(u32, String)],
    owns: impl Fn(&str) -> bool,
) -> Result<(), String> {
    use prost::encoding::{DecodeContext, WireType, decode_key, decode_varint, skip_field};
    if fields.is_empty() {
        return Ok(());
    }
    let unread = || "message".to_owned();
    let mut buf = message;
    while !buf.is_empty() {
        let (number, wire) = decode_key(&mut buf).map_err(|_| unread())?;
        let Some((_, name)) = fields.iter().find(|(n, _)| *n == number) else {
            skip_field(wire, number, &mut buf, DecodeContext::default()).map_err(|_| unread())?;
            continue;
        };
        if wire != WireType::LengthDelimited {
            return Err(name.clone());
        }
        let len = usize::try_from(decode_varint(&mut buf).map_err(|_| unread())?).map_err(|_| unread())?;
        let (value, rest) = buf.split_at_checked(len).ok_or_else(unread)?;
        buf = rest;
        let value = std::str::from_utf8(value).map_err(|_| unread())?;
        if !value.is_empty() && !owns(value) {
            return Err(name.clone());
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "filled_tests.rs"]
mod tests;
