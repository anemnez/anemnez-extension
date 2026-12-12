//! A manifest's egress entry (contract 27; anemnez-product-archetype EXTENSION_FORM §2; D m/63917, m/65073): one host
//! and port a product dials outward, and why. A signed declaration the shared egress client enforces, never a sandbox.
//!
//! Its one home (rule 2; H m/66431): anemnez-service re-exports it as `product::Egress`, and anemnez-connector-host's
//! client takes it, so the entry's shape and its check are written once. A manifest's own rules (contract 27's
//! number, one host:port declared twice) stay with the manifest in anemnez-service.
//!
//! An [`EgressClass`] (contract 28; D m/83283, m/83287; H m/83290) declares hosts the manifest can't name, since they
//! are chosen at run time: those a person grants (agora's remote MCP servers) or an operator configures (artichoke's
//! upstreams). The signed manifest says the class and why. The hosts stay out of it, kept in the product's own config
//! and served by the one egress client's list.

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
        check_host(host)?;
        if self.port == 0 {
            return Err(format!("{EGRESS_MALFORMED}: {host}'s port is 0"));
        }
        check_why(&format!("{host}:{}", self.port), &self.why)
    }
}

/// The one host a loopback entry names (D m/83287): the instance's own host, never an address, a private range or
/// another name.
pub const EGRESS_LOOPBACK_HOST: &str = "localhost";

impl Egress {
    /// Whether it is a loopback entry of an operator's config: [`EGRESS_LOOPBACK_HOST`] exactly, a port past 0, and
    /// `why` as any entry's. A loopback entry is dialled over plain http and is never a manifest's (D m/83287).
    ///
    /// # Errors
    /// [`EGRESS_MALFORMED`], saying which.
    pub fn check_loopback(&self) -> Result<(), String> {
        if self.host != EGRESS_LOOPBACK_HOST {
            return Err(format!(
                "{EGRESS_MALFORMED}: a loopback entry names {EGRESS_LOOPBACK_HOST} and its port, never another host"
            ));
        }
        if self.port == 0 {
            return Err(format!("{EGRESS_MALFORMED}: a loopback entry's port is 0"));
        }
        check_why(&format!("loopback :{}", self.port), &self.why)
    }
}

/// `host`, an exact lowercase DNS name of two labels or more, each `[a-z0-9-]` of 1 to 63 not starting or ending with
/// `-`, at most 253 in all, its last label not all digits (no IP literal). The one rule for an entry's host and a
/// class's bound.
fn check_host(host: &str) -> Result<(), String> {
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
    Ok(())
}

/// `why`, for `what`: one non-empty line with no control character at all (C0, DEL, C1), at most [`EGRESS_WHY_MAX`]
/// characters, since it is drawn on Iris's consent card (D's nit m/65176). The one rule for an entry's and a class's.
fn check_why(what: &str, why: &str) -> Result<(), String> {
    if why.trim().is_empty() || why.chars().any(char::is_control) {
        return Err(format!("{EGRESS_MALFORMED}: {what} needs a why, one line of plain text"));
    }
    if why.chars().count() > EGRESS_WHY_MAX {
        return Err(format!("{EGRESS_MALFORMED}: {what}'s why is past {EGRESS_WHY_MAX} characters"));
    }
    Ok(())
}

/// A kind of host a product dials that its manifest can't name, chosen at run time (contract 28).
/// A new class comes as a minor version and never breaks a Rust match (match with a fallback arm), but serde refuses an
/// unknown class, so a reader built before it fails the whole manifest declaring it: failing closed, as an egress
/// declaration should. So a new class is declared only once every reader in service knows it (readers first, rule 8),
/// as 28 itself waits on fabricd honouring it (E's nit new-class-readers-first, m/83342).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum Class {
    /// Each host granted by the person, on a consent card that shows it (agora's remote MCP servers and their OAuth
    /// endpoints; D m/83283): an agent asks, never grants.
    PersonGranted,
    /// Each host set by the operator in the product's own config, admitted at load and reload, a reload that adds one
    /// said on Health (artichoke's upstreams and object endpoints; D m/83287).
    OperatorConfigured,
}

impl Class {
    /// As a manifest spells it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Class::PersonGranted => "person-granted",
            Class::OperatorConfigured => "operator-configured",
        }
    }
}

impl std::fmt::Display for Class {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A configured host outside its class's bound: refused by name at load, never dialled (D's must
/// configured-host-in-bound, m/83328).
pub const EGRESS_OUT_OF_BOUND: &str = "egress-out-of-bound";

/// A class of hosts a product dials outward, and why (contract 28): the signed declaration that it dials hosts chosen
/// at run time, each through the one egress client. https only, never loopback or a private range unless an entry of
/// the product's own config says so by name (D's must class-bounded).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct EgressClass {
    pub class: Class,
    /// Why the product dials hosts of this class, one line of plain text, as an entry's.
    pub why: String,
    /// An operator-configured class's bound (D m/83328): the domain every configured host must fall within,
    /// `atlassian.net`, the domain itself or a name under it. A registrable domain its owner controls, never a public
    /// suffix such as `co.uk`, which would admit every host under it: no list is consulted, so review holds that.
    ///  Not a secret, so the build and the census say it, while
    /// the site itself stays in the instance's config. `None`: any host, which the manifest's `why` answers for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<String>,
}

impl EgressClass {
    /// `class`, for `why`, with no bound.
    #[must_use]
    pub fn new(class: Class, why: &str) -> Self {
        Self { class, why: why.to_owned(), within: None }
    }

    /// The same, its configured hosts bound within `suffix`.
    #[must_use]
    pub fn within(mut self, suffix: &str) -> Self {
        self.within = Some(suffix.to_owned());
        self
    }

    /// Whether it is one: `why` as an entry's ([`Egress::check`]), and a bound, if any, an exact DNS name as an entry's
    /// host is, on an operator-configured class only (a person grants each host on its card, so it is never bounded).
    ///
    /// # Errors
    /// [`EGRESS_MALFORMED`], saying which.
    pub fn check(&self) -> Result<(), String> {
        check_why(&format!("the {} class", self.class), &self.why)?;
        match (&self.within, self.class) {
            (None, _) => Ok(()),
            (Some(suffix), Class::OperatorConfigured) => check_host(suffix),
            (Some(_), class) => Err(format!(
                "{EGRESS_MALFORMED}: the {class} class takes no bound; only an operator-configured class is bound"
            )),
        }
    }

    /// Whether a configured `host` is an exact DNS name, as an entry's host is, falling within this class's bound: the
    /// bound itself, or a name under it. Pure.
    ///
    /// # Errors
    /// [`EGRESS_MALFORMED`] for a host that isn't a name, and [`EGRESS_OUT_OF_BOUND`] naming the bound and the fix, both
    /// never naming the host (a site stays out of what is said).
    pub fn admits(&self, host: &str) -> Result<(), String> {
        if check_host(host).is_err() {
            return Err(format!(
                "{EGRESS_MALFORMED}: a configured host for the {} class isn't an exact lowercase DNS name (no scheme, \
                 path, port, wildcard or IP): configure the host alone, `acme.example.com`",
                self.class
            ));
        }
        match &self.within {
            None => Ok(()),
            Some(suffix) if host == suffix || host.strip_suffix(suffix.as_str()).is_some_and(|h| h.ends_with('.')) => {
                Ok(())
            }
            Some(suffix) => Err(format!(
                "{EGRESS_OUT_OF_BOUND}: a configured host is outside the {} class's bound {suffix}: configure a host \
                 under {suffix}, or change the manifest's bound, a change for review",
                self.class
            )),
        }
    }
}

#[cfg(test)]
#[path = "egress_tests.rs"]
mod tests;
