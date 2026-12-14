//! The contract's rows: forge.v1 compiles beside extension.v1's options, and every method passes check_descriptor, so
//! a method with no effect (or an unbounded collection) is red here before any product serves it (M, on m/69554). The
//! descriptor set is protoc's own, built in a temp directory from the text a consumer gets.

use std::process::Command;

use anemnez_extension::descriptor::check_descriptor;

/// forge.v1's FileDescriptorSet, imports included, as protoc builds it from what `write_files` writes.
fn descriptor_set() -> Vec<u8> {
    descriptor_set_with(&[])
}

/// As [`descriptor_set`], with a product's own protos (`(path, text)`) compiled beside forge.v1's.
fn descriptor_set_with(own: &[(&str, &str)]) -> Vec<u8> {
    let dir = tempfile::tempdir().expect("a temp dir");
    let root = dir.path().join("proto");
    anemnez_extension::protos::write_files(&root, &super::protos::FILES).expect("forge's protos written");
    anemnez_extension::protos::write_all(&root).expect("extension's protos written");
    let out = dir.path().join("forge.fds");
    let protoc = std::env::var_os("PROTOC").unwrap_or_else(|| "protoc".into());
    let mut command = Command::new(protoc);
    command
        .arg(format!("-I{}", root.display()))
        .arg("--include_imports")
        .arg(format!("--descriptor_set_out={}", out.display()));
    for (path, text) in own {
        let at = root.join(path);
        std::fs::create_dir_all(at.parent().expect("a parent")).expect("its directory");
        std::fs::write(&at, text).expect("the product's own proto");
        command.arg(at);
    }
    for (path, _) in super::protos::FILES {
        command.arg(root.join(path));
    }
    let ran = command.output().expect("protoc runs");
    assert!(ran.status.success(), "protoc: {}", String::from_utf8_lossy(&ran.stderr));
    std::fs::read(&out).expect("the descriptor set")
}

/// A product's own contract, served beside forge.v1 as github-extension serves it (S m/80443).
const OWN: &str = r#"syntax = "proto3";
package tested.v1;
import "anemnez/extension/v1/options.proto";
service Tested {
  option (anemnez.extension.v1.anemnez_service) = {
    contract: "tested" version: "1.0.0" cursor_scope: INSTANCE guidance: "A product serving forge.v1 beside its own."
  };
  rpc Ping(PingRequest) returns (PingReply) {
    option (anemnez.extension.v1.anemnez_method) = {
      description: "Answers."
      result: { bound: 1 }
      effect: READ presence: FULL permission: ALLOW callers: AGENT
    };
  }
}
message PingRequest {}
message PingReply {}
"#;

/// CONTRACT.md one-describe-serves-several-contracts: forge.v1 is shared in its own proto, so a product serves it beside
/// its own contract with nothing set by hand, and every method of both is offered (S m/80443: own-twice before).
#[test]
fn every_forge_method_passes_the_extension_contracts_descriptor_check() {
    let methods = match check_descriptor(&descriptor_set_with(&[("tested/v1/tested.proto", OWN)])) {
        Ok(methods) => methods,
        Err(refusals) => panic!("forge.v1 beside a product's own refused: {refusals:#?}"),
    };
    let mut paths: Vec<&str> = methods.iter().map(|m| m.path.as_str()).collect();
    paths.sort_unstable();
    assert_eq!(
        paths,
        [
            "/anemnez.forge.v1.Discovery/Accounts",
            "/anemnez.forge.v1.Discovery/Orgs",
            "/anemnez.forge.v1.Discovery/Repo",
            "/anemnez.forge.v1.Discovery/Repos",
            "/anemnez.forge.v1.PullRequests/Comment",
            "/anemnez.forge.v1.PullRequests/Comments",
            "/anemnez.forge.v1.PullRequests/Get",
            "/anemnez.forge.v1.PullRequests/List",
            "/anemnez.forge.v1.PullRequests/Open",
            "/anemnez.forge.v1.PullRequests/RequestReview",
            "/anemnez.forge.v1.PullRequests/Update",
            "/tested.v1.Tested/Ping",
        ],
        "every Discovery and PullRequests method is offered, beside the product's own"
    );
}

/// forge.v1 alone is no product: with no own service beside it, it's refused as own-missing, never served as one.
#[test]
fn forge_alone_is_refused_as_no_products_own() {
    let refusals = check_descriptor(&descriptor_set()).expect_err("refused alone");
    assert!(format!("{refusals:?}").contains("OwnMissing"), "{refusals:#?}");
}

#[test]
fn every_proto_is_written_where_its_import_names_it() {
    let dir = tempfile::tempdir().expect("a temp dir");
    anemnez_extension::protos::write_files(dir.path(), &super::protos::FILES).expect("written");
    for (path, text) in super::protos::FILES {
        assert_eq!(std::fs::read_to_string(dir.path().join(path)).expect("read"), text, "{path}");
    }
}

/// FORGE.md a-forge-write-is-settled-by-its-call: Open and Comment are the same call by their `call` id, so an answer lost
/// on the way is read back by it rather than sent blind; every PullRequests write changes the forge (ACT) and asks
/// (ASK), and every read is READ and ALLOW.
#[test]
fn a_forge_write_is_settled_by_its_call() {
    use anemnez_extension::options::{Effect, Permission, Repeat};
    let methods = check_descriptor(&descriptor_set_with(&[("tested/v1/tested.proto", OWN)])).expect("served");
    let of = |op: &str| {
        methods
            .iter()
            .find(|m| m.path == format!("/anemnez.forge.v1.PullRequests/{op}"))
            .unwrap_or_else(|| panic!("{op} is offered"))
    };
    for op in ["Open", "Comment"] {
        assert!(
            matches!(&of(op).options.repeat, Repeat::SameBy { field, .. } if field == "call"),
            "{op} is the same call by its call id: {:?}",
            of(op).options.repeat
        );
    }
    for op in ["Open", "Update", "Comment", "RequestReview"] {
        assert_eq!((of(op).options.effect, of(op).options.permission), (Effect::Act, Permission::Ask), "{op}");
    }
    for op in ["Get", "List", "Comments"] {
        assert_eq!((of(op).options.effect, of(op).options.permission), (Effect::Read, Permission::Allow), "{op}");
        assert_eq!(of(op).options.repeat, Repeat::None, "{op}");
    }
}

/// S m/88815 (ergon:M/forge-open-reply-said, settled shape 4): OpenReply says each field of `opened` it couldn't fill
/// by PullField, which names PullRequest's fields one for one, by name and number, read from the descriptor protoc
/// builds; and `unfilled` holds at most one per field. Red with a field added to PullRequest and not to PullField, and
/// with the cap anything but PullRequest's field count.
#[test]
fn an_open_reply_names_what_it_couldnt_fill_by_pull_requests_own_fields() {
    use prost::Message as _;
    let set = prost_types::FileDescriptorSet::decode(descriptor_set().as_slice()).expect("protoc's set");
    let file = set.file.iter().find(|f| f.package() == "anemnez.forge.v1" && f.name().ends_with("pull_requests.proto"));
    let file = file.expect("pull_requests.proto");
    let message = |name: &str| file.message_type.iter().find(|m| m.name() == name).expect(name);
    let fields: Vec<(String, i32)> = message("PullRequest")
        .field
        .iter()
        .map(|f| (format!("PULL_FIELD_{}", f.name().to_uppercase()), f.number()))
        .collect();
    let named = file.enum_type.iter().find(|e| e.name() == "PullField").expect("PullField");
    let said: Vec<(String, i32)> =
        named.value.iter().filter(|v| v.number() != 0).map(|v| (v.name().to_owned(), v.number())).collect();
    assert_eq!(said, fields, "PullField names PullRequest's fields, one for one");
    let capped = anemnez_extension::at_most::capped_fields(&descriptor_set()).expect("every cap reads");
    let cap = u32::try_from(fields.len()).expect("small");
    let said = anemnez_extension::at_most::of(&capped, ".anemnez.forge.v1.OpenReply");
    assert_eq!(said, [("unfilled".to_owned(), cap)], "at most one per field of PullRequest");
}

/// F m/95295 (ergon:S/gh-writes-onto-call-host): UpdateRequest carries the caller's call id as Open and Comment do,
/// optional while callers move (readers first: an old server ignores it, and a change without one is settled by value).
/// It declares no repeat yet: same_by would make two changes without a call id the same call. Red without the field,
/// or with it required.
#[test]
fn an_update_carries_an_optional_call_id_and_no_repeat_yet() {
    use anemnez_extension::options::Repeat;
    use prost::Message as _;
    let set = prost_types::FileDescriptorSet::decode(descriptor_set().as_slice()).expect("protoc's set");
    let file = set.file.iter().find(|f| f.package() == "anemnez.forge.v1" && f.name().ends_with("pull_requests.proto"));
    let update = file.expect("pull_requests.proto").message_type.iter().find(|m| m.name() == "UpdateRequest");
    let call = update.expect("UpdateRequest").field.iter().find(|f| f.name() == "call").expect("a call field");
    assert_eq!((call.number(), call.proto3_optional()), (9, true), "call = 9, optional");
    let methods = check_descriptor(&descriptor_set_with(&[("tested/v1/tested.proto", OWN)])).expect("served");
    let update = methods.iter().find(|m| m.path == "/anemnez.forge.v1.PullRequests/Update").expect("Update");
    assert_eq!(update.options.repeat, Repeat::None, "no same_by while a call id may be absent");
}
