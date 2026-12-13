//! Loading a product's bindings (`accounts.toml`, CONNECTOR.md §6a): read through anemnez-config (SHARED row 32), so
//! builds of different ages share the file (HOUSE.md rule 8), checked whole, and handed to [`decide`] as
//! [`decide::Binding`]s.
//!
//! - **Schema** (E's should [first-reader-reads-schema], m/67584). The file says `schema = 1`. Within it, a key this
//!   build doesn't know is skipped and said once with a WARN. Inside a `[[binding]]` it also closes that binding:
//!   it's left out, so it acts for no one and loosens nothing a newer build meant. A higher schema refuses the file by
//!   name.
//! - **Checked whole.** One bad binding refuses the file, naming the binding, what's wrong and the fix (rule 15).
//!   A product with no file, or none that loads, acts for no one.
//! - **Where they are written** ([`Declared`]). A product declares them as one key of its own settings (manual §5.3),
//!   read in its layers like every other key, and hands that value here. A file of their own ([`load`]'s text) is read
//!   the same way, for the products that still keep one.
//! - **Each adapter's own** keys sit in a table named for it (`[binding.github]`) and are never read here.
//!
//! [`decide`]: anemnez_connector::decide

use std::collections::BTreeMap;

use anemnez_config::{KeyPath, Segment};
use anemnez_connector::decide::{self, Binding, BindingError};
use serde::Deserialize;

/// The schema of `accounts.toml` this build reads.
pub const SCHEMA: u32 = 1;
/// The longest id, in bytes.
pub const ID_MAX: usize = 40;
/// The longest `title_pattern`, in bytes (§6a).
pub const PATTERN_MAX: usize = 512;
/// The scheme every credential reference carries.
pub const SECRET_SCHEME: &str = "secret://";

/// What an adapter brings to its bindings: its name (its own table's), the closed list of text fields a binding may
/// let leave (§6a `words`), and whether a `work` binding must take the `jwt` edge (github: N's must 1).
#[derive(Clone, Debug)]
pub struct Adapter<'a> {
    pub name: &'a str,
    pub words: &'a [&'a str],
    pub work_needs_jwt: bool,
}

/// How a binding's credential is used at the edge (§6a `edge`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// The value is handed to the product (a token, a password).
    Value,
    /// Ladon signs, and the key never leaves it.
    Jwt,
}

/// What a binding authenticates with: its Ladon reference, the registry read from it, and its edge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Credential {
    pub reference: String,
    pub registry: String,
    pub edge: Edge,
}

/// The file, loaded: the bindings [`decide::decide`] reads, what the host needs beside them, and what to WARN.
#[derive(Debug)]
pub struct Loaded {
    pub bindings: Vec<Binding>,
    /// Each binding's credential, by id.
    pub credentials: BTreeMap<String, Credential>,
    /// Each binding's anchored title rule, by id, for the host to judge a title with before decide.
    pub titles: BTreeMap<String, regex::Regex>,
    /// Each line to WARN once: a key this build skipped, and each binding it closed and why.
    pub warnings: Vec<String>,
}

/// Why the file wasn't loaded: each names the binding, what's wrong and its fix (rule 15).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LoadError {
    /// anemnez-config refused the file: not TOML, a bad value, a bad schema, or one above [`SCHEMA`].
    Unread {
        why: String,
    },
    BadId {
        id: String,
    },
    HostNotListed {
        id: String,
        host: String,
        listed: Vec<String>,
    },
    Wildcard {
        id: String,
        entry: String,
    },
    BadCredential {
        id: String,
        why: String,
    },
    WorkNeedsJwt {
        id: String,
    },
    UnknownWord {
        id: String,
        word: String,
        allowed: Vec<String>,
    },
    BadPattern {
        id: String,
        why: String,
    },
    BadPolicy {
        id: String,
        key: &'static str,
        value: String,
    },
    /// The checks every adapter shares ([`decide::check_bindings`]).
    Bindings(BindingError),
}

impl LoadError {
    /// The refusal's name, first in what is said.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            LoadError::Unread { .. } => "bindings-unread",
            LoadError::BadId { .. } => "binding-id-malformed",
            LoadError::HostNotListed { .. } => "binding-host-not-in-egress",
            LoadError::Wildcard { .. } => "binding-scope-wildcard",
            LoadError::BadCredential { .. } => "binding-credential-malformed",
            LoadError::WorkNeedsJwt { .. } => "binding-work-needs-jwt",
            LoadError::UnknownWord { .. } => "binding-word-unknown",
            LoadError::BadPattern { .. } => "binding-title-pattern-malformed",
            LoadError::BadPolicy { .. } => "binding-policy-malformed",
            LoadError::Bindings(BindingError::DuplicateId { .. }) => "binding-id-twice",
            LoadError::Bindings(BindingError::NotLowercase { .. }) => "binding-not-lowercase",
            LoadError::Bindings(BindingError::EmptyScope { .. }) => "binding-scope-empty",
            LoadError::Bindings(BindingError::Overlap { .. }) => "bindings-overlap",
        }
    }

    /// What is wrong and what fixes it, in words. The fix is the person's: they own the bindings.
    #[must_use]
    pub fn says(&self) -> String {
        let what = match self {
            LoadError::Unread { why } => {
                format!("accounts.toml wasn't read: {why}; fix the file, or update this build")
            }
            LoadError::BadId { id } => {
                format!("binding id {id:?} isn't 1 to {ID_MAX} of a-z, 0-9 and '-'; rename it")
            }
            LoadError::HostNotListed { id, host, listed } => format!(
                "binding {id:?} reaches {host}, which the product's manifest doesn't list in egress ({}); a host is \
                 added by a manifest change and a release, never by config",
                listed.join(", ")
            ),
            LoadError::Wildcard { id, entry } => {
                format!("binding {id:?} scopes {entry:?}; name each owner or project, never a wildcard")
            }
            LoadError::BadCredential { id, why } => {
                format!("binding {id:?}'s credential {why}; write secret://<registry>/<name>")
            }
            LoadError::WorkNeedsJwt { id } => format!(
                "binding {id:?} is in the work registry with edge = \"value\"; a work binding takes edge = \"jwt\", so \
                 its key never leaves Ladon"
            ),
            LoadError::UnknownWord { id, word, allowed } => format!(
                "binding {id:?} lists {word:?} in words, which isn't one of {}; fix the name (a typo is never read as \
                 none)",
                allowed.join(", ")
            ),
            LoadError::BadPattern { id, why } => format!("binding {id:?}'s policy.title_pattern {why}"),
            LoadError::BadPolicy { id, key, value } => format!("binding {id:?}'s policy.{key} = {value:?} isn't known"),
            LoadError::Bindings(BindingError::DuplicateId { id }) => {
                format!("two bindings are named {id:?}; give each its own id")
            }
            LoadError::Bindings(BindingError::NotLowercase { id, entry }) => {
                format!("binding {id:?} names {entry:?}; write hosts and scope in lowercase")
            }
            LoadError::Bindings(BindingError::EmptyScope { id }) => {
                format!("binding {id:?} reaches no one; name the owners or projects it reaches")
            }
            LoadError::Bindings(BindingError::Overlap { a, b, host, owner }) => format!(
                "bindings {a:?} and {b:?} both reach {owner} on {host}; one binding per target, so take it out of one"
            ),
        };
        format!("{}: {what}", self.name())
    }
}

#[derive(Deserialize)]
struct File {
    #[serde(default)]
    binding: Vec<Raw>,
}

#[derive(Deserialize)]
struct Raw {
    id: String,
    host: String,
    scope: Vec<String>,
    credential: String,
    edge: String,
    #[serde(default)]
    words: Vec<String>,
    #[serde(default)]
    policy: Policy,
}

#[derive(Default, Deserialize)]
struct Policy {
    title_pattern: Option<String>,
    merge: Option<String>,
    close: Option<String>,
}

/// Load `text` for `adapter`, whose product may reach only the hosts in `egress` (the manifest's).
///
/// # Errors
/// The first [`LoadError`] found: one bad binding refuses the file.
pub fn load(text: &str, adapter: &Adapter<'_>, egress: &[&str]) -> Result<Loaded, LoadError> {
    let loaded = read_all(text, adapter, egress)?;
    decide::check_bindings(&loaded.bindings).map_err(LoadError::Bindings)?;
    Ok(loaded)
}

/// [`load`] for a chat adapter, whose binding is the caller's own bot (CHAT.md §2; D m/78188): two bindings overlap
/// only when they are one bot, by their credential's reference, so two agents' bots may share a chat or a workspace.
///
/// # Errors
/// As [`load`], with `bindings-overlap` only between two bindings of one credential.
pub fn load_per_bot(text: &str, adapter: &Adapter<'_>, egress: &[&str]) -> Result<PerBot, LoadError> {
    let loaded = read_all(text, adapter, egress)?;
    let reference = |b: &decide::Binding| loaded.credentials.get(&b.id).map(|c| c.reference.as_str());
    decide::check_bindings_by(&loaded.bindings, |a, b| reference(a) == reference(b)).map_err(LoadError::Bindings)?;
    Ok(PerBot(loaded))
}

/// A product's bindings as its own settings declare them: the one key `binding`, an array of the tables §6a names, in
/// place of a file of their own. A field of the product's settings struct:
///
/// ```ignore
/// pub const KEYS: &[Key] = &[Key::host("binding").restart()];
///
/// #[derive(Default, serde::Deserialize)]
/// pub struct Settings {
///     #[serde(default)]
///     pub binding: Declared,
/// }
/// ```
///
/// It holds whatever the layer wrote and judges nothing, so a malformed binding never fails the product's settings: the
/// loaders below refuse it by name, and the product acts for no one. An array is one leaf of the merge, so a higher
/// layer replaces every binding whole and never widens one it didn't write.
#[derive(Clone, Default, Deserialize)]
#[serde(transparent)]
pub struct Declared(Option<toml::Value>);

impl std::fmt::Debug for Declared {
    /// How many are declared, never what one says: a token pasted where its reference goes would be quoted.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let many = self.0.as_ref().map_or(0, |v| v.as_array().map_or(1, Vec::len));
        write!(f, "Declared({many})")
    }
}

impl Declared {
    /// Whether the settings say nothing of bindings: the product acts for no one because no one asked it to, which its
    /// Health says otherwise than a refusal.
    #[must_use]
    pub fn is_absent(&self) -> bool {
        self.0.is_none()
    }

    /// [`load`] over these.
    ///
    /// # Errors
    /// As [`load`].
    pub fn load(&self, adapter: &Adapter<'_>, egress: &[&str]) -> Result<Loaded, LoadError> {
        load(&self.text()?, adapter, egress)
    }

    /// [`load_per_bot`] over these.
    ///
    /// # Errors
    /// As [`load_per_bot`].
    pub fn load_per_bot(&self, adapter: &Adapter<'_>, egress: &[&str]) -> Result<PerBot, LoadError> {
        load_per_bot(&self.text()?, adapter, egress)
    }

    /// [`load_by_agent`] over these.
    ///
    /// # Errors
    /// As [`load_by_agent`].
    pub fn load_by_agent<R: AgentRecord>(
        &self,
        adapter: &Adapter<'_>,
        egress: &[&str],
        token_of: Option<&dyn Fn(&str) -> String>,
    ) -> Result<ByAgent<R::Table>, BotRefused> {
        load_by_agent::<R>(&self.text().map_err(BotRefused::Load)?, adapter, egress, token_of)
    }

    /// These as the text the loaders read, so both homes are judged by the one reader (rule 2). Its schema is the
    /// settings', judged by their merge before a value reaches here.
    fn text(&self) -> Result<String, LoadError> {
        let Some(binding) = &self.0 else { return Ok(String::new()) };
        let file = toml::Table::from_iter([("binding".to_owned(), binding.clone())]);
        toml::to_string(&file).map_err(|_| LoadError::Unread { why: "`binding` doesn't write as TOML".to_owned() })
    }
}

/// One binding as an adapter builds its bots from it: what it is and reaches, never what `decide` takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bound<'a> {
    pub id: &'a str,
    pub scope: &'a [String],
    pub words: &'a [String],
}

/// The bindings a chat adapter loaded ([`load_per_bot`]), reachable only per bot (J's and E's should, m/82564, m/82571):
/// two agents' bots may reach one chat, so handing `decide` every binding would make its by-target choice ambiguous.
/// So the whole list is never handed out: [`PerBot::bot`] answers one credential's bindings, the caller's own bot's,
/// which is what `decide` takes for a chat call.
#[derive(Debug)]
pub struct PerBot(Loaded);

impl PerBot {
    /// The bindings of the bot whose credential is `reference`: what `decide` is handed for that bot's caller.
    #[must_use]
    pub fn bot(&self, reference: &str) -> Vec<decide::Binding> {
        self.0
            .bindings
            .iter()
            .filter(|b| self.0.credentials.get(&b.id).is_some_and(|c| c.reference == reference))
            .cloned()
            .collect()
    }

    /// Each binding's id, credential and own facts, for the adapter's own table, never for `decide` whole.
    #[must_use]
    pub fn credentials(&self) -> &BTreeMap<String, Credential> {
        &self.0.credentials
    }

    /// Each binding's id, scope and words, as loaded: for the adapter to build its bots from, by id. A [`Bound`], never
    /// a `decide::Binding`, so the whole list can't be handed to `decide` (J's nit, m/82666).
    pub fn each(&self) -> impl Iterator<Item = Bound<'_>> {
        self.0.bindings.iter().map(|b| Bound { id: &b.id, scope: &b.scope, words: &b.words })
    }

    /// What to WARN once.
    #[must_use]
    pub fn warnings(&self) -> &[String] {
        &self.0.warnings
    }
}

/// A chat adapter's own record of one binding: its `id` and its `[binding.<adapter>]` table, which names the agent the
/// bot speaks for beside the adapter's own keys. The adapter declares the record (one serde derive, its table's key
/// being its name); [`load_by_agent`] does the rest, so Slack and Telegram load their bots one way (rule 2; S's
/// [one-bot-loader], M m/83391).
///
/// The record reads only its `id` and its table, and ignores every other key: the file is parsed whole as records, so
/// a record that refused unknown keys (`deny_unknown_fields`) would fail every binding carrying a shared key it doesn't
/// name, as `bindings-unread` (M's [record-reads-every-key]).
pub trait AgentRecord: serde::de::DeserializeOwned {
    /// The adapter's table, when the binding has one.
    type Table: Clone;
    /// The binding's id.
    fn id(&self) -> &str;
    /// The binding's adapter table, none when it has none.
    fn table(&self) -> Option<&Self::Table>;
    /// The agent `table` names.
    fn agent(table: &Self::Table) -> &str;
    /// What a binding without a table is told to write, after "add a [binding.<adapter>] table": the adapter's keys.
    const NAMES: &'static str;
}

/// One agent's bot, as a chat adapter builds it: its binding, its token and its adapter table.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct AgentBot<T> {
    pub id: String,
    /// The agent this bot speaks for: the one whose caller reaches it.
    pub agent: String,
    pub scope: Vec<String>,
    pub words: Vec<String>,
    pub token: Credential,
    pub table: T,
}

/// A chat adapter's bots, one per agent, keyed by agent, and the per-bot bindings `decide` reads.
#[derive(Debug)]
#[non_exhaustive]
pub struct ByAgent<T> {
    pub bots: BTreeMap<String, AgentBot<T>>,
    pub per_bot: PerBot,
}

/// Why a chat adapter's bots didn't load, by name.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BotRefused {
    /// The shared loader refused the file.
    Load(LoadError),
    /// The file was read, but not as the adapter's record.
    Unread { why: String },
    /// A binding has no `[binding.<adapter>]` table.
    NotABot { id: String, adapter: String, names: String },
    /// A binding's table names no agent.
    WithoutAgent { id: String },
    /// A binding has no credential.
    WithoutToken { id: String },
    /// A binding names a token other than its agent's own.
    TokenNotTheAgents { id: String, agent: String, named: String, own: String },
    /// Two bindings speak for one agent.
    AgentBoundTwice { first: String, second: String, agent: String },
}

/// A binding naming a token other than its agent's own (S's [token-is-its-agents]).
pub const TOKEN_NOT_THE_AGENTS: &str = "token-not-the-agents";

impl BotRefused {
    /// The refusal's name.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            BotRefused::Load(refused) => refused.name(),
            BotRefused::Unread { .. } => "bindings-unread",
            BotRefused::NotABot { .. } => "binding-not-a-bot",
            BotRefused::WithoutAgent { .. } => "bot-without-agent",
            BotRefused::WithoutToken { .. } => "bot-without-token",
            BotRefused::TokenNotTheAgents { .. } => TOKEN_NOT_THE_AGENTS,
            BotRefused::AgentBoundTwice { .. } => "agent-bound-twice",
        }
    }

    /// What it says: its name, what is wrong, and the fix.
    #[must_use]
    pub fn says(&self) -> String {
        let what = match self {
            BotRefused::Load(refused) => return refused.says(),
            BotRefused::Unread { why } => why.clone(),
            BotRefused::NotABot { id, adapter, names } => {
                format!("binding {id:?} has no [binding.{adapter}] table; add one naming {names}")
            }
            BotRefused::WithoutAgent { id } => format!("binding {id:?} names no agent; set agent"),
            BotRefused::WithoutToken { id } => format!("binding {id:?} has no credential"),
            BotRefused::TokenNotTheAgents { id, agent, named, own } => format!(
                "binding {id:?} speaks for {agent:?} but names {named:?}; a bot's token is its agent's own, so name \
                 {own:?}"
            ),
            BotRefused::AgentBoundTwice { first, second, agent } => format!(
                "bindings {first:?} and {second:?} both speak for {agent:?}; one bot per agent, so take one out"
            ),
        };
        format!("{}: {what}", self.name())
    }
}

#[derive(Deserialize)]
#[serde(bound = "R: serde::de::DeserializeOwned")]
struct Records<R> {
    #[serde(default)]
    binding: Vec<R>,
}

/// A chat adapter's bots, one per agent (CHAT.md §2; D m/78188): [`load_per_bot`] first, every shared check by name,
/// then each binding's adapter table as `R` reads it. A binding without a table, or naming no agent, or two bindings for
/// one agent, are refused by name. `token_of`, when given, is the one token reference an agent's bot may name: any
/// other is `token-not-the-agents`, so no agent speaks with another's token.
///
/// # Errors
/// The first refusal, by name, with its fix: the whole file acts for no one.
pub fn load_by_agent<R: AgentRecord>(
    text: &str,
    adapter: &Adapter<'_>,
    egress: &[&str],
    token_of: Option<&dyn Fn(&str) -> String>,
) -> Result<ByAgent<R::Table>, BotRefused> {
    let per_bot = load_per_bot(text, adapter, egress).map_err(BotRefused::Load)?;
    // The shared loader read the file whole under its schema, so this parse only finds each binding's adapter table.
    let records = anemnez_config::parse::<Records<R>>(text, SCHEMA)
        .map_err(|e| BotRefused::Unread { why: e.to_string() })?
        .value
        .binding;
    let tables: BTreeMap<String, Option<R::Table>> =
        records.iter().map(|r| (r.id().to_owned(), r.table().cloned())).collect();
    let mut bots: BTreeMap<String, AgentBot<R::Table>> = BTreeMap::new();
    for bound in per_bot.each() {
        let Some(Some(table)) = tables.get(bound.id) else {
            return Err(BotRefused::NotABot {
                id: bound.id.to_owned(),
                adapter: adapter.name.to_owned(),
                names: R::NAMES.to_owned(),
            });
        };
        let agent = R::agent(table).trim();
        if agent.is_empty() {
            return Err(BotRefused::WithoutAgent { id: bound.id.to_owned() });
        }
        let Some(token) = per_bot.credentials().get(bound.id).cloned() else {
            return Err(BotRefused::WithoutToken { id: bound.id.to_owned() });
        };
        if let Some(token_of) = token_of {
            let own = token_of(agent);
            if token.reference != own {
                return Err(BotRefused::TokenNotTheAgents {
                    id: bound.id.to_owned(),
                    agent: agent.to_owned(),
                    named: token.reference,
                    own,
                });
            }
        }
        if let Some(first) = bots.get(agent) {
            return Err(BotRefused::AgentBoundTwice {
                first: first.id.clone(),
                second: bound.id.to_owned(),
                agent: agent.to_owned(),
            });
        }
        let bot = AgentBot {
            id: bound.id.to_owned(),
            agent: agent.to_owned(),
            scope: bound.scope.to_vec(),
            words: bound.words.to_vec(),
            token,
            table: table.clone(),
        };
        bots.insert(agent.to_owned(), bot);
    }
    Ok(ByAgent { bots, per_bot })
}

/// The file read and every binding checked alone; the checks across bindings are the caller's.
fn read_all(text: &str, adapter: &Adapter<'_>, egress: &[&str]) -> Result<Loaded, LoadError> {
    let read = anemnez_config::parse::<File>(text, SCHEMA).map_err(|e| LoadError::Unread { why: e.to_string() })?;
    let mut warnings = Vec::new();
    let mut skipped_outside = Vec::new();
    let mut closed: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for path in &read.skipped {
        match binding_of(path, adapter.name) {
            Some(Some(index)) => closed.entry(index).or_default().push(path.redacted().to_string()),
            Some(None) => {}
            None => skipped_outside.push(path.redacted().to_string()),
        }
    }
    for key in skipped_outside {
        warnings.push(format!("bindings: {key} isn't a key this build knows, skipped"));
    }
    let mut out = Loaded { bindings: Vec::new(), credentials: BTreeMap::new(), titles: BTreeMap::new(), warnings };
    for (index, raw) in read.value.binding.into_iter().enumerate() {
        if let Some(keys) = closed.get(&index) {
            out.warnings.push(format!(
                "bindings: binding {:?} is closed, acting for no one: {} isn't a key this build knows",
                raw.id,
                keys.join(", ")
            ));
            continue;
        }
        let (binding, credential, title) = one(raw, adapter, egress)?;
        out.credentials.insert(binding.id.clone(), credential);
        if let Some(title) = title {
            out.titles.insert(binding.id.clone(), title);
        }
        out.bindings.push(binding);
    }
    Ok(out)
}

/// Whether a skipped key lies in a binding: `Some(Some(i))` in binding `i`, `Some(None)` in a binding's adapter table
/// (the adapter's own, never unknown), `None` outside every binding.
fn binding_of(path: &KeyPath, adapter: &str) -> Option<Option<usize>> {
    match path.0.as_slice() {
        [Segment::Key(b), Segment::Index(_), Segment::Key(table), ..] if b == "binding" && table == adapter => {
            Some(None)
        }
        [Segment::Key(b), Segment::Index(i), ..] if b == "binding" => Some(Some(*i)),
        _ => None,
    }
}

fn one(
    raw: Raw,
    adapter: &Adapter<'_>,
    egress: &[&str],
) -> Result<(Binding, Credential, Option<regex::Regex>), LoadError> {
    let id = raw.id;
    if id.is_empty()
        || id.len() > ID_MAX
        || !id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(LoadError::BadId { id });
    }
    if !egress.contains(&raw.host.as_str()) {
        return Err(LoadError::HostNotListed {
            id,
            host: raw.host,
            listed: egress.iter().map(|h| (*h).to_owned()).collect(),
        });
    }
    if let Some(entry) = raw.scope.iter().find(|s| s.contains(['*', '?'])) {
        return Err(LoadError::Wildcard { id, entry: entry.clone() });
    }
    let registry = registry_of(&raw.credential).map_err(|why| LoadError::BadCredential { id: id.clone(), why })?;
    let edge = match raw.edge.as_str() {
        "value" => Edge::Value,
        "jwt" => Edge::Jwt,
        other => return Err(LoadError::BadPolicy { id, key: "edge", value: other.to_owned() }),
    };
    if adapter.work_needs_jwt && registry == decide::WORK_REGISTRY && edge == Edge::Value {
        return Err(LoadError::WorkNeedsJwt { id });
    }
    if let Some(word) = raw.words.iter().find(|w| !adapter.words.contains(&w.as_str())) {
        return Err(LoadError::UnknownWord {
            id,
            word: word.clone(),
            allowed: adapter.words.iter().map(|w| (*w).to_owned()).collect(),
        });
    }
    let merge_by_person = match raw.policy.merge.as_deref() {
        None => false,
        Some("person") => true,
        Some(other) => return Err(LoadError::BadPolicy { id, key: "merge", value: other.to_owned() }),
    };
    match raw.policy.close.as_deref() {
        None | Some("auto" | "confirm") => {}
        Some(other) => return Err(LoadError::BadPolicy { id, key: "close", value: other.to_owned() }),
    }
    let title = raw
        .policy
        .title_pattern
        .map(|p| anchored(&p))
        .transpose()
        .map_err(|why| LoadError::BadPattern { id: id.clone(), why })?;
    let binding = Binding {
        id,
        host: raw.host,
        scope: raw.scope,
        registry: registry.clone(),
        words: raw.words,
        title_rule: title.is_some(),
        merge_by_person,
    };
    Ok((binding, Credential { reference: raw.credential, registry, edge }, title))
}

/// The registry a `secret://<registry>/<name>` reference names: the binding's registry, never stated twice.
fn registry_of(reference: &str) -> Result<String, String> {
    let rest =
        reference.strip_prefix(SECRET_SCHEME).ok_or_else(|| format!("{reference:?} isn't a secret:// reference"))?;
    let (registry, name) = rest.split_once('/').ok_or_else(|| format!("{reference:?} names no registry"))?;
    let part =
        |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.');
    if !part(registry) || !part(name) {
        return Err(format!("{reference:?} isn't secret://<registry>/<name>"));
    }
    Ok(registry.to_owned())
}

/// A title rule: anchored at the start, at most [`PATTERN_MAX`] bytes, compiled under a size limit. It rules how a
/// title begins (CONNECTOR.md §6a): a pattern that also ends with `$` rules the whole title, and one that doesn't admits
/// any title with that beginning.
fn anchored(pattern: &str) -> Result<regex::Regex, String> {
    if pattern.len() > PATTERN_MAX {
        return Err(format!("is {} bytes, past {PATTERN_MAX}", pattern.len()));
    }
    if !pattern.starts_with('^') {
        return Err("isn't anchored: start it with ^".to_owned());
    }
    regex::RegexBuilder::new(pattern).size_limit(1 << 20).build().map_err(|e| format!("doesn't compile: {e}"))
}

#[cfg(test)]
#[path = "bindings_tests.rs"]
mod tests;
