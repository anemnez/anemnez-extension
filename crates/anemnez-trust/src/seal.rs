//! The seal's decision, its one home (rule 2; D m/105233, `the-seal-is-decided-once`): the `codesign` command that says
//! whether a file meets a requirement, the house team's one, and the refusal's name. Pure: it builds the command and
//! never runs it, so each caller runs it within its own bound (anemnez-xtask through its `Children`, anemnez-released
//! through anemnez-proc), and a bound that passes is a refusal like any other, never a pass.

use std::path::Path;
use std::process::Command;

/// The refusal of a file the house team didn't seal.
pub const SEAL_NOT_THE_TEAM: &str = "seal-not-the-team";

/// macOS's own, by its path, so a `codesign` earlier on a caller's PATH never judges a seal.
pub const CODESIGN: &str = "/usr/bin/codesign";

/// The `codesign --verify` that `at` meets `requirement`, strictly (a bundle's nested code and resources too). It
/// succeeds only where it does: a failure, a spawn refused and no answer within the caller's bound are all a no.
#[must_use]
pub fn command(at: &Path, requirement: &str) -> Command {
    let mut verify = Command::new(CODESIGN);
    verify.args(["--verify", "--strict", &format!("-R={requirement}")]).arg(at);
    verify
}

/// The [`command`] that `at` is sealed as `identifier` by the house team (D m/29651): never a member's CN, never
/// "signed by anyone". Whatever keeps it from succeeding is said with [`not_the_team`].
///
/// # Errors
/// [`IDENTIFIER_NOT_PLAIN`](crate::IDENTIFIER_NOT_PLAIN), naming an identifier that isn't plain, never spliced in.
pub fn team(at: &Path, identifier: &str) -> Result<Command, String> {
    Ok(command(at, &crate::app_requirement(identifier, crate::ANEMNEZ_TEAM)?))
}

/// The refusal of `at`, for `why`: what codesign answered, or that it didn't.
#[must_use]
pub fn not_the_team(at: &Path, identifier: &str, why: &str) -> String {
    format!("{SEAL_NOT_THE_TEAM}: {} isn't sealed by the house team as {identifier}: {why}", at.display())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{CODESIGN, not_the_team, team};

    /// The command is strict, asks for the house team's requirement of that identifier, and is macOS's own codesign; an
    /// identifier that could widen the requirement builds none.
    #[test]
    fn the_seal_check_is_strict_and_asks_for_the_house_team() {
        let verify = team(Path::new("/tmp/irisd"), "ai.anemnez.iris").expect("plain");
        let args: Vec<_> = verify.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        let requirement = crate::app_requirement("ai.anemnez.iris", crate::ANEMNEZ_TEAM).expect("plain");
        assert_eq!(verify.get_program(), CODESIGN);
        assert_eq!(args, ["--verify", "--strict", &format!("-R={requirement}"), "/tmp/irisd"]);
        let widened = team(Path::new("/tmp/irisd"), r#"x" or anchor apple"#);
        assert!(widened.is_err_and(|why| why.starts_with(crate::IDENTIFIER_NOT_PLAIN)));
        let refused = not_the_team(Path::new("/tmp/irisd"), "ai.anemnez.iris", "no answer within 60s");
        assert_eq!(
            refused,
            "seal-not-the-team: /tmp/irisd isn't sealed by the house team as ai.anemnez.iris: no answer within 60s"
        );
    }

    /// D m/29651, read by codesign itself: a real binary signed ad hoc as the very identifier (so only the team's clause
    /// can refuse it), and then one not signed at all, are both refused. SEEN RED with the requirement cut to the
    /// identifier.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_binary_the_house_team_didnt_seal_fails_the_command() {
        let copy = std::env::temp_dir().join(format!("anemnez-trust-seal-{}", std::process::id()));
        std::fs::copy("/usr/bin/true", &copy).expect("copied");
        // Bounded as each caller bounds it (rule 4): the child is waited for on its own thread.
        let ran = |mut command: std::process::Command| {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || tx.send(command.output()));
            let out = rx.recv_timeout(std::time::Duration::from_secs(60)).expect("codesign answers").expect("spawned");
            out.status.success()
        };
        let codesign = |args: &[&str]| {
            let mut command = std::process::Command::new(CODESIGN);
            command.args(args).arg(&copy);
            command
        };
        let adhoc = ran(codesign(&["--force", "--sign", "-", "--identifier", "ai.anemnez.probe"]));
        let itself = ran(super::command(&copy, r#"identifier "ai.anemnez.probe""#));
        let adhoc_passes = ran(team(&copy, "ai.anemnez.probe").expect("plain"));
        let stripped = ran(codesign(&["--remove-signature"]));
        let unsigned_passes = ran(team(&copy, "ai.anemnez.probe").expect("plain"));
        let _ = std::fs::remove_file(&copy);
        assert!(adhoc && itself, "signed ad hoc as that identifier");
        assert!(!adhoc_passes, "an ad hoc signature passed the team's seal");
        assert!(stripped && !unsigned_passes, "an unsigned binary passed the team's seal");
    }
}
