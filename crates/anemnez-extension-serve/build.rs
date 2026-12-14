//! Compiles the contract's protos, written out by the kernel crate this build depends on. Every generated enum, a proto
//! enum's and a oneof's alike, is `#[non_exhaustive]`: a new value or arm is then a minor's addition a matcher already
//! answers with its `_` arm, never a break in a caret's patch (E m/93360).
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::path::PathBuf::from(std::env::var("OUT_DIR")?).join("proto");
    anemnez_extension::protos::write_all(&root)?;
    let files: Vec<_> = anemnez_extension::protos::FILES.iter().map(|(path, _)| root.join(path)).collect();
    let descriptor = std::path::PathBuf::from(std::env::var("OUT_DIR")?).join("contract_descriptor.bin");
    tonic_build::configure()
        .enum_attribute(".", "#[non_exhaustive]")
        .file_descriptor_set_path(descriptor)
        .compile_protos(&files, &[root])?;
    Ok(())
}
