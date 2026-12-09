//! A hand-written MCP face against flatten's: by name, by value, every finding at once.

use serde_json::{Value, json};

use super::*;

fn tool(name: &str, description: &str) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": { "type": "object", "properties": { "train": { "type": "string" } } },
        "annotations": { "readOnlyHint": false, "destructiveHint": true, "openWorldHint": false },
        "_meta": { "anemnez": { "path": format!("/h.v1.H/{name}"), "effect": "WRITE" } },
    })
}

/// E m/38128: matched by name and compared by value, so the face's own order, and its keys' order, are no finding.
#[test]
fn order_is_no_finding() {
    let flattened = [tool("land", "Land a train."), tool("park", "Park a train.")];
    let reordered: Value = serde_json::from_str(
        r#"{"_meta":{"anemnez":{"effect":"WRITE","path":"/h.v1.H/land"}},"annotations":{"openWorldHint":false,"destructiveHint":true,"readOnlyHint":false},"inputSchema":{"properties":{"train":{"type":"string"}},"type":"object"},"description":"Land a train.","name":"land"}"#,
    )
    .unwrap();
    assert_eq!(matches(&[tool("park", "Park a train."), reordered], &flattened), Ok(()));
}

/// Rule 15: every finding said at once, each by name: a missing tool, an extra one, a differing field, an unnamed
/// tool and a name twice.
#[test]
fn every_finding_is_said_at_once() {
    let flattened = [tool("land", "Land a train."), tool("park", "Park a train.")];
    let own = [
        tool("land", "Land a train (3 waiting)."),
        tool("land", "Land a train."),
        tool("sweep", "Sweep."),
        json!({ "description": "no name" }),
    ];
    let found = matches(&own, &flattened).expect_err("red");
    let leads: Vec<&str> = found.iter().map(|f| f.split(':').next().unwrap()).collect();
    assert_eq!(
        leads,
        [MCP_FACE_TWICE, MCP_FACE_UNNAMED, MCP_FACE_DIFFERS, MCP_FACE_MISSING, MCP_FACE_EXTRA],
        "{found:#?}"
    );
    assert!(found[2].starts_with("mcp-face-differs: land's description"), "{}", found[2]);
}

/// Every key is compared, never a chosen list: each of flatten's keys drifting is red by its name, and so is one only
/// the face writes.
#[test]
fn every_key_is_compared() {
    let flattened = [tool("land", "Land a train.")];
    let fields: Vec<String> = flattened[0].as_object().unwrap().keys().filter(|k| *k != "name").cloned().collect();
    for field in fields.iter().map(String::as_str).chain(["title"]) {
        let mut drifted = tool("land", "Land a train.");
        drifted[field] = json!("drifted");
        let found = matches(&[drifted], &flattened).expect_err(field);
        assert_eq!(found.len(), 1, "{found:#?}");
        assert!(found[0].starts_with(&format!("{MCP_FACE_DIFFERS}: land's {field}")), "{}", found[0]);
    }
}

/// J m/79965: the hints a client decides whether to ask by are the face's own to keep true. A WRITE tool a face calls
/// read-only, or lists with no annotations at all, is red by name; and a key flatten writes that a face leaves out
/// (title, say, once flatten writes it) is red on the day flatten does.
#[test]
fn annotations_that_say_otherwise_are_red_by_name() {
    let flattened = [tool("land", "Land a train.")];
    let mut flipped = tool("land", "Land a train.");
    flipped["annotations"]["readOnlyHint"] = json!(true);
    flipped["annotations"]["destructiveHint"] = json!(false);
    let found = matches(&[flipped], &flattened).expect_err("red");
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].starts_with("mcp-face-differs: land's annotations"), "{}", found[0]);
    let mut bare = tool("land", "Land a train.");
    bare.as_object_mut().unwrap().remove("annotations");
    let found = matches(&[bare], &flattened).expect_err("red");
    assert!(found[0].starts_with("mcp-face-differs: land's annotations"), "{}", found[0]);
    let mut newer = tool("land", "Land a train.");
    newer["title"] = json!("Land");
    let found = matches(&[tool("land", "Land a train.")], &[newer]).expect_err("red");
    assert!(found[0].starts_with("mcp-face-differs: land's title"), "{}", found[0]);
}

/// Through the reader's path: a product's Describe read as Agora reads it, flattened, against a face that says the
/// same (green), one whose description drifted (red, named), and one that lists nothing (red, missing).
#[tokio::test]
async fn a_products_face_is_held_to_its_descriptor_through_describe() {
    use crate::serve_tests::{descriptor_with, land_options};
    use crate::stable::{Restartable, stable_tests::Serves, static_half};
    let service = crate::pb::ServiceOptions {
        contract: "h".into(),
        version: "1.0.0".into(),
        cursor_scope: crate::pb::CursorScope::Instance as i32,
        guidance: "H lands trains.".into(),
        ..Default::default()
    };
    // The read is bounded on a clock no one advances: real I/O answers it, and its bound is the check's to keep.
    let manual = anemnez_clock::ManualClock::new();
    let clock = manual.clock();
    let fds =
        descriptor_with("h.v1", &land_options(crate::pb::Effect::Write, crate::pb::Callers::Agent), Some(&service));
    let mut product = Serves::of(fds);
    let channel = product.up().await.unwrap();
    let listed = static_half(channel.clone(), &clock).await.unwrap().tools;
    let own: Vec<Value> = listed.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert!(!own.is_empty(), "the premise: Land is an agent's tool");
    assert_eq!(the_mcp_face_is_flattens(&own, channel.clone(), &clock).await, Ok(()));

    let mut drifted = own.clone();
    drifted[0]["description"] = json!("Land a train, live.");
    let red = the_mcp_face_is_flattens(&drifted, channel.clone(), &clock).await.expect_err("red");
    assert!(red.starts_with(MCP_FACE_DIFFERS), "{red}");
    let red = the_mcp_face_is_flattens(&[], channel, &clock).await.expect_err("red");
    assert!(red.starts_with(MCP_FACE_MISSING), "{red}");
    product.down().await;
}
