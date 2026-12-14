//! With `stubs`, compiles chat.v1 with tonic (server and client) beside extension.v1's options.proto, and keeps protoc's
//! FileDescriptorSet for the serving product's Describe. Without it, nothing: the protos are text. Every generated enum,
//! a proto enum's and a oneof's alike, is `#[non_exhaustive]`, as extension.v1's are (E m/93360).
fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=proto");
    #[cfg(feature = "stubs")]
    stubs()?;
    Ok(())
}

#[cfg(feature = "stubs")]
fn stubs() -> Result<(), Box<dyn std::error::Error>> {
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR")?);
    let contract = out.join("proto");
    anemnez_extension::protos::write_all(&contract)?;
    let own = std::path::PathBuf::from("proto");
    tonic_build::configure()
        .enum_attribute(".", "#[non_exhaustive]")
        .file_descriptor_set_path(out.join("chat.fds"))
        .compile_protos(&[own.join("anemnez/chat/v1/chat.proto")], &[own, contract])?;
    Ok(())
}
