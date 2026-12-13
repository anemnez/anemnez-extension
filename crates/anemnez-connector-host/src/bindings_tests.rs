use super::*;

const GITHUB: Adapter<'static> = Adapter { name: "github", words: &[], work_needs_jwt: true };
const JIRA: Adapter<'static> = Adapter { name: "jira", words: &["outcome", "why"], work_needs_jwt: false };
const EGRESS: &[&str] = &["github.com", "ghe.example.com"];

const ONE: &str = r#"schema = 1

[[binding]]
id = "personal"
host = "github.com"
scope = ["my-org"]
credential = "secret://personal/github-app"
edge = "jwt"
[binding.policy]
title_pattern = "^[A-Z]+-[0-9]+ "
merge = "person"
"#;

fn refused(text: &str, adapter: &Adapter<'_>) -> LoadError {
    load(text, adapter, EGRESS).expect_err("refused")
}

#[test]
fn a_binding_loads_whole_with_its_registry_read_from_its_reference() {
    let loaded = load(ONE, &GITHUB, EGRESS).expect("loads");
    assert_eq!(
        loaded.bindings,
        [Binding {
            id: "personal".into(),
            host: "github.com".into(),
            scope: vec!["my-org".into()],
            registry: "personal".into(),
            words: vec![],
            title_rule: true,
            merge_by_person: true,
        }]
    );
    let cred = &loaded.credentials["personal"];
    assert_eq!((cred.registry.as_str(), cred.edge), ("personal", Edge::Jwt));
    assert!(loaded.titles["personal"].is_match("ABC-12 a title"));
    assert!(!loaded.titles["personal"].is_match("a title ABC-12 "), "anchored");
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
}

#[test]
fn no_file_content_binds_no_one() {
    let loaded = load("schema = 1\n", &GITHUB, EGRESS).expect("loads");
    assert!(loaded.bindings.is_empty());
    let loaded = load("", &GITHUB, EGRESS).expect("no schema line reads as 1");
    assert!(loaded.bindings.is_empty());
}

/// E's should [first-reader-reads-schema] (m/67584): a higher schema is refused by name.
#[test]
fn a_file_for_a_newer_schema_is_refused_by_name() {
    let e = refused(&ONE.replace("schema = 1", "schema = 2"), &GITHUB);
    assert_eq!(e.name(), "bindings-unread");
    assert!(e.says().contains("written for schema 2; this build reads 1"), "{}", e.says());
}

/// E's should: an unknown key at the top is skipped and said; inside a binding it closes that binding, which then
/// acts for no one, while the others serve.
#[test]
fn an_unknown_key_is_said_and_closes_the_binding_it_is_in() {
    let text = format!(
        "{ONE}\n[[binding]]\nid = \"other\"\nhost = \"ghe.example.com\"\nscope = [\"x\"]\ncredential = \
         \"secret://personal/ghe\"\nedge = \"jwt\"\nnarrower = true\n\n[mirror]\nnewer = 1\n"
    );
    let loaded = load(&text, &GITHUB, EGRESS).expect("loads");
    let ids: Vec<&str> = loaded.bindings.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids, ["personal"], "the binding with an unknown key is closed");
    assert!(
        loaded.warnings.iter().any(|w| w.contains("\"other\" is closed") && w.contains("narrower")),
        "{:?}",
        loaded.warnings
    );
    assert!(loaded.warnings.iter().any(|w| w.contains("mirror") && w.contains("skipped")), "{:?}", loaded.warnings);
}

#[test]
fn an_adapters_own_table_is_its_own_never_unknown() {
    let text = format!("{ONE}[binding.github]\napp_id = 6017355\n");
    let loaded = load(&text, &GITHUB, EGRESS).expect("loads");
    assert_eq!(loaded.bindings.len(), 1);
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    let loaded = load(&text, &JIRA, EGRESS).expect("loads");
    assert!(loaded.bindings.is_empty(), "another adapter's table is unknown to jira, so it closes the binding");
}

#[test]
fn each_malformed_binding_is_refused_by_name() {
    let cases: [(&str, &str, &str); 12] = [
        ("id = \"personal\"", "id = \"Personal\"", "binding-id-malformed"),
        ("host = \"github.com\"", "host = \"evil.example.com\"", "binding-host-not-in-egress"),
        ("scope = [\"my-org\"]", "scope = [\"*\"]", "binding-scope-wildcard"),
        ("scope = [\"my-org\"]", "scope = []", "binding-scope-empty"),
        ("scope = [\"my-org\"]", "scope = [\"My-Org\"]", "binding-not-lowercase"),
        ("secret://personal/github-app", "personal/github-app", "binding-credential-malformed"),
        ("secret://personal/github-app", "secret://github-app", "binding-credential-malformed"),
        ("edge = \"jwt\"", "edge = \"maybe\"", "binding-policy-malformed"),
        ("merge = \"person\"", "merge = \"anyone\"", "binding-policy-malformed"),
        ("^[A-Z]+-[0-9]+ ", "[A-Z]+-[0-9]+ ", "binding-title-pattern-malformed"),
        ("^[A-Z]+-[0-9]+ ", "^([A-Z]+", "binding-title-pattern-malformed"),
        ("edge = \"jwt\"", "edge = \"jwt\"\nwords = [\"outcome\"]", "binding-word-unknown"),
    ];
    for (from, to, name) in cases {
        let text = ONE.replace(from, to);
        assert_ne!(text, ONE, "{name}: the case changed nothing");
        let got = load(&text, &GITHUB, EGRESS);
        match got {
            Err(e) => assert_eq!(e.name(), name, "{to}: {}", e.says()),
            Ok(l) => panic!("{to}: loaded {:?} with warnings {:?}", l.bindings, l.warnings),
        }
    }
}

#[test]
fn a_work_binding_with_a_value_edge_is_refused_for_github_and_allowed_where_the_adapter_allows() {
    let text = ONE.replace("secret://personal/github-app", "secret://work/github-app").replace("\"jwt\"", "\"value\"");
    assert_eq!(refused(&text, &GITHUB).name(), "binding-work-needs-jwt");
    let jira = text.replace("github.com", "ghe.example.com");
    assert!(load(&jira, &JIRA, EGRESS).is_ok(), "jira takes value edges in work");
}

#[test]
fn a_title_pattern_past_its_bound_is_refused() {
    let long = format!("^{}", "a".repeat(PATTERN_MAX));
    let e = refused(&ONE.replace("^[A-Z]+-[0-9]+ ", &long), &GITHUB);
    assert_eq!(e.name(), "binding-title-pattern-malformed");
    assert!(e.says().contains("past 512"), "{}", e.says());
}

#[test]
fn two_bindings_reaching_one_owner_are_refused_and_so_is_one_id_twice() {
    let second = "\n[[binding]]\nid = \"two\"\nhost = \"github.com\"\nscope = [\"my-org\"]\ncredential = \
                  \"secret://personal/other\"\nedge = \"jwt\"\n";
    assert_eq!(refused(&format!("{ONE}{second}"), &GITHUB).name(), "bindings-overlap");
    let again = second.replace("\"two\"", "\"personal\"").replace("my-org", "else");
    assert_eq!(refused(&format!("{ONE}{again}"), &GITHUB).name(), "binding-id-twice");
}

/// A chat adapter judges overlap per bot (D m/78188): two agents' bots may reach one chat, and one bot bound twice to
/// it is still refused. `load` keeps refusing both. Red with `load_per_bot` judging overlap by target alone.
#[test]
fn a_chat_binding_overlaps_only_its_own_bot() {
    const CHAT: Adapter<'static> = Adapter { name: "telegram", words: &["text"], work_needs_jwt: false };
    let bot = |id: &str, credential: &str| {
        format!(
            "\n[[binding]]\nid = \"{id}\"\nhost = \"api.telegram.org\"\nscope = [\"-100123\"]\ncredential = \
             \"secret://personal/{credential}\"\nedge = \"value\"\n"
        )
    };
    let egress = &["api.telegram.org"];
    let two_agents = format!("schema = 1\n{}{}", bot("one-bot", "telegram-one"), bot("two-bot", "telegram-two"));
    let loaded = load_per_bot(&two_agents, &CHAT, egress).expect("two agents' bots share a chat");
    assert_eq!(loaded.each().count(), 2);
    // Each caller decides through its own bot alone, so the chat both reach is one binding to each (E m/82571).
    for (reference, id) in
        [("secret://personal/telegram-one", "one-bot"), ("secret://personal/telegram-two", "two-bot")]
    {
        let own = loaded.bot(reference);
        assert_eq!(own.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), [id]);
        let request = decide::Request {
            caller: decide::Caller { registry: "personal".into(), strength: decide::Strength::Verified },
            method: decide::Method { name: "Send".into(), capability: "chat.send".into(), kind: decide::Kind::Write },
            target: decide::Target { host: "api.telegram.org".into(), owner: "-100123".into() },
            consent: decide::Consent::Allow { grant: "g".into() },
            bindings: &own,
            args: decide::Args::default(),
        };
        let decided = decide::decide(&request);
        assert!(matches!(decided, decide::Decision::Allow { .. }), "{id}: {decided:?}");
    }
    assert_eq!(load(&two_agents, &CHAT, egress).expect_err("by target").name(), "bindings-overlap");
    let one_bot_twice = format!("schema = 1\n{}{}", bot("one-bot", "telegram-one"), bot("one-again", "telegram-one"));
    assert_eq!(load_per_bot(&one_bot_twice, &CHAT, egress).expect_err("one bot").name(), "bindings-overlap");
    let unread = two_agents.replace("-100123", "*");
    assert_eq!(load_per_bot(&unread, &CHAT, egress).expect_err("checked alone").name(), "binding-scope-wildcard");
}

#[test]
fn a_jira_binding_may_let_its_listed_words_leave() {
    let text =
        ONE.replace("github.com", "ghe.example.com").replace("edge = \"jwt\"", "edge = \"jwt\"\nwords = [\"outcome\"]");
    let loaded = load(&text, &JIRA, EGRESS).expect("loads");
    assert_eq!(loaded.bindings[0].words, ["outcome"]);
}

#[test]
fn every_refusal_names_itself_first_and_says_a_fix() {
    let e = refused(&ONE.replace("github.com", "evil.example.com"), &GITHUB);
    assert!(e.says().starts_with("binding-host-not-in-egress: "), "{}", e.says());
    assert!(e.says().contains("manifest change"), "{}", e.says());
}

#[test]
fn a_title_rule_says_how_a_title_begins_and_one_ending_in_dollar_says_the_whole_title() {
    let prefix = load(ONE, &GITHUB, EGRESS).expect("loads");
    assert!(prefix.titles["personal"].is_match("ABC-12 anything after"), "a beginning admits any rest");
    let whole = load(&ONE.replace("^[A-Z]+-[0-9]+ ", "^[A-Z]+-[0-9]+ [a-z ]+$"), &GITHUB, EGRESS).expect("loads");
    assert!(whole.titles["personal"].is_match("ABC-12 a title"));
    assert!(!whole.titles["personal"].is_match("ABC-12 a title!"), "a whole-title rule refuses any other end");
}

/// A chat adapter's record: its id and its `[binding.telegram]` table, as an adapter declares it.
#[derive(serde::Deserialize)]
struct Chat {
    id: String,
    telegram: Option<ChatTable>,
}

#[derive(Clone, Debug, serde::Deserialize)]
struct ChatTable {
    agent: String,
}

impl AgentRecord for Chat {
    type Table = ChatTable;
    const NAMES: &'static str = "agent = \"<agent>\"";
    fn id(&self) -> &str {
        &self.id
    }
    fn table(&self) -> Option<&ChatTable> {
        self.telegram.as_ref()
    }
    fn agent(table: &ChatTable) -> &str {
        &table.agent
    }
}

const CHAT_ADAPTER: Adapter<'static> = Adapter { name: "telegram", words: &["text"], work_needs_jwt: false };

fn agent_bot(id: &str, credential: &str, table: &str) -> String {
    format!(
        "\n[[binding]]\nid = \"{id}\"\nhost = \"api.telegram.org\"\nscope = [\"-100123\"]\ncredential = \
         \"secret://personal/{credential}\"\nedge = \"value\"\nwords = [\"text\"]\n{table}"
    )
}

fn agents(bots: &[String]) -> String {
    format!("schema = 1\n{}", bots.concat())
}

fn by_agent(text: &str) -> Result<ByAgent<ChatTable>, BotRefused> {
    let own = |agent: &str| format!("secret://personal/telegram-{agent}");
    load_by_agent::<Chat>(text, &CHAT_ADAPTER, &["api.telegram.org"], Some(&own))
}

/// A chat adapter's bots load one way (S's [one-bot-loader]): one per agent, keyed by agent, each with its token and
/// its own table, and two agents' bots may share a chat.
#[test]
fn a_chat_adapters_bots_load_one_per_agent() {
    let text = agents(&[
        agent_bot("one-bot", "telegram-One", "[binding.telegram]\nagent = \"One\"\n"),
        agent_bot("two-bot", "telegram-Two", "[binding.telegram]\nagent = \"Two\"\n"),
    ]);
    let loaded = by_agent(&text).expect("two agents' bots");
    assert_eq!(loaded.bots.keys().collect::<Vec<_>>(), ["One", "Two"]);
    let one = &loaded.bots["One"];
    assert_eq!((one.id.as_str(), one.token.reference.as_str()), ("one-bot", "secret://personal/telegram-One"));
    assert_eq!((one.scope.as_slice(), one.words.as_slice()), (&["-100123".to_owned()][..], &["text".to_owned()][..]));
    assert_eq!(loaded.per_bot.bot("secret://personal/telegram-Two").len(), 1, "decide's input stays per bot");
}

/// Each refusal by name: no table, no agent, one agent twice, and a token other than the agent's own. Red with the
/// token rule unchecked: Two speaks with One's token.
#[test]
fn a_chat_adapters_bad_binding_is_refused_by_name() {
    let refused = |bots: &[String]| by_agent(&agents(bots)).expect_err("refused").name();
    assert_eq!(refused(&[agent_bot("one-bot", "telegram-One", "")]), "binding-not-a-bot");
    assert_eq!(
        refused(&[agent_bot("one-bot", "telegram-One", "[binding.telegram]\nagent = \" \"\n")]),
        "bot-without-agent"
    );
    assert_eq!(
        refused(&[
            agent_bot("one-bot", "telegram-One", "[binding.telegram]\nagent = \"One\"\n"),
            agent_bot("one-again", "telegram-One", "[binding.telegram]\nagent = \"One\"\n"),
        ]),
        "bindings-overlap",
        "one token bound twice is one bot bound twice, refused by the shared loader first"
    );
    let two_for_one = [
        agent_bot("one-bot", "telegram-One", "[binding.telegram]\nagent = \"One\"\n"),
        agent_bot("one-more", "telegram-One", "[binding.telegram]\nagent = \"One\"\n").replace("-100123", "-100456"),
    ];
    assert_eq!(refused(&two_for_one), "agent-bound-twice", "one token on two chats is one agent bound twice");
    let other_token =
        agent_bot("two-bot", "telegram-One", "[binding.telegram]\nagent = \"Two\"\n").replace("-100123", "-100456");
    let says = by_agent(&agents(&[other_token])).expect_err("another's token");
    assert_eq!(says.name(), TOKEN_NOT_THE_AGENTS);
    assert!(says.says().contains("secret://personal/telegram-Two"), "the fix names the agent's own: {}", says.says());
    let twice = [
        agent_bot("one-bot", "telegram-One", "[binding.telegram]\nagent = \"One\"\n"),
        agent_bot("one-other", "telegram-One-b", "[binding.telegram]\nagent = \"One\"\n").replace("-100123", "-100456"),
    ];
    let unchecked = load_by_agent::<Chat>(&agents(&twice), &CHAT_ADAPTER, &["api.telegram.org"], None);
    assert_eq!(unchecked.expect_err("one agent twice").name(), "agent-bound-twice", "with no token rule given");
}

/// A product's settings, with the bindings as one of its keys.
#[derive(Debug, Default, Deserialize)]
struct Settings {
    #[serde(default)]
    binding: Declared,
    upstream: Option<String>,
}

fn settings(text: &str) -> Settings {
    anemnez_config::parse::<Settings>(text, 1).expect("the settings read, whatever a binding says").value
}

/// ergon:E/archetype-accounts-as-config-keys: the bindings are a key of the product's settings, judged by the one
/// loader: the same bindings, credentials and title rules as a file of their own, and the same refusals.
#[test]
fn bindings_declared_in_the_settings_load_as_the_file_does() {
    let held = settings(&format!("upstream = \"https://x.invalid\"\n{}", ONE.replace("schema = 1", "")));
    assert_eq!(held.upstream.as_deref(), Some("https://x.invalid"));
    let (declared, file) =
        (held.binding.load(&GITHUB, EGRESS).expect("loads"), load(ONE, &GITHUB, EGRESS).expect("loads"));
    assert_eq!((&declared.bindings, &declared.credentials), (&file.bindings, &file.credentials));
    assert_eq!(declared.titles.keys().collect::<Vec<_>>(), file.titles.keys().collect::<Vec<_>>());
    assert_eq!(declared.bindings.len(), 1, "one binding, never none on both sides");

    let absent = settings("").binding;
    assert!(absent.is_absent() && !held.binding.is_absent());
    assert!(absent.load(&GITHUB, EGRESS).expect("loads").bindings.is_empty(), "no one asked it to act");

    let closed = settings(&ONE.replace("edge = \"jwt\"", "edge = \"jwt\"\nnarrower = true")).binding;
    let closed = closed.load(&GITHUB, EGRESS).expect("loads");
    assert!(closed.bindings.is_empty() && closed.warnings[0].contains("is closed"), "{:?}", closed.warnings);
}

/// A malformed binding is refused by name at load and never fails the settings around it, and neither the refusal nor a
/// debug line quotes what was written.
#[test]
fn a_malformed_declared_binding_never_fails_the_settings_around_it() {
    for text in [
        "binding = \"xoxb-s3cret\"\n",
        "binding = [\"xoxb-s3cret\"]\n",
        "[[binding]]\nid = \"one\"\ncredential = \"xoxb-s3cret\"\n",
    ] {
        let held = settings(&format!("upstream = \"https://x.invalid\"\n{text}"));
        assert!(held.upstream.is_some(), "the rest of the settings stands");
        let refused = held.binding.load(&GITHUB, EGRESS).expect_err(text);
        assert_eq!(refused.name(), "bindings-unread", "{}", refused.says());
        assert!(!refused.says().contains("s3cret") && !format!("{held:?}").contains("s3cret"), "{}", refused.says());
    }
}
