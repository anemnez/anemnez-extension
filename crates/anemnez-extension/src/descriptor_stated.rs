//! Which of a product's declared methods it offers, and under what tool names: a shared contract's only where its own
//! service states it serves it (CONTRACT.md §7 `a-shared-method-is-listed-only-where-it-runs`), and no two agent methods
//! under one flattened name.

use super::{DescriptorRefusal, Method, Served};

/// D's must [listed-only-where-it-runs] (m/94616): a shared contract's method is offered, so listed and described on
/// every face, only where the product's own service states what serves it, never a tool that answers Unimplemented.
/// `Resources` is served where the product states `resources_served`, and its long method (`Gc`), which a face starts
/// through `Jobs.Start`, only where it states `jobs_served` too. A product's own method, and a shared contract that
/// needs nothing stated (forge), is offered wherever it is declared.
pub(super) fn stated_for(method: &Method, served: &[Served]) -> bool {
    let service = method.path.trim_start_matches('/').split('/').next().unwrap_or_default();
    if !served.iter().any(|s| s.options.shared && s.service == service) {
        return true;
    }
    let Some(own) = served.iter().find(|s| !s.options.shared).map(|s| &s.options) else { return false };
    let long = method.options.blocks || method.options.runs_to_completion;
    match service {
        "anemnez.extension.v1.Resources" => own.resources_served && (!long || own.jobs_served),
        _ => true,
    }
}

/// D's must [a-flattened-name-is-checked]: no two agent methods take one tool name, named by the one
/// [`crate::mcp::tool_name`] a bridge flattens by, so a build refuses what would shadow a tool, never a bridge.
pub(super) fn flattened_twice(served: &[Served], methods: &[Method]) -> Vec<DescriptorRefusal> {
    let mut named: Vec<(String, &str)> = Vec::new();
    let mut refused = Vec::new();
    for method in methods.iter().filter(|m| crate::exposure::exposure(&m.options).face == crate::exposure::Face::Agent)
    {
        let name = crate::mcp::tool_name(&method.path, served);
        match named.iter().find(|(n, _)| *n == name) {
            Some((_, first)) => {
                refused.push(DescriptorRefusal::FlattenedNameTwice(name, (*first).to_owned(), method.path.clone()));
            }
            None => named.push((name, &method.path)),
        }
    }
    refused
}
