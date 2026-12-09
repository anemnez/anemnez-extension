//! The contract's rows: chat.v1 compiles beside extension.v1's options, and every method passes check_descriptor as a
//! product serves it, beside a product's own service (chat.v1 is shared, so alone it would be own-missing). The
//! descriptor set is protoc's own, built in a temp directory from the text a consumer gets.

use std::process::Command;

use anemnez_extension::descriptor::check_descriptor;

/// The least a product serving chat.v1 says of itself: its own contract, scope and guidance, which the shared one
/// takes from it.
const OWN: &str = r#"syntax = "proto3";
package chat.fixture.v1;
import "anemnez/extension/v1/options.proto";
service Fixture {
  option (anemnez.extension.v1.anemnez_service) = {
    contract: "chat-fixture" version: "0.1.0" cursor_scope: INSTANCE guidance: "A product serving chat.v1."
  };
}
"#;

/// chat.v1's FileDescriptorSet as a product serves it, imports included, as protoc builds it from what `write_files`
/// writes.
fn descriptor_set() -> Vec<u8> {
    let dir = tempfile::tempdir().expect("a temp dir");
    let root = dir.path().join("proto");
    anemnez_extension::protos::write_files(&root, &super::protos::FILES).expect("chat's protos written");
    anemnez_extension::protos::write_all(&root).expect("extension's protos written");
    let own = root.join("chat/fixture/v1/fixture.proto");
    std::fs::create_dir_all(own.parent().expect("a parent")).expect("its dir");
    std::fs::write(&own, OWN).expect("the product's own proto");
    let out = dir.path().join("chat.fds");
    let protoc = std::env::var_os("PROTOC").unwrap_or_else(|| "protoc".into());
    let mut command = Command::new(protoc);
    command
        .arg(format!("-I{}", root.display()))
        .arg("--include_imports")
        .arg(format!("--descriptor_set_out={}", out.display()))
        .arg(&own);
    for (path, _) in super::protos::FILES {
        command.arg(root.join(path));
    }
    let ran = command.output().expect("protoc runs");
    assert!(ran.status.success(), "protoc: {}", String::from_utf8_lossy(&ran.stderr));
    std::fs::read(&out).expect("the descriptor set")
}

#[test]
fn every_chat_method_passes_the_extension_contracts_descriptor_check() {
    let methods = match check_descriptor(&descriptor_set()) {
        Ok(methods) => methods,
        Err(refusals) => panic!("chat.v1 refused: {refusals:#?}"),
    };
    let mut paths: Vec<&str> = methods.iter().map(|m| m.path.as_str()).collect();
    paths.sort_unstable();
    assert_eq!(
        paths,
        [
            "/anemnez.chat.v1.Chat/ChannelInbox",
            "/anemnez.chat.v1.Chat/Channels",
            "/anemnez.chat.v1.Chat/Edit",
            "/anemnez.chat.v1.Chat/Inbox",
            "/anemnez.chat.v1.Chat/Me",
            "/anemnez.chat.v1.Chat/Outcome",
            "/anemnez.chat.v1.Chat/Send",
        ],
        "every Chat method is offered"
    );
}

#[test]
fn every_chat_proto_is_written_where_its_import_names_it() {
    let dir = tempfile::tempdir().expect("a temp dir");
    anemnez_extension::protos::write_files(dir.path(), &super::protos::FILES).expect("written");
    for (path, text) in super::protos::FILES {
        assert_eq!(std::fs::read_to_string(dir.path().join(path)).expect("read"), text, "{path}");
    }
}
