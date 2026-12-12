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

/// The `stubs` feature's stubs are chat.v1 whole (M m/83792): its descriptor set names the Chat service and every
/// method the proto declares, the server and client are there to serve and call, and a message round-trips. Red with a
/// method missing from the stubs.
#[test]
fn the_stubs_are_chat_v1_whole() {
    use prost::Message;

    let set = prost_types::FileDescriptorSet::decode(crate::pb::FILE_DESCRIPTOR_SET).expect("protoc's set");
    let chat = set.file.iter().find(|f| f.package() == "anemnez.chat.v1").expect("chat.v1 in its own set");
    let service = chat.service.iter().find(|s| s.name() == "Chat").expect("the Chat service");
    let methods: Vec<&str> = service.method.iter().map(|m| m.name()).collect();
    let declared: Vec<&str> = super::protos::CHAT
        .lines()
        .filter_map(|line| line.trim().strip_prefix("rpc "))
        .filter_map(|rest| rest.split('(').next())
        .collect();
    assert_eq!(methods, declared, "every rpc the proto declares");
    let _serve = crate::pb::chat_server::ChatServer::<Never>::new;
    let _call = crate::pb::chat_client::ChatClient::<tonic::transport::Channel>::new;
    let me = crate::pb::MeRequest::default();
    assert_eq!(crate::pb::MeRequest::decode(me.encode_to_vec().as_slice()).expect("decoded"), me);
}

/// A refusal names the parts that stood, in part order, and survives the wire; a Refused an older server wrote, with
/// no landed, reads as nothing landed (M m/86235). Red with Refused carrying no landed.
#[test]
fn a_refusal_names_what_stood() {
    use prost::Message;

    let landed = vec![crate::pb::Landed { part: 0, message: "chat:m0".into() }];
    let refused = crate::pb::Refused { unmet: vec![crate::pb::Unmet::default()], landed: landed.clone() };
    let read = crate::pb::Refused::decode(refused.encode_to_vec().as_slice()).expect("decoded");
    assert_eq!(read.landed, landed, "the parts that stood, read back");
    let older = crate::pb::Refused { unmet: vec![crate::pb::Unmet::default()], ..Default::default() };
    let read = crate::pb::Refused::decode(older.encode_to_vec().as_slice()).expect("decoded");
    assert!(read.landed.is_empty(), "no landed written: nothing landed");
}

/// A server type for the row's name only: it is never built.
enum Never {}

#[tonic::async_trait]
impl crate::pb::chat_server::Chat for Never {
    async fn me(
        &self,
        _: tonic::Request<crate::pb::MeRequest>,
    ) -> Result<tonic::Response<crate::pb::MeReply>, tonic::Status> {
        match *self {}
    }
    async fn channels(
        &self,
        _: tonic::Request<crate::pb::ChannelsRequest>,
    ) -> Result<tonic::Response<crate::pb::ChannelsReply>, tonic::Status> {
        match *self {}
    }
    async fn send(
        &self,
        _: tonic::Request<crate::pb::SendRequest>,
    ) -> Result<tonic::Response<crate::pb::SendReply>, tonic::Status> {
        match *self {}
    }
    async fn edit(
        &self,
        _: tonic::Request<crate::pb::EditRequest>,
    ) -> Result<tonic::Response<crate::pb::EditReply>, tonic::Status> {
        match *self {}
    }
    async fn outcome(
        &self,
        _: tonic::Request<crate::pb::OutcomeRequest>,
    ) -> Result<tonic::Response<crate::pb::OutcomeReply>, tonic::Status> {
        match *self {}
    }
    async fn inbox(
        &self,
        _: tonic::Request<crate::pb::InboxRequest>,
    ) -> Result<tonic::Response<crate::pb::InboxReply>, tonic::Status> {
        match *self {}
    }
    async fn channel_inbox(
        &self,
        _: tonic::Request<crate::pb::ChannelInboxRequest>,
    ) -> Result<tonic::Response<crate::pb::InboxReply>, tonic::Status> {
        match *self {}
    }
}
