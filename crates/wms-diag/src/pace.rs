// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Fitting the server to the machine it runs on, so a small one (a Raspberry Pi 3, an old mini PC) stays
//! responsive. It does three things:
//!
//! * says how small the machine is ([`MachineClass`]), from its processors and memory;
//! * says how much memory the server may use for caches and how many helper programs may run at once
//!   ([`Pace::tuning`], [`Pace::slots`]);
//! * holds background work back while someone's stream is being converted ([`Pace::yield_to_people`]).
//!
//! Work that nobody is waiting for says so with [`Priority::Background`]. Everything else is left alone: a
//! person pressing play never waits here. Nothing here polls: waiting ends when a stream ends, when the
//! longest wait is over or when the work is cancelled.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use tokio::sync::Notify;

/// How much machine there is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MachineClass {
    /// A Raspberry Pi 3 or the like: up to 1.5 GB of memory, or one or two processors with up to 2 GB.
    Tiny,
    /// An old mini PC or a Pi 4: up to four processors or up to 4 GB.
    Small,
    /// Anything larger. Nothing is held back.
    Roomy,
}

impl MachineClass {
    /// The class a person named (`tiny`, `small`, `roomy` or `large`, any case); anything else is `None`, which
    /// keeps the measured class.
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_lowercase().as_str() {
            "tiny" => Some(Self::Tiny),
            "small" => Some(Self::Small),
            "roomy" | "large" => Some(Self::Roomy),
            _ => None,
        }
    }

    /// The class in words: `tiny`, `small` or `roomy`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tiny => "tiny",
            Self::Small => "small",
            Self::Roomy => "roomy",
        }
    }
}

impl std::fmt::Display for MachineClass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Says what class a machine with these processors and this much memory is. Memory of 0 is "not known", and
/// then the processors alone decide.
pub fn classify(cores: usize, memory_mb: u64) -> MachineClass {
    let known = memory_mb > 0;
    if (known && memory_mb <= 1536) || (known && memory_mb <= 2048 && cores <= 2) || cores <= 1 {
        MachineClass::Tiny
    } else if (known && memory_mb <= 4096) || cores <= 4 {
        MachineClass::Small
    } else {
        MachineClass::Roomy
    }
}

/// The smaller of the machine's memory and the limit its container was given, in megabytes: a NAS with 8 GB that
/// gives this container 1 GB is a 1 GB machine.
pub fn machine_memory_mb(total_mb: u64, limit_bytes: u64) -> u64 {
    let limit_mb = limit_bytes >> 20;
    if limit_mb > 0 && (total_mb == 0 || limit_mb < total_mb) { limit_mb } else { total_mb }
}

/// The memory limit Linux control groups put on this process (Docker's `--memory`, a systemd `MemoryMax`) in
/// bytes; 0 for none, or anywhere else.
pub fn container_limit() -> u64 {
    for p in ["/sys/fs/cgroup/memory.max", "/sys/fs/cgroup/memory/memory.limit_in_bytes"] {
        if let Ok(text) = std::fs::read_to_string(p) {
            return parse_cgroup_limit(&text);
        }
    }
    0
}

/// Reads a control group's memory limit file: `max`, or version 1's number near the largest there is, mean none.
pub fn parse_cgroup_limit(text: &str) -> u64 {
    match text.trim().parse::<u64>() {
        Ok(n) if n > 0 && n < (1 << 60) => n,
        _ => 0,
    }
}

/// A sort of work that is limited to so many at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A program reading a file's details.
    Probes,
    /// A program making a small picture.
    Thumbs,
}

/// How many of a kind may run at once on a machine of this class with this many processors. Each is a process of
/// its own, with tens of megabytes of memory and a processor to itself for as long as it runs.
pub fn slots(kind: Kind, class: MachineClass, cores: usize) -> usize {
    match (kind, class) {
        (Kind::Probes, MachineClass::Tiny) => 2,
        (Kind::Probes, MachineClass::Small) => cores.clamp(2, 4),
        (Kind::Probes, MachineClass::Roomy) => cores.max(4),
        (Kind::Thumbs, MachineClass::Tiny) => 1,
        (Kind::Thumbs, MachineClass::Small) => (cores / 2).clamp(1, 2),
        (Kind::Thumbs, MachineClass::Roomy) => (cores / 2).clamp(1, 3),
    }
}

/// What was chosen for this machine, for the log and for the server's caches.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Tuning {
    /// The machine's class.
    pub class: MachineClass,
    /// Processors the server may use.
    pub cores: usize,
    /// Memory the machine (or its container) has, in megabytes; 0 when not known.
    pub memory_mb: u64,
    /// The most memory the server should hold for its own caches, in bytes; `None` on a roomy machine.
    pub memory_ceiling: Option<u64>,
    /// Probe programs at once.
    pub probe_slots: usize,
    /// Thumbnail programs at once.
    pub thumb_slots: usize,
}

impl Tuning {
    /// One line saying what was chosen, for the log.
    pub fn describe(&self) -> String {
        let mem = if self.memory_mb > 0 {
            format!("{} MB of memory", self.memory_mb)
        } else {
            "memory not known".to_string()
        };
        let ceiling = match self.memory_ceiling {
            Some(b) => format!("the server's own caches kept within {} MB", b >> 20),
            None => "nothing held back".to_string(),
        };
        format!(
            "This is a {} machine ({} processors, {mem}): {ceiling}, {} probes and {} thumbnails at once",
            self.class, self.cores, self.probe_slots, self.thumb_slots
        )
    }
}

/// The memory ceiling for the server's caches: a share of the machine's memory, leaving the rest to FFmpeg, the
/// system's file cache (which is what makes playing a file smooth) and everything else that runs there. A roomy
/// machine gets none.
pub fn memory_ceiling(class: MachineClass, memory_mb: u64) -> Option<u64> {
    const MB: u64 = 1 << 20;
    match class {
        MachineClass::Tiny => {
            Some(if memory_mb > 0 { (memory_mb * MB / 4).clamp(128 * MB, 384 * MB) } else { 192 * MB })
        }
        MachineClass::Small => {
            Some(if memory_mb > 0 { (memory_mb * MB / 4).clamp(256 * MB, 1024 * MB) } else { 512 * MB })
        }
        MachineClass::Roomy => None,
    }
}

/// Whether work is for a person who is waiting or is background work nobody waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    /// Someone is waiting: never held back.
    Person,
    /// A scan, a refresh, a tidy-up: gives way to streams on small machines.
    Background,
}

/// The work was cancelled while it waited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the work was cancelled while it waited its turn")]
pub struct Cancelled;

/// Keeps the machine marked busy while it lives: hold one while a stream is being converted.
#[derive(Debug)]
pub struct BusyGuard {
    busy: Arc<Busy>,
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        if self.busy.count.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.busy.changed.notify_waiters();
        }
    }
}

#[derive(Debug, Default)]
struct Busy {
    count: AtomicUsize,
    changed: Notify,
}

/// The machine's class, what was chosen for it and the gate background work waits at.
#[derive(Debug, Clone)]
pub struct Pace {
    class: MachineClass,
    measured: MachineClass,
    cores: usize,
    memory_mb: u64,
    busy: Arc<Busy>,
    stats: Arc<Stats>,
    max_wait: Option<Duration>,
}

#[derive(Debug, Default)]
struct Stats {
    times: AtomicU64,
    nanos: AtomicU64,
}

impl Pace {
    /// Measures this machine (processors, memory, a container's limits). `forced` is the class from the
    /// `WITTY_MACHINE` setting, which wins over the measured one.
    pub fn new(forced: Option<MachineClass>) -> Self {
        // Nothing is known of the memory of a system that can't be asked.
        let memory = sysinfo::System::new().map_or(0, |mut sys| {
            sys.refresh_memory();
            sys.total_memory()
        });
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        Self::with_machine(forced, cores, machine_memory_mb(memory >> 20, container_limit()))
    }

    /// A pace for a machine with these processors and this much memory, which tests and tools can name.
    pub fn with_machine(forced: Option<MachineClass>, cores: usize, memory_mb: u64) -> Self {
        let cores = cores.max(1);
        let measured = classify(cores, memory_mb);
        Self {
            class: forced.unwrap_or(measured),
            measured,
            cores,
            memory_mb,
            busy: Arc::new(Busy::default()),
            stats: Arc::new(Stats::default()),
            max_wait: None,
        }
    }

    /// Changes the longest a piece of background work is held back (for tests; the class decides otherwise).
    pub fn with_max_wait(mut self, wait: Duration) -> Self {
        self.max_wait = Some(wait);
        self
    }

    /// This machine's class.
    pub fn class(&self) -> MachineClass {
        self.class
    }

    /// The class the machine measured as, whatever was forced.
    pub fn measured_class(&self) -> MachineClass {
        self.measured
    }

    /// Processors the server may use.
    pub fn cores(&self) -> usize {
        self.cores
    }

    /// How many of a kind of helper program may run at once.
    pub fn slots(&self, kind: Kind) -> usize {
        slots(kind, self.class, self.cores)
    }

    /// What was chosen for this machine.
    pub fn tuning(&self) -> Tuning {
        Tuning {
            class: self.class,
            cores: self.cores,
            memory_mb: self.memory_mb,
            memory_ceiling: memory_ceiling(self.class, self.memory_mb),
            probe_slots: self.slots(Kind::Probes),
            thumb_slots: self.slots(Kind::Thumbs),
        }
    }

    /// Writes the line saying what was chosen to the log.
    pub fn log_tuning(&self) {
        let t = self.tuning();
        if self.class != self.measured {
            tracing::info!("{} (set by hand; measured as {})", t.describe(), self.measured);
        } else {
            tracing::info!("{}", t.describe());
        }
    }

    /// Says a stream is being converted until the guard is dropped.
    pub fn stream_busy(&self) -> BusyGuard {
        self.busy.count.fetch_add(1, Ordering::SeqCst);
        BusyGuard { busy: Arc::clone(&self.busy) }
    }

    /// True while someone's stream is being converted.
    pub fn is_busy(&self) -> bool {
        self.busy.count.load(Ordering::SeqCst) > 0
    }

    fn longest_wait(&self) -> Option<Duration> {
        match self.class {
            MachineClass::Roomy => None,
            MachineClass::Tiny => Some(self.max_wait.unwrap_or(Duration::from_secs(20))),
            MachineClass::Small => Some(self.max_wait.unwrap_or(Duration::from_secs(5))),
        }
    }

    /// Called by background work before each piece of it: a file to probe, a picture to fetch. On a small machine
    /// it waits while someone's stream is being converted, so the scan does not take the processor a film needs.
    /// It never waits for ever: after a while one piece goes through, so a scan started during a long film still
    /// finishes, slowly. People's own work and roomy machines return at once. `cancel` ends the wait early with
    /// [`Cancelled`]; pass `std::future::pending()` to never cancel. Dropping the future also stops it.
    pub async fn yield_to_people(&self, priority: Priority, cancel: impl Future<Output = ()>) -> Result<(), Cancelled> {
        let mut cancel = std::pin::pin!(cancel);
        let already = std::future::poll_fn(|cx| std::task::Poll::Ready(cancel.as_mut().poll(cx).is_ready())).await;
        if already {
            return Err(Cancelled);
        }
        let Some(limit) = self.longest_wait() else { return Ok(()) };
        if priority == Priority::Person || !self.is_busy() {
            return Ok(());
        }
        let start = Instant::now();
        let deadline = tokio::time::Instant::now() + limit;
        let result = loop {
            let changed = self.busy.changed.notified();
            let mut changed = std::pin::pin!(changed);
            changed.as_mut().enable();
            if !self.is_busy() {
                break Ok(());
            }
            tokio::select! {
                biased;
                () = &mut cancel => break Err(Cancelled),
                () = &mut changed => {}
                () = tokio::time::sleep_until(deadline) => break Ok(()),
            }
        };
        self.stats.times.fetch_add(1, Ordering::Relaxed);
        self.stats.nanos.fetch_add(u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX), Ordering::Relaxed);
        result
    }

    /// How often background work has been held back since this pace was made, and for how long in all.
    pub fn stats(&self) -> (u64, Duration) {
        (self.stats.times.load(Ordering::Relaxed), Duration::from_nanos(self.stats.nanos.load(Ordering::Relaxed)))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::unwrap_in_result)]
mod tests {
    use super::*;
    use std::future::pending;

    #[test]
    fn classify_machines() {
        use MachineClass::*;
        for (name, cores, mem, want) in [
            ("Raspberry Pi 3 (4 cores, 1 GB)", 4, 926, Tiny),
            ("Pi Zero 2 (4 cores, 512 MB)", 4, 427, Tiny),
            ("an old dual-core Celeron with 2 GB", 2, 1900, Tiny),
            ("a Celeron J1900 mini PC (4 cores, 4 GB)", 4, 3840, Small),
            ("Raspberry Pi 4 with 8 GB", 4, 7800, Small),
            ("a dual-core with 8 GB", 2, 7900, Small),
            ("a NAS that gives its container 1 GB", 8, 1024, Tiny),
            ("an N100 with 16 GB", 4, 15900, Small),
            ("a desktop (8 cores, 16 GB)", 8, 16000, Roomy),
            ("memory unknown, 4 cores", 4, 0, Small),
            ("memory unknown, 12 cores", 12, 0, Roomy),
            ("memory unknown, 1 core", 1, 0, Tiny),
        ] {
            assert_eq!(classify(cores, mem), want, "{name}");
        }
    }

    #[test]
    fn the_machine_setting_is_parsed() {
        assert_eq!(MachineClass::parse(" Tiny "), Some(MachineClass::Tiny));
        assert_eq!(MachineClass::parse("small"), Some(MachineClass::Small));
        assert_eq!(MachineClass::parse("ROOMY"), Some(MachineClass::Roomy));
        assert_eq!(MachineClass::parse("large"), Some(MachineClass::Roomy));
        assert_eq!(MachineClass::parse("huge"), None);
        assert_eq!(MachineClass::parse(""), None);
        let p = Pace::with_machine(Some(MachineClass::Tiny), 16, 32000);
        assert_eq!((p.class(), p.measured_class()), (MachineClass::Tiny, MachineClass::Roomy));
        assert_eq!(Pace::with_machine(None, 16, 32000).class(), MachineClass::Roomy);
    }

    #[test]
    fn a_containers_limit_counts() {
        assert_eq!(machine_memory_mb(8192, 1 << 30), 1024);
        assert_eq!(machine_memory_mb(2048, 0), 2048);
        assert_eq!(machine_memory_mb(2048, 64 << 30), 2048);
        assert_eq!(machine_memory_mb(0, 512 << 20), 512);
        assert_eq!(parse_cgroup_limit("max\n"), 0);
        assert_eq!(parse_cgroup_limit("9223372036854771712"), 0);
        assert_eq!(parse_cgroup_limit("1073741824\n"), 1 << 30);
    }

    #[test]
    fn slots_fit_the_machine() {
        use MachineClass::*;
        for (class, cores, probes, thumbs) in
            [(Tiny, 4, 2, 1), (Tiny, 1, 2, 1), (Small, 2, 2, 1), (Small, 4, 4, 2), (Roomy, 8, 8, 3), (Roomy, 16, 16, 3)]
        {
            assert_eq!(
                (slots(Kind::Probes, class, cores), slots(Kind::Thumbs, class, cores)),
                (probes, thumbs),
                "{class} with {cores} cores"
            );
        }
    }

    #[test]
    fn tuning_leaves_room_for_the_rest() {
        use MachineClass::*;
        const MB: u64 = 1 << 20;
        for (class, mem, want) in [
            (Tiny, 926, Some(231)),
            (Tiny, 427, Some(128)),
            (Tiny, 0, Some(192)),
            (Small, 3840, Some(960)),
            (Small, 15900, Some(1024)),
            (Roomy, 32000, None),
        ] {
            assert_eq!(memory_ceiling(class, mem).map(|b| b / MB), want, "{class} with {mem} MB");
        }
        let t = Pace::with_machine(None, 4, 926).tuning();
        assert!(t.describe().contains("tiny machine") && t.describe().contains("231 MB"));
    }

    fn quick(class: MachineClass, wait: Duration) -> Pace {
        Pace::with_machine(Some(class), 4, 4000).with_max_wait(wait)
    }

    #[tokio::test]
    async fn yield_waits_for_a_stream_on_a_small_machine() {
        let p = quick(MachineClass::Tiny, Duration::from_secs(5));
        let guard = p.stream_busy();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(60)).await;
            drop(guard);
        });
        let start = Instant::now();
        p.yield_to_people(Priority::Background, pending()).await.unwrap();
        let took = start.elapsed();
        assert!(took >= Duration::from_millis(50) && took < Duration::from_secs(2), "{took:?}");
        let (n, waited) = p.stats();
        assert!(n == 1 && waited > Duration::ZERO);
    }

    #[tokio::test]
    async fn yield_never_holds_a_person_up() {
        let p = quick(MachineClass::Tiny, Duration::from_secs(5));
        let _busy = p.stream_busy();
        let start = Instant::now();
        p.yield_to_people(Priority::Person, pending()).await.unwrap();
        assert!(start.elapsed() < Duration::from_millis(500));
    }

    #[tokio::test]
    async fn yield_lets_work_trickle_through() {
        let p = quick(MachineClass::Small, Duration::from_millis(40));
        let _busy = p.stream_busy(); // a film that never ends
        let start = Instant::now();
        p.yield_to_people(Priority::Background, pending()).await.unwrap();
        let took = start.elapsed();
        assert!(took >= Duration::from_millis(30) && took < Duration::from_secs(2), "{took:?}");
    }

    #[tokio::test]
    async fn yield_on_a_roomy_machine_does_nothing() {
        let p = quick(MachineClass::Roomy, Duration::from_secs(5));
        let _busy = p.stream_busy();
        let start = Instant::now();
        p.yield_to_people(Priority::Background, pending()).await.unwrap();
        assert!(start.elapsed() < Duration::from_millis(500));
    }

    #[tokio::test]
    async fn yield_stops_with_its_cancellation() {
        let p = quick(MachineClass::Tiny, Duration::from_secs(5));
        let _busy = p.stream_busy();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            let _ = tx.send(());
        });
        let r = p
            .yield_to_people(Priority::Background, async {
                let _ = rx.await;
            })
            .await;
        assert_eq!(r, Err(Cancelled));
        // Already cancelled: no waiting at all, even for a person.
        let r = p.yield_to_people(Priority::Person, std::future::ready(())).await;
        assert_eq!(r, Err(Cancelled));
    }

    #[tokio::test]
    async fn a_stream_that_ended_before_the_wait_lets_work_through() {
        let p = quick(MachineClass::Tiny, Duration::from_secs(5));
        drop(p.stream_busy());
        assert!(!p.is_busy());
        p.yield_to_people(Priority::Background, pending()).await.unwrap();
        assert_eq!(p.stats().0, 0);
    }
}
