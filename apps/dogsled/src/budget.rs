//! One monotonic command deadline, shared by transport and lock acquisition.

use crate::error::{Error, Result};
use nix::time::ClockId;
use std::time::{Duration, Instant};

pub const CALL_LIMIT: Duration = Duration::from_secs(30);
pub const SETUP_LIMIT: Duration = Duration::from_mins(10);

/// A point on a monotonic clock that keeps counting while the machine sleeps. `Instant`
/// stops in sleep on Darwin (`CLOCK_UPTIME_RAW`), so a deadline set before a sleep runs on
/// for hours on a Mac that wakes for seconds at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Moment(Duration);

#[cfg(target_os = "linux")]
const SLEEP_COUNTING: ClockId = ClockId::CLOCK_BOOTTIME;
/// Darwin's `CLOCK_MONOTONIC` counts sleep; its `CLOCK_UPTIME_RAW` does not.
#[cfg(not(target_os = "linux"))]
const SLEEP_COUNTING: ClockId = ClockId::CLOCK_MONOTONIC;

impl Moment {
    pub fn now() -> Self {
        // A kernel either has the clock or refuses it on every call. Without it, deadlines
        // fall back to the clock `Instant` reads.
        static ORIGIN: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
        Self(
            nix::time::clock_gettime(SLEEP_COUNTING)
                .map_or_else(|_| ORIGIN.elapsed(), Duration::from),
        )
    }

    pub fn saturating_duration_since(self, earlier: Self) -> Duration {
        self.0.saturating_sub(earlier.0)
    }
}

impl std::ops::Add<Duration> for Moment {
    type Output = Self;

    fn add(self, duration: Duration) -> Self {
        Self(self.0.saturating_add(duration))
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Budget {
    pub deadline: Option<Moment>,
}

impl Budget {
    pub fn until(deadline: Moment) -> Self {
        Self {
            deadline: Some(deadline),
        }
    }

    pub fn remaining(self, operation: &str) -> Result<Duration> {
        self.with_limit(operation, CALL_LIMIT)
    }

    pub fn with_limit(self, operation: &str, limit: Duration) -> Result<Duration> {
        let remaining = self.deadline.map_or(limit, |end| {
            end.saturating_duration_since(Moment::now()).min(limit)
        });
        if remaining.is_zero() {
            Err(Error::Deadline(operation.into()))
        } else {
            Ok(remaining)
        }
    }

    pub fn pause(self) -> Result<()> {
        std::thread::sleep(self.remaining("wait")?.min(Duration::from_millis(100)));
        Ok(())
    }
}
