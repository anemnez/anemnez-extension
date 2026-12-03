//! A manifest's egress entry (contract 27; anemnez-product-archetype EXTENSION_FORM §2; D m/63917, m/65073): one host
//! and port a product dials outward, and why. A signed declaration the shared egress client enforces, never a sandbox.
//!
//! Its one home (rule 2; H m/66431): anemnez-service re-exports it as `product::Egress`, and anemnez-connector-host's
//! client takes it, so the entry's shape and its check are written once. A manifest's own rules (contract 27's
//! number, one host:port declared twice) stay with the manifest in anemnez-service.

use serde::{Deserialize, Serialize};

/// An egress entry that isn't one: a host that isn't an exact lowercase DNS name, port 0, or no reason given.
pub const EGRESS_MALFORMED: &str = "egress-malformed";

/// The most characters an egress entry's `why` may hold: it is drawn on Iris's consent card (M's nit m/65213).
pub const EGRESS_WHY_MAX: usize = 120;

/// The port an egress entry names when it names none: HTTPS.
pub const EGRESS_PORT: u16 = 443;

/// One host a product dials outward (contract 27, D m/65073): an exact lowercase DNS name (no scheme, path, port,
/// wildcard or IP literal), its port, and why, shown wherever egress is listed. A subdomain form, if ever needed, is a
/// key of its own under its own contract, never a wildcard inside `host`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Egress {
    /// The exact DNS name dialled, lowercase: `api.github.com`.
    pub host: String,
    /// Its port: [`EGRESS_PORT`] when the manifest names none.
    #[serde(default = "egress_port")]
    pub port: u16,
    /// Why the product dials it, one line of plain text (no control character).
    pub why: String,
}

fn egress_port() -> u16 {
    EGRESS_PORT
}

impl Egress {
    /// `host` on [`EGRESS_PORT`], for `why`.
    #[must_use]
    pub fn new(host: &str, why: &str) -> Self {
        Self { host: host.to_owned(), port: EGRESS_PORT, why: why.to_owned() }
    }

    /// The same, on `port`.
    #[must_use]
    pub fn on_port(mut self, port: u16) -> Self {
        self.port = port;
        self
    }

    /// Whether it is one: `host` an exact lowercase DNS name of two labels or more, each `[a-z0-9-]` of 1 to 63 not
    /// starting or ending with `-`, at most 253 in all, its last label not all digits (no IP literal); `port` past 0;
    /// `why` one non-empty line with no control character, at most [`EGRESS_WHY_MAX`] characters.
    ///
    /// # Errors
    /// [`EGRESS_MALFORMED`], saying which.
    pub fn check(&self) -> Result<(), String> {
        let host = &self.host;
        let labels: Vec<&str> = host.split('.').collect();
        let label_ok = |l: &&str| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        };
        let ip_like = labels.last().is_some_and(|l| l.chars().all(|c| c.is_ascii_digit()));
        if host.len() > 253 || labels.len() < 2 || !labels.iter().all(label_ok) || ip_like {
            return Err(format!(
                "{EGRESS_MALFORMED}: {host:?} isn't an exact lowercase DNS name (no scheme, path, port, wildcard or IP)"
            ));
        }
        if self.port == 0 {
            return Err(format!("{EGRESS_MALFORMED}: {host}'s port is 0"));
        }
        // No control character at all (C0, DEL, C1): `why` is drawn on Iris's consent card (D's nit m/65176).
        if self.why.trim().is_empty() || self.why.chars().any(char::is_control) {
            return Err(format!("{EGRESS_MALFORMED}: {host}:{} needs a why, one line of plain text", self.port));
        }
        if self.why.chars().count() > EGRESS_WHY_MAX {
            return Err(format!("{EGRESS_MALFORMED}: {host}:{}'s why is past {EGRESS_WHY_MAX} characters", self.port));
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "egress_tests.rs"]
mod tests;
