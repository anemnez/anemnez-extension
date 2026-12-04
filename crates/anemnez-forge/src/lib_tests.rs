//! The contract's rows: forge.v1 compiles beside extension.v1's options, and every method passes check_descriptor, so
//! a method with no effect (or an unbounded collection) is red here before any product serves it (M, on m/69554). The
//! descriptor set is protoc's own, built in a temp directory from the text a consumer gets.

use std::process::Command;

use anemnez_extension::descriptor::check_descriptor;

/// forge.v1's FileDescriptorSet, imports included, as protoc builds it from what `write_all` writes.
fn descriptor_set() -> Vec<u8> {
    let dir = tempfile::tempdir().expect("a temp dir");
    let root = dir.path().join("proto");
    super::protos::write_all(&root).expect("forge's protos written");
    anemnez_extension::protos::write_all(&root).expect("extension's protos written");
    let out = dir.path().join("forge.fds");
    let protoc = std::env::var_os("PROTOC").unwrap_or_else(|| "protoc".into());
    let mut command = Command::new(protoc);
    command
        .arg(format!("-I{}", root.display()))
        .arg("--include_imports")
        .arg(format!("--descriptor_set_out={}", out.display()));
    for (path, _) in super::protos::FILES {
        command.arg(root.join(path));
    }
    let ran = command.output().expect("protoc runs");
    assert!(ran.status.success(), "protoc: {}", String::from_utf8_lossy(&ran.stderr));
    std::fs::read(&out).expect("the descriptor set")
}

#[test]
fn every_forge_method_passes_the_extension_contracts_descriptor_check() {
    let methods = match check_descriptor(&descriptor_set()) {
        Ok(methods) => methods,
        Err(refusals) => panic!("forge.v1 refused: {refusals:#?}"),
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
        ],
        "every Discovery method is offered"
    );
}

#[test]
fn every_proto_is_written_where_its_import_names_it() {
    let dir = tempfile::tempdir().expect("a temp dir");
    super::protos::write_all(dir.path()).expect("written");
    for (path, text) in super::protos::FILES {
        assert_eq!(std::fs::read_to_string(dir.path().join(path)).expect("read"), text, "{path}");
    }
}
