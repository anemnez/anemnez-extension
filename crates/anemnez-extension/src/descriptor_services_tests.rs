//! One product, one `Describe`, several contracts (CONTRACT.md `#one-describe-serves-several-contracts`, D's ruling
//! 2026-12-04): every service that declares itself is read, the product's own marked, and what a shared contract
//! may not carry is refused by name.

use super::tests::{herald as own_instance, services};
use super::*;
use crate::options::CursorScope;

/// The product's own herald, its cursors resuming at any instance: a scope the shared contract must take from it.
fn herald() -> wire::ServiceOptions {
    wire::ServiceOptions { cursor_scope: 1, ..own_instance() }
}

/// forge.v1, a contract written to be served by many products: shared, and stating none of the product's own options.
fn forge() -> wire::ServiceOptions {
    wire::ServiceOptions {
        contract: "forge".into(),
        version: "1.0.0".into(),
        shared: true,
        ..wire::ServiceOptions::default()
    }
}

/// [no-reader-takes-the-first]: every service that declares itself is read, in descriptor order, and the own one is
/// found by its mark, never by its place. A shared contract takes the product's cursor scope.
#[test]
fn a_product_serves_its_own_contract_and_a_shared_one() {
    for order in [
        [("Discovery", Some(forge())), ("Herald", Some(herald()))],
        [("Herald", Some(herald())), ("Discovery", Some(forge()))],
    ] {
        let entries: Vec<(&str, Option<&wire::ServiceOptions>)> = order.iter().map(|(n, o)| (*n, o.as_ref())).collect();
        let fds = services(&entries);
        let served = services_of(&fds).expect("both are served");
        let contracts: Vec<(&str, bool)> =
            served.iter().map(|s| (s.options.contract.as_str(), s.options.shared)).collect();
        assert_eq!(contracts.len(), 2, "{contracts:?}");
        assert!(contracts.contains(&("herald", false)) && contracts.contains(&("forge", true)), "{contracts:?}");
        let own = own_of(&fds).expect("the own one");
        assert_eq!((own.service.as_str(), own.options.contract.as_str()), ("herald.v2.Herald", "herald"));
        let shared = served.iter().find(|s| s.options.shared).expect("the shared one");
        assert_eq!(shared.service, "herald.v2.Discovery");
        assert_eq!(shared.options.cursor_scope, CursorScope::Swarm, "the product's own scope");
        assert!(check_descriptor(&fds).is_ok(), "a product with two contracts is admitted");
    }
}

/// M's should, rule 15: a shared contract stating any option that is the product's own is refused by name for each,
/// never silently not read.
#[test]
fn a_shared_service_carrying_an_own_option_is_refused_by_name() {
    let carrying = wire::ServiceOptions {
        guidance: "Forge.".into(),
        cursor_scope: 1,
        parts_depth: 1,
        events_kept: 8,
        routes_served: true,
        config_served: true,
        jobs_served: true,
        logs_served: true,
        resources_served: true,
        ..forge()
    };
    let refused =
        services_of(&services(&[("Herald", Some(&herald())), ("Discovery", Some(&carrying))])).expect_err("refused");
    let named: Vec<String> = refused.iter().map(ToString::to_string).collect();
    for option in [
        "guidance",
        "cursor_scope",
        "parts_depth",
        "events_kept",
        "routes_served",
        "config_served",
        "jobs_served",
        "logs_served",
        "resources_served",
    ] {
        assert!(
            refused.contains(&DescriptorRefusal::SharedCarriesOwnOption("herald.v2.Discovery".into(), option)),
            "{option}: {named:?}"
        );
    }
    assert!(named[0].starts_with("herald.v2.Discovery: shared-carries-own-option: "), "{named:?}");
}

/// Exactly one own service: every service shared is own-missing, two own ones are own-twice (both named), and two
/// naming one contract are contract-twice. check_descriptor says each, so a build refuses what a bridge would.
#[test]
fn a_product_has_exactly_one_own_service_and_no_contract_twice() {
    let only_shared = services(&[("Discovery", Some(&forge()))]);
    assert_eq!(services_of(&only_shared).expect_err("refused"), vec![DescriptorRefusal::OwnMissing]);
    let mut other = herald();
    other.contract = "other".into();
    let two_own = services(&[("Herald", Some(&herald())), ("Other", Some(&other))]);
    let own_twice = DescriptorRefusal::OwnTwice("herald.v2.Herald".into(), "herald.v2.Other".into());
    assert_eq!(services_of(&two_own).expect_err("refused"), vec![own_twice.clone()]);
    let mut forge_again = forge();
    forge_again.version = "1.1.0".into();
    let twice = services(&[("Herald", Some(&herald())), ("Discovery", Some(&forge())), ("Again", Some(&forge_again))]);
    let contract_twice =
        DescriptorRefusal::ContractTwice("forge".into(), "herald.v2.Discovery".into(), "herald.v2.Again".into());
    assert_eq!(services_of(&twice).expect_err("refused"), vec![contract_twice.clone()]);
    assert_eq!(check_descriptor(&only_shared).expect_err("refused"), vec![DescriptorRefusal::OwnMissing]);
    assert_eq!(check_descriptor(&two_own).expect_err("refused"), vec![own_twice]);
    assert_eq!(check_descriptor(&twice).expect_err("refused"), vec![contract_twice]);
}

/// The relaxed check never newly refuses a descriptor that serves one contract or none: what its reader refused
/// before (service-options-missing), only its reader says.
#[test]
fn check_descriptor_says_only_the_several_contract_refusals() {
    assert!(check_descriptor(&services(&[("Herald", None)])).is_ok(), "no service declared: its reader says so");
    assert_eq!(
        services_of(&services(&[("Herald", None)])).expect_err("refused"),
        vec![DescriptorRefusal::ServiceOptionsMissing]
    );
    assert!(check_descriptor(&services(&[("Admin", None), ("Herald", Some(&herald()))])).is_ok());
}

/// A method of the herald messages, admitted for agents, saying `description`.
fn agent_method(name: &str, description: &str) -> Vec<u8> {
    let options = wire::MethodOptions { description: description.into(), ..super::tests::good() };
    super::tests::method(name, ".herald.v2.LandRequest", ".herald.v2.LandReply", Some(&options))
}

/// D's must [per-method-identity]: the same method name under two contracts is two methods, each with its own
/// service's path and its own options, and two tools: the own `repos` and the shared `forge_repos`.
#[test]
fn the_same_method_under_two_contracts_keeps_its_own_options_and_tool() {
    let fds = super::tests::served_set(vec![
        ("Herald", Some(&herald()), vec![agent_method("Repos", "The trains' repos.")]),
        ("Discovery", Some(&forge()), vec![agent_method("Repos", "The repos this forge serves.")]),
    ]);
    let methods = check_descriptor(&fds).expect("admitted");
    let said: Vec<(&str, &str)> = methods.iter().map(|m| (m.path.as_str(), m.options.description.as_str())).collect();
    assert_eq!(
        said,
        [
            ("/herald.v2.Herald/Repos", "The trains' repos."),
            ("/herald.v2.Discovery/Repos", "The repos this forge serves."),
        ]
    );
    let served = services_of(&fds).expect("served");
    let tools =
        crate::mcp::flatten_served(&served, &methods, &crate::describe::Registry::Undeclared).expect("flattens");
    let named: Vec<(&str, &str)> = tools.iter().map(|t| (t.name.as_str(), t.path.as_str())).collect();
    assert!(named.contains(&("repos", "/herald.v2.Herald/Repos")), "{named:?}");
    assert!(named.contains(&("forge_repos", "/herald.v2.Discovery/Repos")), "{named:?}");
    assert!(named.iter().any(|(n, _)| *n == crate::mcp::EVENTS_TOOL), "the own service keeps events: {named:?}");
}

/// D's must [a-flattened-name-is-checked]: a shared contract's `forge_repos` meeting an own `ForgeRepos` is refused at
/// build by name, both methods named, as is any two agent methods snaking to one name; never left for a bridge.
#[test]
fn two_methods_taking_one_tool_name_are_refused_at_build() {
    let fds = super::tests::served_set(vec![
        ("Herald", Some(&herald()), vec![agent_method("ForgeRepos", "Own.")]),
        ("Discovery", Some(&forge()), vec![agent_method("Repos", "Shared.")]),
    ]);
    assert_eq!(
        check_descriptor(&fds).expect_err("refused"),
        vec![DescriptorRefusal::FlattenedNameTwice(
            "forge_repos".into(),
            "/herald.v2.Herald/ForgeRepos".into(),
            "/herald.v2.Discovery/Repos".into()
        )]
    );
    let said = DescriptorRefusal::FlattenedNameTwice("forge_repos".into(), "a".into(), "b".into()).to_string();
    assert!(said.starts_with("a and b: flattened-name-twice: "), "{said}");
    let snaking = super::tests::served_set(vec![(
        "Herald",
        Some(&herald()),
        vec![agent_method("GetURL", "One."), agent_method("GetUrl", "Two.")],
    )]);
    let refused = check_descriptor(&snaking).expect_err("refused");
    assert_eq!(refused.iter().map(DescriptorRefusal::name).collect::<Vec<_>>(), ["flattened-name-twice"]);
}

/// [a-product-holds-its-long-calls] (D m/87209): a product stating `jobs_served` on its own service is read so, which is
/// how a face learns from Describe, never from a version, that it starts a long method's job there and holds none.
#[test]
fn a_product_serving_jobs_is_read_from_its_own_service() {
    let serving = wire::ServiceOptions { jobs_served: true, ..herald() };
    for (own, says) in [(serving, true), (herald(), false)] {
        let fds = services(&[("Herald", Some(&own)), ("Discovery", Some(&forge()))]);
        let read = own_of(&fds).expect("the own one");
        assert_eq!(read.options.jobs_served, says, "{own:?}");
        assert!(check_descriptor(&fds).is_ok(), "admitted either way");
    }
}

/// [a-product-serves-its-own-logs] (D m/87899): a product stating `logs_served` on its own service is read so, which is
/// how a face learns from Describe, never from a version, that it may ask the instance for its logs before reading its
/// files. Red with the option's wire tag left unmapped.
#[test]
fn a_product_serving_logs_is_read_from_its_own_service() {
    let serving = wire::ServiceOptions { logs_served: true, ..herald() };
    for (own, says) in [(serving, true), (herald(), false)] {
        let fds = services(&[("Herald", Some(&own)), ("Discovery", Some(&forge()))]);
        let read = own_of(&fds).expect("the own one");
        assert_eq!(read.options.logs_served, says, "{own:?}");
        assert!(check_descriptor(&fds).is_ok(), "admitted either way");
    }
}

/// [a-product-serves-its-own-resources] (D m/90577): a product stating `resources_served` on its own service is read
/// so, which is how a face learns from Describe that it may ask the instance for `resources usage`. Red with the
/// option's wire tag left unmapped.
#[test]
fn a_product_serving_resources_is_read_from_its_own_service() {
    let serving = wire::ServiceOptions { resources_served: true, ..herald() };
    for (own, says) in [(serving, true), (herald(), false)] {
        let fds = services(&[("Herald", Some(&own)), ("Discovery", Some(&forge()))]);
        let read = own_of(&fds).expect("the own one");
        assert_eq!(read.options.resources_served, says, "{own:?}");
        assert!(check_descriptor(&fds).is_ok(), "admitted either way");
    }
}

/// The SDK's Manage, shared and unprefixed, in its own file and package beside herald's (D m/99508).
fn with_manage(manage: &wire::ServiceOptions) -> Vec<u8> {
    use prost::Message as _;
    use prost_types::{FileDescriptorProto, ServiceDescriptorProto};
    let mut file = FileDescriptorProto {
        name: Some("anemnez/service/v1/manage.proto".into()),
        package: Some("anemnez.service.v1".into()),
        ..Default::default()
    }
    .encode_to_vec();
    let mut service = ServiceDescriptorProto { name: Some("Manage".into()), ..Default::default() }.encode_to_vec();
    service.extend(super::tests::ld(3, &super::tests::ld(SERVICE_OPTIONS_FIELD, &manage.encode_to_vec())));
    file.extend(super::tests::ld(6, &service));
    let mut set = services(&[("Herald", Some(&herald()))]);
    set.extend(super::tests::ld(1, &file));
    set
}

fn manage() -> wire::ServiceOptions {
    wire::ServiceOptions {
        contract: "manage".into(),
        version: "1.0.0".into(),
        shared: true,
        unprefixed: true,
        ..wire::ServiceOptions::default()
    }
}

/// D m/99508: the SDK's Manage states `unprefixed`, and its shared verbs flatten as their own names (`metrics`, as the
/// User named fabric__metrics), while every other shared contract keeps its prefix.
#[test]
fn the_sdks_manage_flattens_its_shared_verbs_unprefixed() {
    let served = services_of(&with_manage(&manage())).expect("served");
    let manage = served.iter().find(|s| s.service == UNPREFIXED_SERVICE).expect("Manage");
    assert!(manage.options.shared && manage.options.unprefixed, "{:?}", manage.options);
    assert_eq!(crate::mcp::tool_name("/anemnez.service.v1.Manage/Metrics", &served), "metrics");
    assert_eq!(crate::mcp::tool_name("/anemnez.service.v1.Manage/ResourcesUsage", &served), "resources_usage");
    let with_forge = services_of(&services(&[("Herald", Some(&herald())), ("Discovery", Some(&forge()))])).expect("ok");
    assert_eq!(crate::mcp::tool_name("/herald.v2.Discovery/Repos", &with_forge), "forge_repos", "others keep theirs");
}

/// D m/99508: `unprefixed` is only a shared contract's, and only Manage's: anywhere else it is refused by name.
#[test]
fn unprefixed_is_refused_off_a_shared_contract_and_off_manage() {
    let own = wire::ServiceOptions { unprefixed: true, ..herald() };
    let refused = services_of(&services(&[("Herald", Some(&own))])).expect_err("refused");
    assert!(refused.contains(&DescriptorRefusal::UnprefixedNotShared("herald.v2.Herald".into())), "{refused:?}");
    let forge_unprefixed = wire::ServiceOptions { unprefixed: true, ..forge() };
    let refused = services_of(&services(&[("Herald", Some(&herald())), ("Discovery", Some(&forge_unprefixed))]))
        .expect_err("refused");
    let reserved = DescriptorRefusal::UnprefixedReserved("herald.v2.Discovery".into());
    assert!(refused.contains(&reserved), "{refused:?}");
    assert!(
        reserved.to_string().starts_with("herald.v2.Discovery: unprefixed-reserved: only anemnez.service.v1.Manage")
    );
}

/// M m/99509: a product method by a shared verb's name is refused flattened-name-twice, the refusal naming Manage's
/// and the fix (rename the product's own).
#[test]
fn a_product_method_by_a_shared_verbs_name_is_refused_naming_manage() {
    let twice = DescriptorRefusal::FlattenedNameTwice(
        "metrics".into(),
        "/anemnez.service.v1.Manage/Metrics".into(),
        "/herald.v2.Herald/Metrics".into(),
    );
    assert_eq!(
        twice.to_string(),
        "/herald.v2.Herald/Metrics: flattened-name-twice: the tool metrics is the SDK's Manage's, a shared verb every \
         product serves under that name; rename this method"
    );
}

/// D's must only-manage-takes-config-set (m/104744), at build: a product serving its configuration that has a
/// `ConfigSet` of its own is refused, and the same method on a product serving none is its own tool as before.
#[test]
fn a_products_own_config_set_is_refused_where_config_is_served() {
    let check = |config_served: bool| {
        let own = wire::ServiceOptions { config_served, ..herald() };
        check_descriptor(&super::tests::served_set(vec![(
            "Herald",
            Some(&own),
            vec![agent_method("ConfigSet", "Own.")],
        )]))
    };
    assert_eq!(
        check(true).expect_err("the name is the SDK's"),
        [DescriptorRefusal::FlattenedNameTwice(
            "config_set".into(),
            "/anemnez.extension.v1.Config/Set".into(),
            "/herald.v2.Herald/ConfigSet".into()
        )]
    );
    assert!(check(false).is_ok(), "a product serving no configuration keeps its own");
}

/// A forge method `Gc` stated by `flags`, beside herald's own `Land` (whose service states `own`), read through the
/// kernel's real path: what check_descriptor admits, and the tools flatten_served lists from it.
fn listed_with(
    flags: &[&str],
    own: &wire::ServiceOptions,
) -> Result<(Vec<String>, Vec<String>), Vec<DescriptorRefusal>> {
    let stated = wire::MethodOptions {
        description: "Collect a store's garbage.".into(),
        stated_by: flags.iter().map(|f| (*f).to_owned()).collect(),
        ..super::tests::good()
    };
    let gc = super::tests::method("Gc", ".herald.v2.LandRequest", ".herald.v2.LandReply", Some(&stated));
    let fds = super::tests::served_set(vec![
        ("Herald", Some(own), vec![agent_method("Land", "Land a train.")]),
        ("Discovery", Some(&forge()), vec![gc]),
    ]);
    let methods = check_descriptor(&fds)?;
    let served = services_of(&fds).expect("served");
    let tools =
        crate::mcp::flatten_served(&served, &methods, &crate::describe::Registry::Undeclared).expect("flattens");
    Ok((methods.into_iter().map(|m| m.path).collect(), tools.into_iter().map(|t| t.name).collect()))
}

/// D m/104471, m/104533 [a-method-is-listed-only-where-its-flags-are-stated]: a method stated by a flag the product's own
/// service doesn't state is checked but never offered, on no face: not among the methods, not among the tools. SEEN RED
/// with stated_by unread (forge_gc listed).
#[test]
fn a_method_stated_by_an_unstated_flag_is_not_listed() {
    for own in [herald(), wire::ServiceOptions { resources_served: true, ..herald() }] {
        let (methods, tools) = listed_with(&["resources_served", "jobs_served"], &own).expect("admitted");
        assert_eq!(methods, ["/herald.v2.Herald/Land"], "{own:?}");
        assert!(!tools.iter().any(|t| t == "forge_gc") && tools.iter().any(|t| t == "land"), "{tools:?}");
    }
}

/// The same method, once the product's own service states every flag it names, is listed and flattened as any other.
/// SEEN RED with a stated flag read as unstated (ServiceOptions::states answering false).
#[test]
fn a_method_whose_flags_are_all_stated_is_listed() {
    let own = wire::ServiceOptions { resources_served: true, jobs_served: true, ..herald() };
    let (methods, tools) = listed_with(&["resources_served", "jobs_served"], &own).expect("admitted");
    assert_eq!(methods, ["/herald.v2.Herald/Land", "/herald.v2.Discovery/Gc"]);
    assert!(tools.iter().any(|t| t == "forge_gc"), "{tools:?}");
    for flag in crate::options::STATED_BY_FLAGS {
        let own = wire::ServiceOptions {
            config_served: flag == "config_served",
            jobs_served: flag == "jobs_served",
            logs_served: flag == "logs_served",
            resources_served: flag == "resources_served",
            ..herald()
        };
        let (methods, _) = listed_with(&[flag], &own).expect("admitted");
        assert!(methods.iter().any(|m| m == "/herald.v2.Discovery/Gc"), "{flag} stated: {methods:?}");
    }
}

/// rule 15: a flag name no own service states is refused at the check by name, the method and the name said with the
/// flags there are, never read as a flag nobody states (which would hide the method everywhere). SEEN RED with the
/// name unchecked (admitted, and listed nowhere).
#[test]
fn an_unknown_stated_by_flag_is_refused_by_name() {
    let refused = listed_with(&["resource_served"], &herald()).expect_err("refused");
    assert_eq!(
        refused,
        vec![DescriptorRefusal::StatedByUnknown("/herald.v2.Discovery/Gc".into(), "resource_served".into())]
    );
    assert_eq!(refused[0].name(), "stated-by-unknown");
    let said = refused[0].to_string();
    assert!(said.starts_with("/herald.v2.Discovery/Gc: stated-by-unknown: \"resource_served\" "), "{said}");
    assert!(said.contains("config_served, jobs_served, logs_served, resources_served"), "{said}");
}

/// A descriptor stating no `stated_by` lists as before: the shared method offered wherever declared, whatever the own
/// service states. SEEN RED with an empty stated_by read as unstated (nothing shared listed).
#[test]
fn a_descriptor_without_stated_by_lists_as_before() {
    for own in [herald(), wire::ServiceOptions { jobs_served: true, ..herald() }] {
        let (methods, tools) = listed_with(&[], &own).expect("admitted");
        assert_eq!(methods, ["/herald.v2.Herald/Land", "/herald.v2.Discovery/Gc"], "{own:?}");
        assert!(tools.iter().any(|t| t == "forge_gc") && tools.iter().any(|t| t == "land"), "{tools:?}");
    }
}

/// D m/105168 and m/105227, claim `one-orient`: a product carrying Manage's orient beside its own offers its own alone, in
/// either order, under either name, and the tool `orient` is free for it; Manage's is withheld. With none of its own,
/// Manage's is its orient; two of its own are refused still, and one of its own left unmarked is refused with the fix.
/// SEEN RED on main (`orient-twice`, and `flattened-name-twice` for the two named Orient).
#[test]
fn a_products_own_orient_is_the_one_offered_in_either_order() {
    use prost::Message as _;
    use prost_types::{FileDescriptorProto, ServiceDescriptorProto};
    let method = |name: &str, orient: bool| {
        let bound = Some(wire::Result { shape: Some(wire::Shape::Bound(1)) });
        let options = wire::MethodOptions { orient, effect: 1, result: bound, ..super::tests::good() };
        super::tests::method(name, ".herald.v2.OrientRequest", ".herald.v2.LandReply", Some(&options))
    };
    let manages = {
        let options = super::tests::ld(SERVICE_OPTIONS_FIELD, &manage().encode_to_vec());
        let mut service = ServiceDescriptorProto { name: Some("Manage".into()), ..Default::default() }.encode_to_vec();
        service.extend(super::tests::ld(2, &method("Orient", true)));
        service.extend(super::tests::ld(3, &options));
        let mut file = FileDescriptorProto {
            name: Some("anemnez/service/v1/manage.proto".into()),
            package: Some("anemnez.service.v1".into()),
            ..Default::default()
        }
        .encode_to_vec();
        file.extend(super::tests::ld(6, &service));
        super::tests::ld(1, &file)
    };
    // The product with `own`'s methods (a name, and whether it is marked), read with Manage named after and before it.
    let both = |own: &[(&str, bool)]| {
        let methods = own.iter().map(|(name, marked)| method(name, *marked)).collect();
        let mine = super::tests::served_set(vec![("Herald", Some(&herald()), methods)]);
        [[mine.clone(), manages.clone()].concat(), [manages.clone(), mine].concat()]
            .map(|set| crate::descriptor::check_offered(&set))
    };
    let theirs = "/anemnez.service.v1.Manage/Orient";
    for name in ["Orient", "Now"] {
        for offered in both(&[(name, true)]) {
            let offered = offered.unwrap_or_else(|refused| panic!("{name}: {refused:?}"));
            let paths: Vec<&str> = offered.methods.iter().map(|m| m.path.as_str()).collect();
            assert_eq!(paths, [format!("/herald.v2.Herald/{name}")]);
            let withheld: Vec<(&str, &str)> = offered.withheld.iter().map(|w| (w.path.as_str(), w.flag)).collect();
            assert_eq!(withheld, [(theirs, crate::options::ORIENT_YIELDS)]);
        }
    }
    for offered in both(&[("Status", false)]) {
        let offered = offered.expect("Manage's is its orient");
        assert!(offered.methods.iter().any(|m| m.path == theirs && m.options.orient));
        assert!(offered.withheld.is_empty());
    }
    let mine = || "/herald.v2.Herald/Orient".to_owned();
    for twice in both(&[("Orient", true), ("Now", true)]) {
        let named = DescriptorRefusal::OrientTwice(mine(), "/herald.v2.Herald/Now".into());
        assert_eq!(twice.expect_err("two of its own"), [named]);
    }
    for unmarked in both(&[("Orient", false)]) {
        let said: Vec<String> = unmarked.expect_err("unmarked").iter().map(ToString::to_string).collect();
        let [said] = said.as_slice() else { panic!("{said:?}") };
        assert!(said.starts_with("/herald.v2.Herald/Orient: flattened-name-twice: "), "{said}");
        assert!(said.contains("mark this method `orient`"), "its fix: {said}");
    }
}
