//! Health: state, with parts, and the events cursor it is true as of
//! (CONTRACT.md `#health-is-state-with-parts`).

use serde::{Deserialize, Serialize};

/// A component's state, or one part's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum State {
    /// Not yet checked, or could not be asked.
    #[default]
    Unknown,
    /// Coming up: not an error, and never counted as failing.
    Starting,
    /// Fully working.
    Serving,
    /// Working with less: a part is down, a dependency is slow.
    Degraded,
    /// Cannot do its work.
    Failing,
    /// Finishing work in hand before a stop or an upgrade.
    Draining,
    /// Nothing in hand.
    Drained,
}

impl State {
    /// Every state, in the proto's order.
    pub const ALL: [State; 7] = [
        State::Unknown,
        State::Starting,
        State::Serving,
        State::Degraded,
        State::Failing,
        State::Draining,
        State::Drained,
    ];

    /// Serving, to a host deciding whether an upgrade took: `SERVING` and `DEGRADED` both are. The
    /// component is the judge of whether it can do its work; one that should be rolled back says
    /// `FAILING`.
    pub fn is_serving(self) -> bool {
        matches!(self, State::Serving | State::Degraded)
    }

    /// The name the proto gives it.
    pub fn proto_name(self) -> &'static str {
        match self {
            State::Unknown => "UNKNOWN",
            State::Starting => "STARTING",
            State::Serving => "SERVING",
            State::Degraded => "DEGRADED",
            State::Failing => "FAILING",
            State::Draining => "DRAINING",
            State::Drained => "DRAINED",
        }
    }
}

/// One part of a component's health, named by path (`memory/index`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub name: String,
    pub state: State,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// Unix milliseconds.
    pub since: i64,
}

/// What restarting a component would cost now, in its own words (`HealthReply.restart_cost`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestartCost {
    /// One sentence a person reads.
    pub line: String,
    /// The component's own measured estimate of seconds back to serving; `None` when unmeasured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secs: Option<u32>,
}

/// `Health/Get`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Health {
    pub state: State,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<Part>,
    /// The events cursor this answer is true as of: subscribe after it for every change since.
    pub as_of: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// What a restart would cost now; `None`: name the product only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart_cost: Option<RestartCost>,
}

/// Whether a replica group is whole, by one member's own view (`GroupView.whole`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Whole {
    /// Every current member is caught up to the leader's commit.
    Whole,
    /// These members aren't yet: never empty.
    Behind(Vec<String>),
    /// Not known here (a member just started, or the view said nothing it could be read as): never whole.
    Unknown,
}

/// One member's own view of one replica group (`HealthReply.groups`; J m/39914, D m/39835): how a rollout reads a
/// replicated product's leader and whether its group is whole, by value, never inferred.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct GroupView {
    /// The group's name, as the product names it.
    pub group: String,
    /// This instance's node id, as discovery names it.
    pub member: String,
    /// The leader it knows, with its term; `None` when it knows none.
    pub leader: Option<(u64, String)>,
    pub whole: Whole,
}

impl GroupView {
    /// `member`'s view of `group`.
    #[must_use]
    pub fn new(
        group: impl Into<String>,
        member: impl Into<String>,
        leader: Option<(u64, String)>,
        whole: Whole,
    ) -> Self {
        GroupView { group: group.into(), member: member.into(), leader, whole }
    }
}

/// What the wire's `GroupWhole` numbers are; 0, unset, reads as [`Whole::Unknown`].
pub mod group_whole {
    pub const UNSPECIFIED: i32 = 0;
    pub const WHOLE: i32 = 1;
    pub const BEHIND: i32 = 2;
    pub const UNKNOWN: i32 = 3;
}

impl From<wire::GroupView> for GroupView {
    /// Read by value, never as whole on a doubt: a leader with term 0 or no name is none known; `WHOLE` with members
    /// behind, `BEHIND` with none, or a number this build doesn't know, is [`Whole::Unknown`].
    fn from(view: wire::GroupView) -> GroupView {
        let leader = (view.term > 0 && !view.leader.is_empty()).then_some((view.term, view.leader));
        let whole = match view.whole {
            group_whole::WHOLE if view.behind.is_empty() => Whole::Whole,
            group_whole::BEHIND if !view.behind.is_empty() => Whole::Behind(view.behind),
            _ => Whole::Unknown,
        };
        GroupView { group: view.group, member: view.member, leader, whole }
    }
}

impl From<&GroupView> for wire::GroupView {
    fn from(view: &GroupView) -> wire::GroupView {
        let (term, leader) = view.leader.clone().unwrap_or_default();
        let (whole, behind) = match &view.whole {
            Whole::Whole => (group_whole::WHOLE, Vec::new()),
            Whole::Behind(behind) => (group_whole::BEHIND, behind.clone()),
            Whole::Unknown => (group_whole::UNKNOWN, Vec::new()),
        };
        wire::GroupView { group: view.group.clone(), member: view.member.clone(), term, leader, whole, behind }
    }
}

/// The replica groups' views a `Health/Get` answer's bytes carry: empty when it says none (an older product's answer
/// reads as unsaid, never as whole).
///
/// # Errors
/// The bytes aren't a `HealthReply`.
pub fn groups_of(reply: &[u8]) -> Result<Vec<GroupView>, prost::DecodeError> {
    use prost::Message;
    Ok(wire::HealthGroups::decode(reply)?.groups.into_iter().map(GroupView::from).collect())
}

impl Health {
    /// The part at `path`, if the component reported it.
    pub fn part(&self, path: &str) -> Option<&Part> {
        self.parts.iter().find(|p| p.name == path)
    }
}

impl State {
    /// The state a wire `State` number names; a number this build doesn't know (a newer product's state) is
    /// [`State::Unknown`], never a guess at its meaning.
    #[must_use]
    pub fn from_wire(number: i32) -> State {
        usize::try_from(number).ok().and_then(|i| State::ALL.get(i).copied()).unwrap_or(State::Unknown)
    }
}

/// `Health/Get`'s messages as they ride the wire, field for field and number for number with `health.proto` (held by
/// -serve's row against its generated types): what a reader decodes, then reads as a [`Health`] (CONTRACT.md
/// `#health-is-read-through-one-asker`).
pub mod wire {
    use prost::Message;

    /// `anemnez.extension.v1.HealthReply`.
    #[derive(Clone, PartialEq, Message)]
    pub struct HealthReply {
        #[prost(int32, tag = "1")]
        pub state: i32,
        #[prost(message, repeated, tag = "2")]
        pub parts: Vec<Part>,
        #[prost(string, tag = "3")]
        pub as_of: String,
        #[prost(string, tag = "4")]
        pub detail: String,
        #[prost(message, optional, tag = "5")]
        pub restart_cost: Option<RestartCost>,
    }

    /// `anemnez.extension.v1.Part`.
    #[derive(Clone, PartialEq, Message)]
    pub struct Part {
        #[prost(string, tag = "1")]
        pub name: String,
        #[prost(int32, tag = "2")]
        pub state: i32,
        #[prost(string, tag = "3")]
        pub detail: String,
        #[prost(int64, tag = "4")]
        pub since: i64,
    }

    /// `HealthReply.groups` alone: decoded from the same bytes as [`HealthReply`], which reads past it, so adding the
    /// field changed no struct a reader builds.
    #[derive(Clone, PartialEq, Message)]
    pub struct HealthGroups {
        #[prost(message, repeated, tag = "6")]
        pub groups: Vec<GroupView>,
    }

    /// `anemnez.extension.v1.GroupView`.
    #[derive(Clone, PartialEq, Message)]
    pub struct GroupView {
        #[prost(string, tag = "1")]
        pub group: String,
        #[prost(string, tag = "2")]
        pub member: String,
        #[prost(uint64, tag = "3")]
        pub term: u64,
        #[prost(string, tag = "4")]
        pub leader: String,
        #[prost(int32, tag = "5")]
        pub whole: i32,
        #[prost(string, repeated, tag = "6")]
        pub behind: Vec<String>,
    }

    /// `anemnez.extension.v1.RestartCost`.
    #[derive(Clone, PartialEq, Message)]
    pub struct RestartCost {
        #[prost(string, tag = "1")]
        pub line: String,
        #[prost(uint32, optional, tag = "2")]
        pub secs: Option<u32>,
    }
}

impl From<wire::HealthReply> for Health {
    fn from(reply: wire::HealthReply) -> Health {
        Health {
            state: State::from_wire(reply.state),
            parts: reply
                .parts
                .into_iter()
                .map(|p| Part { name: p.name, state: State::from_wire(p.state), detail: p.detail, since: p.since })
                .collect(),
            as_of: reply.as_of,
            detail: reply.detail,
            restart_cost: reply.restart_cost.map(|c| RestartCost { line: c.line, secs: c.secs }),
        }
    }
}

#[cfg(test)]
#[path = "health_groups_tests.rs"]
mod health_groups_tests;

/// The most a part's name may be, in bytes.
pub const PART_NAME_MAX: usize = 128;

/// The refusal of a part name that isn't one (CONTRACT `health-is-state-with-parts`).
pub const PART_NAME_MALFORMED: &str = "part-name-malformed";

/// Whether `name` is a part's name, the one rule every reader and writer takes (M m/30713, rule 2): a path of
/// segments joined by `/` (`memory/index`, `runtimes/qwen3-embedding:0.6b`), none empty, no leading or trailing `/`,
/// each byte printable ASCII and never whitespace, at most [`PART_NAME_MAX`] bytes. A model id rides a segment as
/// it is (`:`, `.`, capitals), so a product names its parts by what they are.
///
/// # Errors
/// [`PART_NAME_MALFORMED`] in the house form, naming the name and the rule.
pub fn check_part_name(name: &str) -> Result<(), String> {
    let shaped = !name.is_empty()
        && name.len() <= PART_NAME_MAX
        && name.bytes().all(|b| b.is_ascii_graphic())
        && name.split('/').all(|segment| !segment.is_empty());
    if shaped {
        Ok(())
    } else {
        Err(format!(
            "{PART_NAME_MALFORMED}: {name:?} isn't a part's name (segments of printable ASCII joined by '/', none empty, at \
             most {PART_NAME_MAX} bytes)"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serving_and_degraded_both_serve_and_nothing_else_does() {
        let serving: Vec<State> = State::ALL.into_iter().filter(|s| s.is_serving()).collect();
        assert_eq!(serving, [State::Serving, State::Degraded]);
    }

    #[test]
    fn a_health_answer_reads_and_writes_by_the_protos_names() {
        let health = Health {
            state: State::Degraded,
            parts: vec![Part {
                name: "memory/index".into(),
                state: State::Failing,
                detail: "rebuilding".into(),
                since: 1,
            }],
            as_of: "c-42".into(),
            detail: String::new(),
            restart_cost: Some(RestartCost { line: "qwen-35b warm".into(), secs: None }),
        };
        let text = serde_json::to_string(&health).expect("writes");
        assert!(text.contains(r#""state":"DEGRADED""#) && text.contains(r#""state":"FAILING""#), "{text}");
        let back: Health = serde_json::from_str(&text).expect("reads");
        assert_eq!(back, health);
        assert_eq!(back.part("memory/index").map(|p| p.state), Some(State::Failing));
        assert!(text.contains(r#""restart_cost":{"line":"qwen-35b warm"}"#), "{text}");
        let old: Health = serde_json::from_str(r#"{"state":"SERVING","as_of":"c"}"#).expect("an older answer reads");
        assert_eq!(old.restart_cost, None, "absent: the product's name only");
    }

    /// M m/30713: a part's name is the contract's one shape, read the same by every check. The names the swarm serves
    /// pass; an empty, spaced, slash-edged or doubled-slash one is refused by name.
    #[test]
    fn a_part_name_is_a_path_of_printable_segments() {
        for good in
            ["rooms", "memory/index", "runtimes/qwen3-embedding:0.6b", "need.accessibility", "books-whole", "A/B_c"]
        {
            assert_eq!(super::check_part_name(good), Ok(()), "{good}");
        }
        let long = "a".repeat(super::PART_NAME_MAX + 1);
        for bad in ["", "/rooms", "rooms/", "memory//index", "two words", "tab\there", "caf\u{e9}", long.as_str()] {
            let refused = super::check_part_name(bad).expect_err(bad);
            assert!(refused.starts_with("part-name-malformed: "), "{refused}");
        }
    }
}
