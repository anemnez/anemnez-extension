//! A hand-written MCP face says what Agora's flatten would (AX4a, H c315f67; ergon:M/describe-faces). A product that
//! serves its own `tools/list` rather than Agora's is held to the same face: each tool `mcp::flatten` lists from its
//! descriptor is there by name, and no other, each the same whole JSON object by value: every key either side writes
//! (`annotations` too, since a client decides whether to ask before a call by them; J m/79965), so a key flatten adds
//! later is compared from the day it does, never skipped by a list. Tools are matched by name, never by position, and
//! JSON is compared as values, so neither the list's order nor a key's order is a finding (E m/38128).
//!
//! The descriptor is read the consumer's way, by the same one bounded `Describe` read the static-half check makes
//! ([`crate::stable`], rule 2). What a tool is to an agent is the descriptor's to say (a server-streaming method is a
//! stream, one only a product calls is internal), never declared here. Every finding is said in one answer (rule 15).

use anemnez_clock::Clock;
use serde_json::Value;
use tonic::transport::Channel;

/// A tool flatten lists that the product's own face doesn't.
pub const MCP_FACE_MISSING: &str = "mcp-face-missing";
/// A tool the product's own face lists that flatten doesn't.
pub const MCP_FACE_EXTRA: &str = "mcp-face-extra";
/// A tool both list, a key differing (or written by one side only).
pub const MCP_FACE_DIFFERS: &str = "mcp-face-differs";
/// A tool on the product's own face with no string `name`.
pub const MCP_FACE_UNNAMED: &str = "mcp-face-unnamed";
/// A name the product's own face lists more than once.
pub const MCP_FACE_TWICE: &str = "mcp-face-twice";
/// Whether `own`, the product's own `tools/list` entries, says what `flattened` (each of flatten's tools as
/// `Tool::to_json`) does. Pure.
///
/// # Errors
/// Every finding, each led by its name: missing and differing in flatten's order, then extra, unnamed and twice in
/// the face's own.
pub fn matches(own: &[Value], flattened: &[Value]) -> Result<(), Vec<String>> {
    let mut findings = Vec::new();
    let mut named: Vec<(&str, &Value)> = Vec::new();
    for (i, tool) in own.iter().enumerate() {
        match tool.get("name").and_then(Value::as_str) {
            None => findings.push(format!("{MCP_FACE_UNNAMED}: the face's tool {i} has no string name: {tool}")),
            Some(name) if named.iter().any(|(seen, _)| *seen == name) => {
                findings.push(format!("{MCP_FACE_TWICE}: the face lists {name} more than once"));
            }
            Some(name) => named.push((name, tool)),
        }
    }
    let name_of = |tool: &Value| tool.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
    for want in flattened {
        let name = name_of(want);
        let Some((_, have)) = named.iter().find(|(seen, _)| *seen == name) else {
            findings.push(format!("{MCP_FACE_MISSING}: {name} is on flatten's face and not on the product's"));
            continue;
        };
        // Every key either side writes, in a stable order: the whole tool, never a chosen list (J m/79965).
        let keys = |tool: &Value| tool.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default();
        let mut fields = keys(want);
        fields.extend(keys(have));
        fields.sort();
        fields.dedup();
        for field in fields {
            if have.get(&field) != want.get(&field) {
                findings.push(format!(
                    "{MCP_FACE_DIFFERS}: {name}'s {field}\n  flatten: {}\n  face:    {}",
                    want.get(&field).unwrap_or(&Value::Null),
                    have.get(&field).unwrap_or(&Value::Null)
                ));
            }
        }
    }
    for (name, _) in &named {
        if !flattened.iter().any(|want| name_of(want) == *name) {
            findings.push(format!("{MCP_FACE_EXTRA}: {name} is on the product's face and not on flatten's"));
        }
    }
    if findings.is_empty() { Ok(()) } else { Err(findings) }
}

/// [`matches`], over the product on `channel`: its descriptor read by `Describe`, bounded on `clock`, and flattened as
/// Agora flattens it, against `own`, what the product's own MCP face answers at `tools/list`.
///
/// # Errors
/// Every finding, one per line; or why the descriptor couldn't be read or has no face.
pub async fn the_mcp_face_is_flattens(own: &[Value], channel: Channel, clock: &Clock) -> Result<(), String> {
    let (half, tools) = crate::stable::read(channel, clock).await?;
    let Some(tools) = tools else {
        return Err(half.refused.unwrap_or_else(|| "its descriptor has no face".to_owned()));
    };
    let flattened: Vec<Value> = tools.iter().map(anemnez_extension::mcp::Tool::to_json).collect();
    matches(own, &flattened).map_err(|findings| findings.join("\n"))
}

#[cfg(test)]
#[path = "mcp_face_tests.rs"]
mod mcp_face_tests;
