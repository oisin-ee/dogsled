//! Bounded, service-local observation timings. No observation payload enters the log.

use crate::service::wake;
use nix::time::ClockId;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::time::{Duration, Instant};

pub(crate) type Phases = Vec<(&'static str, Duration)>;

pub(crate) fn measure<T>(
    phases: &mut Phases,
    name: &'static str,
    operation: impl FnOnce() -> T,
) -> T {
    let started = Instant::now();
    let result = operation();
    phases.push((name, started.elapsed()));
    result
}

/// The wall time and the CPU time of the calling thread that one operation used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cost {
    pub(crate) wall: Duration,
    pub(crate) cpu: Option<Duration>,
}

/// Run `operation` and measure it. Threads and processes that it starts are not counted.
pub(crate) fn cost<T>(operation: impl FnOnce() -> T) -> (T, Cost) {
    let started = Instant::now();
    let cpu = clock(ClockId::CLOCK_THREAD_CPUTIME_ID);
    let result = operation();
    let cost = Cost {
        wall: started.elapsed(),
        cpu: spent(clock(ClockId::CLOCK_THREAD_CPUTIME_ID), cpu),
    };
    (result, cost)
}

/// The CPU time of this process (every thread, including ended ones) and of the calling
/// thread. A clock that cannot be read is `None`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cpu {
    pub(crate) process: Option<Duration>,
    pub(crate) thread: Option<Duration>,
}

impl Cpu {
    pub(crate) fn now() -> Self {
        Self {
            process: clock(ClockId::CLOCK_PROCESS_CPUTIME_ID),
            thread: clock(ClockId::CLOCK_THREAD_CPUTIME_ID),
        }
    }
}

/// The global allocator's heap: the bytes the service holds, and the allocator's pages in
/// physical memory. Memory that the system allocator serves, such as SQLite's, is not counted.
/// A figure that cannot be read is `None`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Heap {
    pub(crate) allocated: Option<usize>,
    pub(crate) resident: Option<usize>,
}

impl Heap {
    pub(crate) fn now() -> Self {
        // jemalloc refreshes these counters only when its epoch advances.
        if tikv_jemalloc_ctl::epoch::advance().is_err() {
            return Self::default();
        }
        Self {
            allocated: tikv_jemalloc_ctl::stats::allocated::read().ok(),
            resident: tikv_jemalloc_ctl::stats::resident::read().ok(),
        }
    }
}

fn clock(id: ClockId) -> Option<Duration> {
    nix::time::clock_gettime(id).ok().map(Duration::from)
}

fn spent(end: Option<Duration>, start: Option<Duration>) -> Option<Duration> {
    end.zip(start).map(|(end, start)| end.saturating_sub(start))
}

fn millis(duration: Option<Duration>) -> String {
    duration.map_or_else(|| "-".into(), |duration| duration.as_millis().to_string())
}

fn mebibytes(bytes: Option<usize>) -> String {
    bytes.map_or_else(|| "-".into(), |bytes| (bytes >> 20).to_string())
}

const WINDOW: Duration = Duration::from_secs(60);
pub(crate) const SCHEDULED: u8 = 32;
const DOMAINS: [(&str, u8); 6] = [
    ("ledger", wake::LEDGER),
    ("local", wake::LOCAL & !wake::LEDGER),
    ("peers", wake::PEERS),
    ("branches", wake::BRANCHES),
    ("details", wake::DETAILS),
    ("scheduled", SCHEDULED),
];

#[derive(Debug, Default)]
struct Phase {
    count: u64,
    total: Duration,
    max: Duration,
}

#[derive(Debug, Default)]
struct Lane {
    count: u64,
    wall: Duration,
    cpu: Option<Duration>,
}

#[derive(Debug)]
pub(crate) struct PassTimings {
    started: Instant,
    passes: u64,
    wakes: [u64; DOMAINS.len()],
    phases: BTreeMap<&'static str, Phase>,
    lanes: BTreeMap<&'static str, Lane>,
    cpu: Option<Cpu>,
}

impl Default for PassTimings {
    fn default() -> Self {
        Self::new(Instant::now())
    }
}

impl PassTimings {
    fn new(started: Instant) -> Self {
        Self {
            started,
            passes: 0,
            wakes: [0; DOMAINS.len()],
            phases: BTreeMap::new(),
            lanes: BTreeMap::new(),
            cpu: None,
        }
    }

    /// One finished service lane pass. A lane whose CPU time was unreadable once reports none.
    pub(crate) fn lane(&mut self, name: &'static str, cost: Cost) {
        let lane = self.lanes.entry(name).or_insert_with(|| Lane {
            cpu: Some(Duration::ZERO),
            ..Lane::default()
        });
        lane.count = lane.count.saturating_add(1);
        lane.wall = lane.wall.saturating_add(cost.wall);
        lane.cpu = lane
            .cpu
            .zip(cost.cpu)
            .map(|(total, cpu)| total.saturating_add(cpu));
    }

    pub(crate) fn phase(&mut self, name: &'static str, elapsed: Duration) {
        let phase = self.phases.entry(name).or_default();
        phase.count = phase.count.saturating_add(1);
        phase.total = phase.total.saturating_add(elapsed);
        phase.max = phase.max.max(elapsed);
    }

    pub(crate) fn pass(&mut self, domains: u8) {
        self.passes = self.passes.saturating_add(1);
        for ((_, bit), count) in DOMAINS.iter().zip(&mut self.wakes) {
            if domains & bit != 0 {
                *count = count.saturating_add(1);
            }
        }
    }

    /// `cpu` is sampled on the main service thread, which runs the passes. The first sample
    /// starts the CPU count, so the first window counts CPU only from its first flush. `heap`
    /// is read once, when the window ends.
    pub(crate) fn flush(
        &mut self,
        now: Instant,
        cpu: Cpu,
        heap: impl FnOnce() -> Heap,
        mut write: impl FnMut(String),
    ) {
        let since = *self.cpu.get_or_insert(cpu);
        if now.saturating_duration_since(self.started) < WINDOW {
            return;
        }
        let heap = heap();
        let mut line = format!("dogsled serve timing: passes={} wakes", self.passes);
        for ((name, _), count) in DOMAINS.iter().zip(self.wakes) {
            let _ = write!(line, " {name}={count}");
        }
        let _ = write!(
            line,
            " cpu process={} main={}",
            millis(spent(cpu.process, since.process)),
            millis(spent(cpu.thread, since.thread)),
        );
        let _ = write!(
            line,
            " heap allocated={} resident={}",
            mebibytes(heap.allocated),
            mebibytes(heap.resident),
        );
        for (name, lane) in &self.lanes {
            let _ = write!(
                line,
                " lane {name}={}/{}/{}",
                lane.count,
                lane.wall.as_millis(),
                millis(lane.cpu),
            );
        }
        for (name, phase) in &self.phases {
            let _ = write!(
                line,
                " phase {name}={}/{}/{}",
                phase.count,
                phase.total.as_millis(),
                phase.max.as_millis(),
            );
        }
        write(line);
        self.started = now;
        self.passes = 0;
        self.wakes.fill(0);
        self.phases.clear();
        self.lanes.clear();
        self.cpu = Some(cpu);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_emits_once_after_sixty_seconds_and_resets() {
        let start = Instant::now();
        let mut timings = PassTimings::new(start);
        let mut lines = Vec::new();
        timings.pass(wake::LEDGER);
        timings.phase("collect", Duration::from_millis(12));
        timings.flush(
            start + Duration::from_nanos(59_999_999_999),
            Cpu::default(),
            Heap::default,
            |line| {
                lines.push(line);
            },
        );
        assert_eq!(lines.len(), 0);
        timings.flush(start + WINDOW, Cpu::default(), Heap::default, |line| {
            lines.push(line);
        });
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("passes=1"));
        assert!(lines[0].contains("phase collect=1/12/12"));
        timings.flush(start + WINDOW, Cpu::default(), Heap::default, |line| {
            lines.push(line);
        });
        timings.flush(
            start + WINDOW + Duration::from_secs(59),
            Cpu::default(),
            Heap::default,
            |line| {
                lines.push(line);
            },
        );
        assert_eq!(lines.len(), 1);
        timings.flush(start + WINDOW * 2, Cpu::default(), Heap::default, |line| {
            lines.push(line);
        });
        assert_eq!(lines.len(), 2);
        assert_eq!(
            lines[1],
            "dogsled serve timing: passes=0 wakes ledger=0 local=0 peers=0 branches=0 details=0 scheduled=0 cpu process=- main=- heap allocated=- resident=-"
        );
    }

    #[test]
    fn phase_counts_totals_and_max_are_independent() {
        let start = Instant::now();
        let mut timings = PassTimings::new(start);
        for millis in [7, 19, 4] {
            timings.phase("collect", Duration::from_millis(millis));
        }
        timings.phase("publish.replace", Duration::from_millis(3));
        let mut lines = Vec::new();
        timings.flush(start + WINDOW, Cpu::default(), Heap::default, |line| {
            lines.push(line);
        });
        assert_eq!(
            lines,
            [
                "dogsled serve timing: passes=0 wakes ledger=0 local=0 peers=0 branches=0 details=0 scheduled=0 cpu process=- main=- heap allocated=- resident=- phase collect=3/30/19 phase publish.replace=1/3/3"
            ]
        );
    }

    #[test]
    fn wake_domains_count_each_bit_not_the_composite_local_mask() {
        let start = Instant::now();
        let mut timings = PassTimings::new(start);
        timings.pass(wake::LEDGER);
        timings.pass(wake::LOCAL | wake::PEERS);
        timings.pass(wake::BRANCHES | wake::DETAILS);
        timings.pass(SCHEDULED);
        timings.pass(0);
        let mut lines = Vec::new();
        timings.flush(start + WINDOW, Cpu::default(), Heap::default, |line| {
            lines.push(line);
        });
        assert_eq!(
            lines,
            [
                "dogsled serve timing: passes=5 wakes ledger=2 local=1 peers=1 branches=1 details=1 scheduled=1 cpu process=- main=- heap allocated=- resident=-"
            ]
        );
    }

    #[test]
    fn delayed_flush_emits_no_backlog_and_only_static_phase_names() {
        let start = Instant::now();
        let mut timings = PassTimings::new(start);
        timings.pass(u8::MAX);
        timings.phase("activity.views", Duration::from_millis(2));
        let mut lines = Vec::new();
        timings.flush(start + WINDOW * 10, Cpu::default(), Heap::default, |line| {
            lines.push(line);
        });
        timings.flush(start + WINDOW * 10, Cpu::default(), Heap::default, |line| {
            lines.push(line);
        });
        assert_eq!(
            lines,
            [
                "dogsled serve timing: passes=1 wakes ledger=1 local=1 peers=1 branches=1 details=1 scheduled=1 cpu process=- main=- heap allocated=- resident=- phase activity.views=1/2/2"
            ]
        );
    }

    #[test]
    fn heap_reads_the_global_allocator() {
        let held = std::hint::black_box(vec![1_u8; 64 << 20]);
        let heap = Heap::now();
        assert!(heap.allocated.is_some_and(|bytes| bytes >= held.len()));
        assert!(heap.resident.is_some_and(|bytes| bytes >= held.len()));
        drop(held);
    }

    #[test]
    fn lanes_and_cpu_count_from_the_previous_flush() {
        let start = Instant::now();
        let mut timings = PassTimings::new(start);
        let cpu = |process, thread| Cpu {
            process: Some(Duration::from_millis(process)),
            thread: Some(Duration::from_millis(thread)),
        };
        let heap = |allocated, resident| {
            move || Heap {
                allocated: Some(allocated),
                resident: Some(resident),
            }
        };
        let mut lines = Vec::new();
        timings.flush(start, cpu(1_000, 400), heap(1, 2), |line| lines.push(line));
        let cost = |wall, cpu: Option<u64>| Cost {
            wall: Duration::from_millis(wall),
            cpu: cpu.map(Duration::from_millis),
        };
        timings.lane("children", cost(900, Some(300)));
        timings.lane("children", cost(100, Some(20)));
        timings.lane("inbox", cost(50, None));
        timings.flush(
            start + WINDOW,
            cpu(4_000, 1_400),
            heap(412 << 20, (690 << 20) + 1),
            |line| lines.push(line),
        );
        timings.lane("inbox", cost(5, Some(1)));
        timings.flush(
            start + WINDOW * 2,
            cpu(4_500, 1_500),
            Heap::default,
            |line| {
                lines.push(line);
            },
        );
        let prefix = "dogsled serve timing: passes=0 wakes ledger=0 local=0 peers=0 branches=0 details=0 scheduled=0";
        assert_eq!(
            lines,
            [
                format!(
                    "{prefix} cpu process=3000 main=1000 heap allocated=412 resident=690 lane children=2/1000/320 lane inbox=1/50/-"
                ),
                format!(
                    "{prefix} cpu process=500 main=100 heap allocated=- resident=- lane inbox=1/5/1"
                ),
            ]
        );
    }
}
