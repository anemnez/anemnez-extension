//! A call's resource, read from its request (CONTRACT.md §1, `resource_from`; M m/93708; IRIS.md §4.2): what consent
//! judges and a card names, built by -serve from the call's own bytes before anything judges it, so no product, consent
//! path or Iris re-derives it from the arguments (rule 2).
//!
//! A template is literal text with placeholders. `{field}` is a top-level, non-repeated string field of the request,
//! named by its proto name as `Repeat.same_by` names one, and checked as a keyed route's key is
//! ([`crate::options::check_route_key`]). `{=name}` is a value the product hands -serve when it builds its routes (its
//! own config, e.g. `{=host}`), never the request's, so `github:{=host}/{owner}/{repo}` reads whole and a caller steers
//! nothing but its own fields' values. Pure: the descriptor check, serve's start and each call read this one parser.

use std::collections::BTreeMap;

use prost_types::DescriptorProto;

use crate::options::{RouteKeyRefusal, check_route_key};

/// The characters a filled field's value may not hold: a separator (`/`, `:`), so a value never reaches past its own
/// place in the resource; a brace, so a filled resource can't be read as a template again; and `%`, so no value is
/// percent-encoded into one a reader that decodes takes for another place (`a%2fb` read as `a/b`, `%2e%2e` as `..`;
/// M's must a-percent-is-no-escape: decoding once and checking again only moves it to `%252f`). No GitHub owner or
/// repository, label or tracker key holds one. Characters a person can't read as written are refused as well
/// ([`value_admits`]).
pub const REFUSED_IN_A_VALUE: [char; 5] = ['/', ':', '{', '}', '%'];

/// One part of a checked template.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Part {
    /// Literal text, as written.
    Text(String),
    /// A request field's value: its proto name, and its number, so a call's bytes are read without decoding the whole
    /// message.
    Field { name: String, number: u32 },
    /// A value the product hands -serve at its start, by name.
    Given(String),
}

/// A checked `resource_from` template: every placeholder names what it may.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    text: String,
    parts: Vec<Part>,
}

/// Why a call's resource couldn't be built: the call is refused [`crate::refusal::RESOURCE_UNREAD`] before anything
/// judges it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unfilled {
    /// The field is absent or empty, or its value is one [`value_admits`] refuses, a character or a dot segment (the
    /// field's name; never its value).
    Field(String),
    /// The request's bytes don't read as a message, or the field's value isn't UTF-8 text.
    Message,
    /// A `{=name}` the product didn't hand: serve's start refuses that ([`Template::unhanded`]), so it's never met on a
    /// served call.
    Given(String),
}

impl std::fmt::Display for Unfilled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unfilled::Field(name) => {
                write!(
                    f,
                    "field {name} is empty, `.` or `..`, has a space at an end, or holds `/`, `:`, `%`, a brace or a \
                     character a person can't read as written"
                )
            }
            Unfilled::Message => f.write_str("the request doesn't read as a message of text fields"),
            Unfilled::Given(name) => write!(f, "{{={name}}} was not handed to the server"),
        }
    }
}

/// Whether a filled field's value may enter a resource: not empty, holding none of [`REFUSED_IN_A_VALUE`] and no
/// character a person can't read as written ([`crate::label::unplain`], plain_label's character rules without its
/// 64-character bound, since a GitHub name runs to 100; a middle dot is refused with them; E's should
/// a-resource-is-shown-to-a-person), no space at either end, and not a dot segment (M's must a-dot-segment-is-unread):
/// `.` or `..` as the whole value is a place a reader that resolves paths takes for another (`github:host/../repo` is
/// another owner's). A percent-encoded dot never gets this far: `%` is refused outright. Dots within a name are a
/// name's.
#[must_use]
pub fn value_admits(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with(' ')
        && !value.ends_with(' ')
        && !value.chars().any(|c| crate::label::unplain(c).is_some() || REFUSED_IN_A_VALUE.contains(&c))
        && !dot_segment(value)
}

/// `.` or `..`.
fn dot_segment(value: &str) -> bool {
    value == "." || value == ".."
}

/// A method's `resource_from` `template`, when it names one, checked against its request `input` (the descriptor's
/// check, [`crate::descriptor::check_descriptor`]): a refusal it earns is pushed onto `refused` (`resource-from`, or
/// the input unknown).
pub(crate) fn checked(
    path: &str,
    template: Option<&str>,
    input: Option<&DescriptorProto>,
    refused: &mut Vec<crate::descriptor::DescriptorRefusal>,
) -> Option<Template> {
    use crate::descriptor::DescriptorRefusal;
    let template = template?;
    let Some(input) = input else {
        refused.push(DescriptorRefusal::InputUnknown(path.to_owned()));
        return None;
    };
    Template::check(input, template)
        .map_err(|why| refused.push(DescriptorRefusal::ResourceFrom(path.to_owned(), why)))
        .ok()
}

impl Template {
    /// Check `template` against the method's request message `input`: each `{field}` a top-level, non-repeated string
    /// field, each `{=name}` a name of lowercase letters, digits and `_`, at least one `{field}` (a template with none
    /// is a constant: say the resource in the method's description instead), and every brace closed.
    ///
    /// # Errors
    /// Why it isn't one, in words naming the placeholder: `resource-from` at the descriptor check.
    pub fn check(input: &DescriptorProto, template: &str) -> Result<Template, String> {
        let mut parts = Vec::new();
        let mut text = String::new();
        let mut rest = template;
        while let Some(at) = rest.find(['{', '}']) {
            if rest[at..].starts_with('}') {
                return Err(format!("a `}}` with no `{{` before it, in {template:?}"));
            }
            text.push_str(&rest[..at]);
            let after = &rest[at + 1..];
            let Some(close) = after.find(['{', '}']).filter(|&c| after[c..].starts_with('}')) else {
                return Err(format!("an unclosed `{{` in {template:?}"));
            };
            if !text.is_empty() {
                parts.push(Part::Text(std::mem::take(&mut text)));
            }
            let inner = &after[..close];
            parts.push(placeholder(input, inner)?);
            rest = &after[close + 1..];
        }
        text.push_str(rest);
        if !text.is_empty() {
            parts.push(Part::Text(text));
        }
        if !parts.iter().any(|p| matches!(p, Part::Field { .. })) {
            return Err(format!(
                "{template:?} names no field of {}: a constant resource is said in the method's description",
                input.name()
            ));
        }
        Ok(Template { text: template.to_owned(), parts })
    }

    /// The template as written.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Its parts, in order.
    #[must_use]
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// Each `{=name}` this template reads that `given` doesn't hold, or holds empty, in order: serve's start refuses
    /// the product by these names, never meeting one on a call.
    #[must_use]
    pub fn unhanded(&self, given: &BTreeMap<String, String>) -> Vec<String> {
        self.parts
            .iter()
            .filter_map(|p| match p {
                Part::Given(name) if given.get(name).is_none_or(String::is_empty) => Some(name.clone()),
                _ => None,
            })
            .collect()
    }

    /// The resource of one call: `message` (one request message's bytes, as received) read for each `{field}`, the
    /// last occurrence of a field as a decoder keeps it, so the resource names what the product's handler reads.
    ///
    /// # Errors
    /// The first placeholder it couldn't fill ([`Unfilled`]).
    pub fn fill(&self, message: &[u8], given: &BTreeMap<String, String>) -> Result<String, Unfilled> {
        let values = field_values(message, &self.parts)?;
        let mut out = String::new();
        for part in &self.parts {
            match part {
                Part::Text(text) => out.push_str(text),
                Part::Field { name, number } => match values.get(number) {
                    Some(value) if value_admits(value) => out.push_str(value),
                    _ => return Err(Unfilled::Field(name.clone())),
                },
                Part::Given(name) => match given.get(name) {
                    Some(value) if !value.is_empty() => out.push_str(value),
                    _ => return Err(Unfilled::Given(name.clone())),
                },
            }
        }
        Ok(out)
    }
}

/// One placeholder's inside, checked.
fn placeholder(input: &DescriptorProto, inner: &str) -> Result<Part, String> {
    if let Some(name) = inner.strip_prefix('=') {
        let named = !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        return if named {
            Ok(Part::Given(name.to_owned()))
        } else {
            Err(format!("`{{={name}}}` is no given's name: lowercase letters, digits and `_`"))
        };
    }
    if inner.is_empty() {
        return Err("an empty `{}` names no field".to_owned());
    }
    let message = input.name();
    match check_route_key(input, inner) {
        Ok(key) => Ok(Part::Field { name: inner.to_owned(), number: u32::try_from(key.number).unwrap_or(0) }),
        Err(RouteKeyRefusal::NoSuchField { .. }) => Err(format!("`{{{inner}}}` is not a top-level field of {message}")),
        Err(RouteKeyRefusal::NotAString { .. }) => Err(format!("`{{{inner}}}` of {message} is not a string")),
        Err(RouteKeyRefusal::Repeated { .. }) => Err(format!("`{{{inner}}}` of {message} is repeated")),
    }
}

/// Each `{field}`'s last value in `message`, by number; a field absent from the bytes is absent here.
fn field_values(message: &[u8], parts: &[Part]) -> Result<BTreeMap<u32, String>, Unfilled> {
    use prost::encoding::{DecodeContext, WireType, decode_key, decode_varint, skip_field};
    let wanted: Vec<u32> = parts
        .iter()
        .filter_map(|p| match p {
            Part::Field { number, .. } => Some(*number),
            _ => None,
        })
        .collect();
    let mut values = BTreeMap::new();
    let mut buf = message;
    while !buf.is_empty() {
        let (number, wire) = decode_key(&mut buf).map_err(|_| Unfilled::Message)?;
        if !wanted.contains(&number) {
            skip_field(wire, number, &mut buf, DecodeContext::default()).map_err(|_| Unfilled::Message)?;
            continue;
        }
        if wire != WireType::LengthDelimited {
            return Err(Unfilled::Message);
        }
        let len =
            usize::try_from(decode_varint(&mut buf).map_err(|_| Unfilled::Message)?).map_err(|_| Unfilled::Message)?;
        let (value, rest) = buf.split_at_checked(len).ok_or(Unfilled::Message)?;
        buf = rest;
        let value = std::str::from_utf8(value).map_err(|_| Unfilled::Message)?;
        values.insert(number, value.to_owned());
    }
    Ok(values)
}

#[cfg(test)]
#[path = "resource_from_tests.rs"]
mod tests;
