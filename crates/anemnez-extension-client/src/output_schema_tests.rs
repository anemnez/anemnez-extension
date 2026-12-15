//! A listed `outputSchema` holds on a real call (D m/100458, listed-means-valid; M m/100460): every fixture tool the face
//! lists a reply schema for is called over the fixture's socket, its reply decoded the client's way and made the face's
//! tool result, and the result's `structuredContent` validated against the tool's own `outputSchema`.

use anemnez_clock::ManualClock;
use anemnez_extension::descriptor::{check_descriptor, own_of};
use anemnez_extension_fixture::{Variant, serve};
use serde_json::Value;

use crate::{Calls, unary};

/// Whether `value` holds to `schema`, for the subset a face lists: `type` (one or several), `properties`,
/// `additionalProperties: false`, `items`, and `{}` holding anything. The errors, each by its JSON path.
fn validate(schema: &Value, value: &Value, at: &str, errors: &mut Vec<String>) {
    if let Some(types) = schema.get("type") {
        let types: Vec<&str> = match types {
            Value::String(t) => vec![t.as_str()],
            Value::Array(ts) => ts.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        let fits = |t: &str| match t {
            "object" => value.is_object(),
            "array" => value.is_array(),
            "string" => value.is_string(),
            "boolean" => value.is_boolean(),
            "number" => value.is_number(),
            "integer" => value.is_i64() || value.is_u64(),
            "null" => value.is_null(),
            _ => false,
        };
        if !types.iter().any(|t| fits(t)) {
            errors.push(format!("{at}: {value} is not {types:?}"));
            return;
        }
    }
    if let (Some(properties), Some(object)) = (schema.get("properties").and_then(Value::as_object), value.as_object()) {
        for (key, field) in object {
            match properties.get(key) {
                Some(property) => validate(property, field, &format!("{at}.{key}"), errors),
                None if schema.get("additionalProperties") == Some(&Value::Bool(false)) => {
                    errors.push(format!("{at}.{key}: not in the schema"));
                }
                None => {}
            }
        }
    }
    if let (Some(items), Some(array)) = (schema.get("items"), value.as_array()) {
        for (i, item) in array.iter().enumerate() {
            validate(items, item, &format!("{at}[{i}]"), errors);
        }
    }
}

/// The arguments each listed tool is called with: the fixture's own ids, else none.
fn args(name: &str) -> &'static str {
    match name {
        "get" => r#"{"id": "i01"}"#,
        "wait" => r#"{"timeout_ms": 0}"#,
        _ => "{}",
    }
}

/// D's must listed-means-valid: every tool the fixture's face lists a reply schema for answers a real call whose
/// `structuredContent` holds to it. Red with a field's schema at odds with how the client decodes it (a uint64 listed as
/// an integer alone, which the decode writes as a string), or with a listed tool left uncalled.
#[tokio::test(flavor = "multi_thread")]
async fn every_listed_reply_schema_holds_on_a_real_call() {
    let set = Variant::Good.file_descriptor_set();
    let service = own_of(set).map(|s| s.options).expect("declared");
    let tools = anemnez_extension::mcp::flatten(&service, &check_descriptor(set).expect("admitted")).expect("flattens");
    let listed: Vec<_> = tools.iter().filter(|t| t.output_schema.is_some()).collect();
    assert!(
        listed.len() >= 3,
        "the fixture's plain calls list a schema: {:?}",
        listed.iter().map(|t| &t.name).collect::<Vec<_>>()
    );
    let dir = tempfile::tempdir().expect("a temp dir");
    let running = serve(dir.path(), ManualClock::new().clock(), Variant::Good).await.expect("serves");
    let calls = Calls::new(set).expect("the fixture's descriptor reads");
    let mut errors = Vec::new();
    for tool in &listed {
        let request = calls.encode(&tool.path, args(&tool.name)).expect("encodes");
        let reply = unary(running.channel().await.expect("connects"), &tool.path, request, Default::default())
            .await
            .unwrap_or_else(|e| panic!("{} answered: {e}", tool.name));
        let answer = calls.decode(&tool.path, &reply).expect("decodes");
        let result = anemnez_extension::mcp::tool_result(tool, answer, &"0".repeat(32), 1).expect("a tool result");
        let schema = tool.to_json()["outputSchema"].clone();
        validate(&schema, &result["structuredContent"], &tool.name, &mut errors);
    }
    assert!(errors.is_empty(), "structuredContent at odds with outputSchema: {errors:#?}");
}
