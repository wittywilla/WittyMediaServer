// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How small the machine is (LIB2-052), from its processors and memory, and how much background work it may run at once.
//!
//! A Raspberry Pi 3 or an old Celeron mini PC has to stay responsive while someone watches: the class decides how many
//! probes and thumbnail jobs run at once and whether conversions are held to 1080 lines. Each such job is a process of its
//! own, with tens of megabytes of memory and a processor to itself for as long as it runs.

use std::sync::OnceLock;

/// How much machine there is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Class {
    /// A Raspberry Pi 3 or the like: up to 1.5 GB of memory, or one or two processors with up to 2 GB, or one processor.
    Tiny,
    /// An old Celeron or Atom mini PC, a Pi 4 with 2 or 4 GB: up to 4 GB of memory, or up to four processors.
    Small,
    /// Anything larger. Nothing is held back.
    Roomy,
}

impl Class {
    /// `tiny`, `small` or `roomy`.
    pub fn name(self) -> &'static str {
        match self {
            Class::Tiny => "tiny",
            Class::Small => "small",
            Class::Roomy => "roomy",
        }
    }

    /// Tiny or small: conversions are held to 1080 lines.
    pub fn is_small(self) -> bool {
        self != Class::Roomy
    }
}

/// The largest memory (MB) of a tiny machine, whatever its processors.
pub const TINY_MEMORY_MB: i64 = 1536;
/// The largest memory (MB) of a tiny machine with at most [`TINY_CORES_WITH_2GB`] processors.
pub const TINY_MEMORY_WITH_FEW_CORES_MB: i64 = 2048;
/// The most processors of a tiny machine with up to 2 GB.
pub const TINY_CORES_WITH_2GB: usize = 2;
/// The largest memory (MB) of a small machine, whatever its processors.
pub const SMALL_MEMORY_MB: i64 = 4096;
/// The most processors of a small machine.
pub const SMALL_CORES: usize = 4;

/// What class a machine with these processors and this much memory is. Memory of 0 is "not known", and then the processors
/// alone decide.
///
/// Tiny: 1536 MB or less; or 2048 MB or less with two processors or fewer; or one processor. Small: 4096 MB or less, or four
/// processors or fewer. Roomy: anything else.
pub fn classify(cores: usize, memory_mb: i64) -> Class {
    let known = memory_mb > 0;
    if (known && memory_mb <= TINY_MEMORY_MB)
        || (known && memory_mb <= TINY_MEMORY_WITH_FEW_CORES_MB && cores <= TINY_CORES_WITH_2GB)
        || cores <= 1
    {
        Class::Tiny
    } else if (known && memory_mb <= SMALL_MEMORY_MB) || cores <= SMALL_CORES {
        Class::Small
    } else {
        Class::Roomy
    }
}

/// The smaller of the machine's memory and the limit its container was given (bytes; 0 for none): a NAS with 8 GB that gives
/// this container 1 GB is a 1 GB machine.
pub fn machine_memory_mb(total_mb: i64, limit_bytes: i64) -> i64 {
    let limit_mb = limit_bytes >> 20;
    if limit_mb > 0 && (total_mb == 0 || limit_mb < total_mb) {
        return limit_mb;
    }
    total_mb
}

/// The memory limit Linux control groups put on a process, from the text of the control file (`memory.max`, or version 1's
/// `memory.limit_in_bytes`): 0 for none, which `max` and a number near the largest there is both mean.
pub fn parse_cgroup_limit(text: &str) -> i64 {
    match text.trim().parse::<i64>() {
        Ok(n) if n > 0 && n < 1 << 60 => n,
        _ => 0,
    }
}

/// The total memory in MB from `/proc/meminfo`.
pub fn parse_meminfo_total_mb(text: &str) -> i64 {
    text.lines()
        .find_map(|l| l.strip_prefix("MemTotal:"))
        .and_then(|r| r.trim().trim_end_matches("kB").trim().parse::<i64>().ok())
        .map_or(0, |kb| kb >> 10)
}

/// A number of bytes (what `sysctl -n hw.memsize` prints) as MB.
pub fn parse_bytes_mb(text: &str) -> i64 {
    text.trim().parse::<i64>().map_or(0, |b| b >> 20)
}

/// The number of processor entries in `/proc/cpuinfo`: what the machine has, whatever this process may use.
pub fn parse_cpuinfo_count(text: &str) -> usize {
    text.lines().filter(|l| l.split(':').next().is_some_and(|k| k.trim() == "processor")).count()
}

/// The class `WITTY_MACHINE` forces (`tiny`, `small`, `roomy` or `large`), for a machine this reads wrongly and for trying the
/// small settings on a large one.
pub fn parse_override(v: &str) -> Option<Class> {
    match v.trim().to_lowercase().as_str() {
        "tiny" => Some(Class::Tiny),
        "small" => Some(Class::Small),
        "roomy" | "large" => Some(Class::Roomy),
        _ => None,
    }
}

/// A sort of work that is limited to so many at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// ffprobe reading a file's details.
    Probes,
    /// FFmpeg making a small picture.
    Thumbs,
}

/// How many jobs of a kind may run at once on a machine of this class with this many processors.
///
/// Probes: tiny 2; small `max(2, min(cores, 4))`; roomy `max(4, cores)`. Thumbnails: tiny 1; small `max(1, min(cores/2, 2))`;
/// roomy `max(1, min(cores/2, 3))`.
pub fn slots(kind: Kind, class: Class, cores: usize) -> usize {
    match (kind, class) {
        (Kind::Probes, Class::Tiny) => 2,
        (Kind::Probes, Class::Small) => cores.clamp(2, 4),
        (Kind::Probes, Class::Roomy) => cores.max(4),
        (Kind::Thumbs, Class::Tiny) => 1,
        (Kind::Thumbs, Class::Small) => (cores / 2).clamp(1, 2),
        (Kind::Thumbs, Class::Roomy) => (cores / 2).clamp(1, 3),
    }
}

/// This machine, as it was worked out once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Machine {
    /// How much machine there is.
    pub class: Class,
    /// Processors this process may use (a container's limit counts).
    pub cores: usize,
    /// Processors the machine has, which FFmpeg counts by itself.
    pub host_cores: usize,
    /// The memory in MB (the container's limit when smaller); 0 when not known.
    pub memory_mb: i64,
}

impl Machine {
    /// Works the machine out: reads its processors and memory, and `WITTY_MACHINE`. Starts a program on macOS, FreeBSD and
    /// Windows to read the memory, so it is asked once ([`Machine::current`]).
    pub fn detect() -> Machine {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let host_cores = host_cores().max(cores);
        let memory_mb = machine_memory_mb(total_memory_mb(), container_limit());
        let class = std::env::var("WITTY_MACHINE")
            .ok()
            .as_deref()
            .and_then(parse_override)
            .unwrap_or_else(|| classify(cores, memory_mb));
        Machine { class, cores, host_cores, memory_mb }
    }

    /// This machine, worked out once.
    pub fn current() -> Machine {
        static M: OnceLock<Machine> = OnceLock::new();
        *M.get_or_init(Machine::detect)
    }

    /// How many jobs of a kind may run at once here.
    pub fn slots(&self, kind: Kind) -> usize {
        slots(kind, self.class, self.cores)
    }
}

fn host_cores() -> usize {
    #[cfg(target_os = "linux")]
    {
        parse_cpuinfo_count(&std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default())
    }
    #[cfg(not(target_os = "linux"))]
    {
        0
    }
}

fn container_limit() -> i64 {
    ["/sys/fs/cgroup/memory.max", "/sys/fs/cgroup/memory/memory.limit_in_bytes"]
        .iter()
        .find_map(|p| std::fs::read_to_string(p).ok())
        .map_or(0, |t| parse_cgroup_limit(&t))
}

#[cfg(any(target_os = "macos", target_os = "freebsd"))]
fn command_output(program: &str, args: &[&str]) -> String {
    std::process::Command::new(program)
        .args(args)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

fn total_memory_mb() -> i64 {
    #[cfg(target_os = "linux")]
    {
        parse_meminfo_total_mb(&std::fs::read_to_string("/proc/meminfo").unwrap_or_default())
    }
    #[cfg(target_os = "macos")]
    {
        parse_bytes_mb(&command_output("/usr/sbin/sysctl", &["-n", "hw.memsize"]))
    }
    #[cfg(target_os = "freebsd")]
    {
        parse_bytes_mb(&command_output("/sbin/sysctl", &["-n", "hw.physmem"]))
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // CREATE_NO_WINDOW: the server often runs from the tray with no console.
        std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory",
            ])
            .creation_flags(0x0800_0000)
            .output()
            .map(|o| parse_bytes_mb(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or(0)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "freebsd", windows)))]
    {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Port of pace's TestClassify.
    #[test]
    fn machines_are_classified() {
        for (name, cores, mb, want) in [
            ("Raspberry Pi 3 (4 cores, 1 GB)", 4, 926, Class::Tiny),
            ("Pi Zero 2 (4 cores, 512 MB)", 4, 427, Class::Tiny),
            ("an old dual-core Celeron with 2 GB", 2, 1900, Class::Tiny),
            ("a Celeron J1900 mini PC (4 cores, 4 GB)", 4, 3840, Class::Small),
            ("Raspberry Pi 4 with 8 GB", 4, 7800, Class::Small),
            ("a dual-core with 8 GB", 2, 7900, Class::Small),
            ("a NAS that gives its container 1 GB", 8, 1024, Class::Tiny),
            ("an N100 with 16 GB", 4, 15900, Class::Small),
            ("a desktop (8 cores, 16 GB)", 8, 16000, Class::Roomy),
            ("memory unknown, 4 cores", 4, 0, Class::Small),
            ("memory unknown, 12 cores", 12, 0, Class::Roomy),
            ("memory unknown, 1 core", 1, 0, Class::Tiny),
        ] {
            assert_eq!(classify(cores, mb), want, "{name}");
        }
        // The exact thresholds.
        assert_eq!(
            (classify(8, 1536), classify(8, 1537), classify(2, 2048), classify(3, 2048)),
            (Class::Tiny, Class::Small, Class::Tiny, Class::Small)
        );
        assert_eq!(
            (classify(8, 4096), classify(8, 4097), classify(4, 8192), classify(5, 8192)),
            (Class::Small, Class::Roomy, Class::Small, Class::Roomy)
        );
    }

    /// Port of TestAContainersLimitCounts.
    #[test]
    fn a_containers_limit_counts() {
        assert_eq!(machine_memory_mb(8192, 1 << 30), 1024, "8 GB with a 1 GB limit");
        assert_eq!(machine_memory_mb(2048, 0), 2048, "no limit");
        assert_eq!(machine_memory_mb(2048, 64 << 30), 2048, "a limit above the machine");
        assert_eq!(machine_memory_mb(0, 512 << 20), 512, "memory unknown, with a limit");
        assert_eq!(
            (
                parse_cgroup_limit("max\n"),
                parse_cgroup_limit("1073741824\n"),
                parse_cgroup_limit("9223372036854771712"),
                parse_cgroup_limit("")
            ),
            (0, 1 << 30, 0, 0)
        );
    }

    /// Port of TestSlotsFitTheMachine.
    #[test]
    fn slots_fit_the_machine() {
        for (class, cores, probes, thumbs) in [
            (Class::Tiny, 4, 2, 1),
            (Class::Tiny, 1, 2, 1),
            (Class::Small, 2, 2, 1),
            (Class::Small, 4, 4, 2),
            (Class::Roomy, 8, 8, 3),
            (Class::Roomy, 16, 16, 3),
            (Class::Roomy, 2, 4, 1),
        ] {
            assert_eq!(
                (slots(Kind::Probes, class, cores), slots(Kind::Thumbs, class, cores)),
                (probes, thumbs),
                "{class:?} with {cores} cores"
            );
        }
    }

    #[test]
    fn the_machine_is_read_from_the_system_files() {
        assert_eq!(parse_meminfo_total_mb("MemTotal:        7992640 kB\nMemFree:  1 kB\n"), 7805);
        assert_eq!(parse_meminfo_total_mb("nothing"), 0);
        assert_eq!(parse_bytes_mb("17179869184\n"), 16384);
        assert_eq!(parse_cpuinfo_count("processor\t: 0\nmodel name\t: x\n\nprocessor\t: 1\nmodel name\t: x\n"), 2);
        assert_eq!(
            (parse_override("Tiny"), parse_override(" large "), parse_override("small"), parse_override("x")),
            (Some(Class::Tiny), Some(Class::Roomy), Some(Class::Small), None)
        );
        assert!(Class::Tiny.is_small() && Class::Small.is_small() && !Class::Roomy.is_small());
        assert_eq!(Class::Small.name(), "small");
    }

    #[test]
    fn this_machine_is_worked_out() {
        let m = Machine::current();
        assert!(m.cores >= 1 && m.host_cores >= m.cores);
        assert!(m.slots(Kind::Probes) >= 2 && m.slots(Kind::Thumbs) >= 1);
    }
}
