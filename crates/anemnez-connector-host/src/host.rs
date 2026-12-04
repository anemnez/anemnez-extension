//! What every machine host in this crate shares (rule 2: one implementation): the wake, armed at an absolute instant,
//! and the random draws a kernel takes as an argument.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::time::Duration;

use anemnez_clock::{Clock, Host, Mono};

/// The Mono instant a machine's Host deadline falls at, read with the Host now it is measured from. A duration armed
/// later would move the wake by however far the clock went in between (a ManualClock advance, or a host's own delay).
pub(crate) fn wake_at(clock: &Clock, deadline: Option<Host>) -> Option<Mono> {
    deadline.map(|at| {
        let (mono, host) = (clock.now_mono(), clock.now_host());
        mono + Duration::from_nanos(at.nanos().saturating_sub(host.nanos()))
    })
}

/// Sleep until `wake`, or forever when there is none.
pub(crate) async fn sleep_for(clock: &Clock, wake: Option<Mono>) {
    match wake {
        Some(at) => clock.sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// The host's random draws for a machine's backoff jitter (the kernel takes randomness as an argument).
#[derive(Default)]
pub(crate) struct Draws {
    n: u64,
    seed: RandomState,
}

impl Draws {
    pub(crate) fn next(&mut self) -> u32 {
        self.n += 1;
        #[expect(clippy::cast_possible_truncation, reason = "a draw is any 32 bits of the hash")]
        let draw = self.seed.hash_one(self.n) as u32;
        draw
    }
}
