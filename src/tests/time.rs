//! The time in which a test lives. It stands still until somebody sleeps, so a test gets the same
//! result on a machine that is busy with something else.

use std::cell::Cell;
use std::ops::Add;
use std::ops::Sub;
use std::sync::LazyLock;
use std::thread;
use std::time;
use std::time::Duration;

/// When everything begins. There has to be some time before that, as in the real world.
const START: Duration = Duration::from_secs(3600);

thread_local! {
    /// How late it is, or nothing if this test has to do with the time of the real world
    // It is `const` already, but clippy does not see that on this target
    #[allow(clippy::missing_const_for_thread_local)]
    static NOW: Cell<Option<Duration>> = const { Cell::new(Some(START)) };
}

/// The rest of this test has to wait for something real
pub fn wait_for_real() {
    NOW.set(None);
}

pub fn sleep(time: Duration) {
    match NOW.get() {
        Some(now) => NOW.set(Some(now + time)),
        None => thread::sleep(time),
    }
}

/// Stands in for that of the standard library
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Instant(Duration);

impl Instant {
    pub fn now() -> Self {
        static REAL: LazyLock<time::Instant> = LazyLock::new(time::Instant::now);
        Self(NOW.get().unwrap_or_else(|| START + REAL.elapsed()))
    }

    pub fn elapsed(self) -> Duration {
        Self::now() - self
    }

    /// The time since the last moment that is a multiple of this one
    pub fn since_last(self, period: Duration) -> Duration {
        Duration::from_nanos((self.0.as_nanos() % period.as_nanos()) as u64)
    }

    pub fn checked_sub(self, time: Duration) -> Option<Self> {
        self.0.checked_sub(time).map(Self)
    }

    pub fn saturating_duration_since(self, earlier: Self) -> Duration {
        self.0.saturating_sub(earlier.0)
    }
}

impl Sub for Instant {
    type Output = Duration;

    fn sub(self, earlier: Self) -> Duration {
        self.0 - earlier.0
    }
}

impl Add<Duration> for Instant {
    type Output = Self;

    fn add(self, time: Duration) -> Self {
        Self(self.0 + time)
    }
}
