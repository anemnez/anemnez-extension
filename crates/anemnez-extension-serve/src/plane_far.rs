//! The far rule (ergon:M/remote-plane-one-authorize): who a plane reachable from another host answers, decided once for
//! every service on it before any handler; its say mode's counts; and what a plane with no far rule does with a carried
//! call (D m/83077). Its names are [`super`]'s, re-exported there.

use std::collections::BTreeMap;
use std::sync::Arc;

use anemnez_extension::mcp::Stamp;
use anemnez_extension::peer::{REMOTE_PLANE_NO_FAR_RULE, Role};
use tonic::body::BoxBody;

use super::{PlaneRefusal, STAMP_METADATA_KEY, house_signed, stamp_bytes};
use crate::accepted::Judged;

/// Who a plane reachable from another host answers, decided once for every service on it before any handler
/// (ergon:M/remote-plane-one-authorize): a service or a method added later is closed to a far stranger until its
/// product names it. A far caller is one aegisd carried here ([`Role::Carried`]); this host's own peers are judged by
/// the plane's other rules, untouched. It only narrows: what it lets through still meets every other rule.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Far {
    /// A far caller only as a house product, its preface proving the house's team ([`house_signed`]).
    HouseOnly,
    /// As [`Far::HouseOnly`], except these methods, by full path (`/pkg.Service/Method`), which answer any far caller
    /// the plane's other rules admit.
    Named(&'static [&'static str]),
}

impl Far {
    /// Whether a call to `path` on a connection judged `judged` may go on to the plane's other rules. Pure. A call no
    /// accept judged goes on, and the plane's next rule refuses it ([`api_admits`]'s `not-judged`), so a missing judgement
    /// is never a way round this one (E m/57801).
    ///
    /// # Errors
    /// [`FAR_CALLER_NOT_HOUSE`].
    pub fn admits(&self, judged: Option<&Judged>, path: &str) -> Result<(), &'static str> {
        let Some(far) = judged.filter(|j| j.role == Role::Carried) else { return Ok(()) };
        let named = match self {
            Far::HouseOnly => false,
            Far::Named(methods) => methods.contains(&path),
        };
        if named || house_signed(far).is_ok() { Ok(()) } else { Err(PlaneRefusal::FarCallerNotHouse.name()) }
    }
}

/// A call [`Far`] would refuse, as [`FarSaid`] counts it: which method, from where, why, and whom it claims to be.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub struct WouldRefuse {
    /// The method's full path, cut at [`FAR_SAID_PATH_MAX`] bytes: a far caller writes it.
    pub path: String,
    /// The node its preface named, when it sent one.
    pub node: Option<String>,
    /// Why it isn't a house product: [`house_signed`]'s refusal.
    pub why: &'static str,
    /// Its code identity's identifier and team, when the preface carries one.
    pub code: Option<String>,
    /// The lane its stamp claims: a claim, for whoever reads this to find it by.
    pub claim: Option<String>,
}

impl std::fmt::Display for WouldRefuse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let or = |said: &Option<String>| said.clone().unwrap_or_else(|| "none".to_owned());
        let WouldRefuse { path, node, why, code, claim } = self;
        write!(f, "{path} from node {} ({why}; code {}; claims {})", or(node), or(code), or(claim))
    }
}

/// How many distinct would-refuses [`FarSaid`] keeps: past it, a new one is counted only in its total.
pub const FAR_SAID_AT_MOST: usize = 256;
/// The longest path a [`WouldRefuse`] keeps, in bytes.
pub const FAR_SAID_PATH_MAX: usize = 128;

/// What a far rule at say would have refused (D m/59322, m/59341; E m/59342): each call counted and said, and admitted,
/// so a product turns its rule on only once a day's counts read clean. Kept in memory, bounded; a product reads it into
/// its Health or its metrics. Cheap to clone: every clone is the same counts.
#[derive(Clone, Debug, Default)]
pub struct FarSaid(Arc<std::sync::Mutex<Counts>>);

#[derive(Debug, Default)]
struct Counts {
    total: u64,
    by: BTreeMap<WouldRefuse, Kept>,
    /// Those past [`FAR_SAID_AT_MOST`], and when they were last said.
    more: Kept,
    /// How many were said.
    spoken: u64,
}

#[derive(Clone, Copy, Debug, Default)]
struct Kept {
    count: u64,
    said: Option<anemnez_clock::Mono>,
}

impl Kept {
    /// Count one at `now`, answering the count when it is to be said: its first, each tenfold, and at least once per
    /// [`FAR_SAID_EVERY`] while it goes on, so an hour with no line is an hour with none (M, on E m/59373: a day read
    /// from the log must not look clean because a caller passed its tenth).
    fn one(&mut self, now: Option<anemnez_clock::Mono>) -> Option<u64> {
        self.count = self.count.saturating_add(1);
        let due = match (now, self.said) {
            (Some(now), Some(said)) => now.saturating_since(said) >= FAR_SAID_EVERY,
            (Some(_), None) => true,
            (None, _) => false,
        };
        if !due && !said_at(self.count) {
            return None;
        }
        self.said = now;
        Some(self.count)
    }
}

/// The longest a would-refuse that goes on is silent in the log.
pub const FAR_SAID_EVERY: std::time::Duration = std::time::Duration::from_secs(60 * 60);
/// The Health part a plane with a far rule at say serves (E m/59373): serving, its detail the total and its top callers.
pub const FAR_SAID_PART: &str = "far/would-refuse";
/// How many callers [`FAR_SAID_PART`] names.
const FAR_SAID_TOP: usize = 3;

impl FarSaid {
    /// Every call that would have been refused since this was made.
    #[must_use]
    pub fn total(&self) -> u64 {
        self.0.lock().map_or(0, |counts| counts.total)
    }

    /// Each distinct one kept, with its count: at most [`FAR_SAID_AT_MOST`], whose counts may sum under the total.
    #[must_use]
    pub fn counts(&self) -> Vec<(WouldRefuse, u64)> {
        self.0.lock().map(|c| c.by.iter().map(|(one, kept)| (one.clone(), kept.count)).collect()).unwrap_or_default()
    }

    /// [`FAR_SAID_PART`]'s detail: the total and the callers most counted. In memory, for a glance: a product's restart
    /// starts it over, and the log is what says a day was clean.
    #[must_use]
    pub fn detail(&self) -> String {
        let mut counts = self.counts();
        counts.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        let top: Vec<String> = counts.iter().take(FAR_SAID_TOP).map(|(one, n)| format!("{n} {one}")).collect();
        let said = format!("at say: {} would have been refused since it started", self.total());
        if top.is_empty() { said } else { format!("{said}: {}", top.join("; ")) }
    }

    fn spoke(&self) {
        if let Ok(mut counts) = self.0.lock() {
            counts.spoken = counts.spoken.saturating_add(1);
        }
    }

    /// How many lines this has said.
    #[must_use]
    pub fn spoken(&self) -> u64 {
        self.0.lock().map_or(0, |counts| counts.spoken)
    }

    /// Count one at `now`, answering what to say of it, if anything is due.
    pub(crate) fn count(&self, one: WouldRefuse, now: Option<anemnez_clock::Mono>) -> Option<(u64, String)> {
        let mut counts = self.0.lock().ok()?;
        counts.total = counts.total.saturating_add(1);
        if !counts.by.contains_key(&one) && counts.by.len() >= FAR_SAID_AT_MOST {
            let n = counts.more.one(now)?;
            return Some((n, format!("callers past the {FAR_SAID_AT_MOST} kept, the latest {one}")));
        }
        let line = one.to_string();
        counts.by.entry(one).or_default().one(now).map(|n| (n, line))
    }
}

/// Whether a repeated would-refuse is said at its `n`th: 1, 10, 100 and each tenfold.
pub(crate) fn said_at(n: u64) -> bool {
    std::iter::successors(Some(1_u64), |p| p.checked_mul(10)).take_while(|p| *p <= n).any(|p| p == n)
}

/// A far rule and whether it refuses what it names, or says it.
#[derive(Clone)]
pub(crate) struct FarRule {
    pub(crate) far: Far,
    /// At say: what would be refused is counted here, and admitted.
    pub(crate) said: Option<FarSaid>,
    /// The Health board [`FAR_SAID_PART`] is served on, when [`serve`](crate::serve) serves the plane.
    pub(crate) board: Option<crate::health::Board>,
}

impl FarRule {
    /// The rule, its part served on `board` at say: at once, so a board with no part is a plane with no rule at say.
    pub(crate) fn on(self, board: &crate::health::Board) -> FarRule {
        let rule = FarRule { board: Some(board.clone()), ..self };
        rule.show();
        rule
    }

    fn show(&self) {
        if let (Some(board), Some(said)) = (&self.board, &self.said) {
            board.set_part(FAR_SAID_PART, anemnez_extension::health::State::Serving, &said.detail());
        }
    }
}

impl std::fmt::Debug for FarRule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FarRule").field("far", &self.far).field("at_say", &self.said.is_some()).finish_non_exhaustive()
    }
}

/// A path as [`WouldRefuse`] keeps it: whole, or cut at a character's edge.
fn kept_path(path: &str) -> String {
    let mut end = path.len().min(FAR_SAID_PATH_MAX);
    while !path.is_char_boundary(end) {
        end -= 1;
    }
    path[..end].to_owned()
}

impl FarRule {
    /// Whether the call goes on: [`Far::admits`], or at say, always, with what it would refuse counted and said.
    pub(super) fn admits(
        &self,
        request: &http::Request<BoxBody>,
        clock: Option<&anemnez_clock::Clock>,
    ) -> Result<(), &'static str> {
        let judged = request.extensions().get::<Judged>();
        let path = request.uri().path();
        let Err(name) = self.far.admits(judged, path) else { return Ok(()) };
        let Some(said) = &self.said else { return Err(name) };
        let preface = judged.and_then(|j| j.carried.as_ref());
        let stamp = request.headers().get(STAMP_METADATA_KEY).map(|v| stamp_bytes(v.as_bytes()));
        let one = WouldRefuse {
            path: kept_path(path),
            node: preface.map(|p| p.node.clone()),
            why: judged.and_then(|j| house_signed(j).err()).unwrap_or(name),
            code: preface.and_then(|p| p.code.as_ref()).map(|c| format!("{} {}", c.team, c.identifier)),
            claim: stamp.and_then(|bytes| Stamp::from_metadata(&bytes).claimed_lane().map(str::to_owned)),
        };
        if let Some((n, line)) = said.count(one, clock.map(anemnez_clock::Clock::now_mono)) {
            said.spoke();
            tracing::warn!(count = n, "far rule at say: {name} would refuse {line}: admitted");
            self.show();
        }
        Ok(())
    }
}

/// Whether a carried call to a plane with no far rule is refused ([`REMOTE_PLANE_NO_FAR_RULE`]) or counted and admitted:
/// the one flag every path that decides reads (D m/83077 say-then-enforce-by-value). Said first (2c5767d69253), and
/// enforced from this head, trained on a read across every placed instance on every host that showed no count in a
/// day (MB14-M3 by M, the Studio, MB16 and MB14M1 by P m/95114, 2026-12-14T19:37Z; quoted in its commit).
pub const NO_FAR_RULE_ENFORCED: bool = true;

/// The Health part a plane with no far rule serves: degraded once a carried call has reached it, so its owner sees it
/// (D m/83077 said-reaches-owner), serving while none has.
pub const NO_FAR_RULE_PART: &str = "far/no-rule";

/// What a plane with no far rule does with a carried call (ergon:M/remote-plane-one-authorize): refuses it by name once
/// [`NO_FAR_RULE_ENFORCED`], and until then counts it, says it and admits it. A local call is never read here.
#[derive(Clone)]
pub(crate) struct Unruled {
    said: FarSaid,
    board: Option<crate::health::Board>,
    enforced: bool,
}

impl std::fmt::Debug for Unruled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Unruled")
            .field("enforced", &self.enforced)
            .field("total", &self.said.total())
            .finish_non_exhaustive()
    }
}

impl Default for Unruled {
    fn default() -> Unruled {
        Unruled { said: FarSaid::default(), board: None, enforced: NO_FAR_RULE_ENFORCED }
    }
}

impl Unruled {
    /// The same, refusing (`true`) or counting: rows drive both sides of [`NO_FAR_RULE_ENFORCED`].
    #[cfg(test)]
    pub(crate) fn enforcing(self, enforced: bool) -> Unruled {
        Unruled { enforced, ..self }
    }

    /// Its part served on `board` at once: a plane with no far rule shows it, whether or not a carried call came.
    pub(crate) fn on(self, board: &crate::health::Board) -> Unruled {
        let unruled = Unruled { board: Some(board.clone()), ..self };
        unruled.show();
        unruled
    }

    fn show(&self) {
        let Some(board) = &self.board else { return };
        let total = self.said.total();
        if total == 0 {
            let detail = "no far rule: no call carried from another host has reached it";
            board.set_part(NO_FAR_RULE_PART, anemnez_extension::health::State::Serving, detail);
            return;
        }
        let mut counts = self.said.counts();
        counts.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        let top: Vec<String> = counts.iter().take(FAR_SAID_TOP).map(|(one, n)| format!("{n} {one}")).collect();
        let detail = format!(
            "{REMOTE_PLANE_NO_FAR_RULE}: {total} carried calls reached a plane with no far rule{}; set ApiFaces::far \
             (Far::HouseOnly for a house product): {}",
            if self.enforced { ", refused" } else { " and were admitted, which enforcement will refuse" },
            top.join("; ")
        );
        board.set_part(NO_FAR_RULE_PART, anemnez_extension::health::State::Degraded, &detail);
    }

    /// Whether the call goes on: a local one always; a carried one refused once enforced, else counted, said and
    /// admitted.
    pub(super) fn admits(
        &self,
        request: &http::Request<BoxBody>,
        clock: Option<&anemnez_clock::Clock>,
    ) -> Result<(), &'static str> {
        let judged = request.extensions().get::<Judged>();
        let Some(far) = judged.filter(|j| j.role == Role::Carried) else { return Ok(()) };
        let name = PlaneRefusal::RemotePlaneNoFarRule.name();
        let path = request.uri().path();
        let preface = far.carried.as_ref();
        let stamp = request.headers().get(STAMP_METADATA_KEY).map(|v| stamp_bytes(v.as_bytes()));
        let one = WouldRefuse {
            path: kept_path(path),
            node: preface.map(|p| p.node.clone()),
            why: name,
            code: preface.and_then(|p| p.code.as_ref()).map(|c| format!("{} {}", c.team, c.identifier)),
            claim: stamp.and_then(|bytes| Stamp::from_metadata(&bytes).claimed_lane().map(str::to_owned)),
        };
        let said = self.said.count(one, clock.map(anemnez_clock::Clock::now_mono));
        if let Some((n, line)) = said {
            self.said.spoke();
            if self.enforced {
                tracing::warn!(count = n, "{name}: refused {line}");
            } else {
                tracing::warn!(count = n, "{name}: {line}: admitted, which enforcement will refuse");
            }
            // Shown only when a line is due (its first, each tenfold, hourly), as the far rule's say mode does: a busy
            // plane never pays the part's sort per call (E's should show-only-when-said, m/83164).
            self.show();
        }
        if self.enforced { Err(name) } else { Ok(()) }
    }
}
