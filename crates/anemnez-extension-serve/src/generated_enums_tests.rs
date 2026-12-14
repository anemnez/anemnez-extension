//! Every enum the contract's build generates, a proto enum's and a oneof's alike, is `#[non_exhaustive]` (E m/93360,
//! a-generated-variant-is-a-variant): a new value or arm is a minor's addition a matcher outside this crate answers with
//! its `_` arm. A match inside this crate can't see the attribute, so the row reads the source the build generated.

/// The generated source, as `include_proto!` compiles it.
const GENERATED: &str = include_str!(concat!(env!("OUT_DIR"), "/anemnez.extension.v1.rs"));

/// Each `pub enum` in `source`, with whether its attribute lines above it carry `#[non_exhaustive]`.
fn enums(source: &str) -> Vec<(&str, bool)> {
    let lines: Vec<&str> = source.lines().map(str::trim).collect();
    let mut found = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let Some(rest) = line.strip_prefix("pub enum ") else { continue };
        let name = rest.split([' ', '{', '<']).next().unwrap_or(rest);
        let attributes = lines[..at].iter().rev().take_while(|l| l.starts_with("#[") || l.starts_with("///"));
        found.push((name, attributes.into_iter().any(|l| *l == "#[non_exhaustive]")));
    }
    found
}

/// Red with the build's `enum_attribute` removed: every enum, Backup and the Teaching outcome oneof among them, then
/// reads as exhaustive.
#[test]
fn generated_enums_are_all_non_exhaustive() {
    let found = enums(GENERATED);
    for named in ["Backup", "Outcome", "Answer"] {
        assert!(found.iter().any(|(name, _)| *name == named), "{named} is generated: {found:?}");
    }
    let exhaustive: Vec<&str> = found.iter().filter(|(_, marked)| !marked).map(|(name, _)| *name).collect();
    assert!(exhaustive.is_empty(), "generated enums without #[non_exhaustive]: {exhaustive:?}");
}
