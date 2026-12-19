//! Which of a product's declared methods it offers, and under what tool names: a shared contract's only where its own
//! service states it serves it (CONTRACT.md §7 `a-shared-method-is-listed-only-where-it-runs`), and no two agent methods
//! under one flattened name.

use super::{DescriptorRefusal, Method, Offered, Served, Withheld};
use crate::options::{ORIENT_YIELDS, STATED_BY_FLAGS};

/// D's must [listed-only-where-it-runs] (m/94616): a shared contract's method is offered, so listed and described on
/// every face, only where the product's own service states what serves it, never a tool that answers Unimplemented.
///
/// - **A method's own `stated_by`** (option 20; D m/104471, m/104533): offered only where the product's own service
///   states every flag it names, whichever service declares it. How the SDK's Manage says which of its methods need a
///   part the product fills (`ResourcesGc`, the jobs, `ConfigSet`, the logs), with no package named here.
/// - **`Resources`, by name, until it is gone**: served where the product states `resources_served`, and its long
///   method (`Gc`), which a face starts through `Jobs.Start`, only where it states `jobs_served` too.
///
/// A product's own method, and a shared contract's that needs nothing stated (forge), is offered wherever declared.
///
/// Answers the first flag `method` needs that the product's own service doesn't state, or `None` when it is offered.
fn unstated_for(method: &Method, served: &[Served]) -> Option<&'static str> {
    let own = served.iter().find(|s| !s.options.shared).map(|s| &s.options);
    let unstated = |flag: &str| !own.is_some_and(|own| own.states(flag));
    let service = method.path.trim_start_matches('/').split('/').next().unwrap_or_default();
    let shared = served.iter().any(|s| s.options.shared && s.service == service);
    let long = method.options.blocks || method.options.runs_to_completion;
    let by_name: &[&str] = match service {
        "anemnez.extension.v1.Resources" if shared && long => &["resources_served", "jobs_served"],
        "anemnez.extension.v1.Resources" if shared => &["resources_served"],
        _ => &[],
    };
    let needs = method.options.stated_by.iter().map(String::as_str).chain(by_name.iter().copied());
    // A name that is no flag is refused at the descriptor check (stated-by-unknown), so every name here is one of them.
    needs.filter(|flag| unstated(flag)).find_map(|flag| STATED_BY_FLAGS.iter().copied().find(|known| *known == flag))
}

/// The one orient of a descriptor marking `orients` (CONTRACT.md `#one-orient`; D m/105168): the product's own before a
/// shared contract's, whichever the descriptor names first. Answers the shared one that yields to it, and refuses two of
/// the product's own, or two shared ones, into `refused` (`orient-twice`).
pub(super) fn orient_yielding<'o>(
    orients: &'o [String],
    served: &[Served],
    refused: &mut Vec<DescriptorRefusal>,
) -> Option<&'o str> {
    let service = |path: &str| path.trim_start_matches('/').split('/').next().unwrap_or_default().to_owned();
    let (shared, own): (Vec<&String>, Vec<&String>) =
        orients.iter().partition(|path| served.iter().any(|s| s.options.shared && s.service == service(path)));
    for of in [&own, &shared] {
        for later in of.iter().skip(1) {
            refused.push(DescriptorRefusal::OrientTwice(of[0].clone(), (*later).clone()));
        }
    }
    own.first().and(shared.first()).map(|path| path.as_str())
}

/// `methods` as what is offered and what is withheld, each withheld one with its first unstated flag, and the shared
/// orient `yielding` to the product's own.
pub(super) fn partitioned(methods: Vec<Method>, served: &[Served], yielding: Option<&str>) -> Offered {
    let mut offered = Offered::default();
    for method in methods {
        let unstated = unstated_for(&method, served);
        let yields = yielding.is_some_and(|path| path == method.path).then_some(ORIENT_YIELDS);
        match unstated.or(yields) {
            Some(flag) => offered.withheld.push(Withheld { path: method.path, flag }),
            None => offered.methods.push(method),
        }
    }
    offered
}

/// D's must [a-flattened-name-is-checked]: no two agent methods take one tool name, named by the one
/// [`crate::mcp::tool_name`] a bridge flattens by, so a build refuses what would shadow a tool, never a bridge. On a
/// product serving its configuration the face's `config_set` holds that name too: only Manage's ConfigSet may take it.
pub(super) fn flattened_twice(served: &[Served], methods: &[Method]) -> Vec<DescriptorRefusal> {
    let mut named: Vec<(String, &str)> = Vec::new();
    let mut refused = Vec::new();
    let serves_config = served.iter().any(|s| !s.options.shared && s.options.config_served);
    if serves_config && !methods.iter().any(|m| m.path == crate::mcp::MANAGE_CONFIG_SET_PATH) {
        named.push((crate::mcp::CONFIG_SET_TOOL.into(), crate::mcp::CONFIG_SET_PATH));
    }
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
