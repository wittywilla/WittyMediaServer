// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Live machine readings. A reading is taken when asked: there is no timer here. The [`Reader`] keeps the
//! previous counters, so speeds are worked out from the change since the last reading.

use std::collections::HashMap;
use std::time::Instant;

use serde::{Deserialize, Serialize};

use super::fsinfo::NETWORK_TYPES;

/// The processor, now.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CpuView {
    /// Percent of the whole machine.
    pub percent: f64,
    /// Percent of each processor.
    pub cores: Vec<f64>,
    /// Temperature sensors, where the system gives them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub temps: Vec<Temp>,
}

/// One temperature sensor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Temp {
    /// The sensor's name.
    pub name: String,
    /// Degrees Celsius.
    pub celsius: f64,
}

/// Memory and swap, in bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryView {
    /// Memory the machine has.
    pub total: u64,
    /// Memory in use.
    pub used: u64,
    /// Memory programs could still get.
    pub available: u64,
    /// Swap the machine has.
    #[serde(rename = "swapTotal")]
    pub swap_total: u64,
    /// Swap in use.
    #[serde(rename = "swapUsed")]
    pub swap_used: u64,
}

/// One network interface. Speeds are bytes a second.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NetView {
    /// The interface's name.
    pub name: String,
    /// Whether it is connected.
    pub up: bool,
    /// The link speed in megabits a second, 0 when not known.
    #[serde(rename = "speedMbps", default, skip_serializing_if = "is_zero_i64")]
    pub speed_mbps: i64,
    /// Bytes a second coming in.
    #[serde(rename = "rxRate")]
    pub rx_rate: f64,
    /// Bytes a second going out.
    #[serde(rename = "txRate")]
    pub tx_rate: f64,
    /// Bytes received in all.
    #[serde(rename = "rxBytes")]
    pub rx_bytes: u64,
    /// Bytes sent in all.
    #[serde(rename = "txBytes")]
    pub tx_bytes: u64,
    /// Receive errors in all.
    #[serde(rename = "rxErrs")]
    pub rx_errs: u64,
    /// Send errors in all.
    #[serde(rename = "txErrs")]
    pub tx_errs: u64,
}

fn is_zero_i64(n: &i64) -> bool {
    *n == 0
}

/// One disk's speed, by the system's name for it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskView {
    /// The system's name for the disk.
    pub name: String,
    /// Bytes a second read.
    #[serde(rename = "readRate")]
    pub read_rate: f64,
    /// Bytes a second written.
    #[serde(rename = "writeRate")]
    pub write_rate: f64,
    /// Percent of the time it had something to do (where the system says).
    #[serde(rename = "busyPercent", default)]
    pub busy_percent: f64,
}

/// Somewhere files go. Only admins are given the mount, as that is a path.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeView {
    /// Where it is mounted.
    pub mount: String,
    /// The system's name for what it is on.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub device: String,
    /// ntfs, ext4...
    #[serde(rename = "type", default, skip_serializing_if = "String::is_empty")]
    pub fs_type: String,
    /// fixed, removable or network.
    pub kind: String,
    /// Its size in bytes.
    pub total: u64,
    /// Free bytes.
    pub free: u64,
}

/// This server.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProcessView {
    /// Percent of the whole machine, this server alone.
    #[serde(rename = "cpuPercent")]
    pub cpu_percent: f64,
    /// Bytes of memory the system says the server holds.
    pub rss: u64,
    /// Operating system threads, 0 when not known.
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub threads: usize,
    /// Open files and such, 0 when not known.
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub handles: usize,
    /// Seconds since the reader was made.
    #[serde(rename = "uptimeSec")]
    pub uptime_sec: u64,
}

fn is_zero_usize(n: &usize) -> bool {
    *n == 0
}

/// The machine at one moment. A section a system does not give is `None` or empty.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// Unix seconds.
    pub time: i64,
    /// Processor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu: Option<CpuView>,
    /// Memory.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<MemoryView>,
    /// Network interfaces, loopback left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub net: Vec<NetView>,
    /// Whole disks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disks: Vec<DiskView>,
    /// Mounted volumes with space (only in a full reading).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub volumes: Vec<VolumeView>,
    /// This server.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process: Option<ProcessView>,
}

/// Network counters of one interface at one moment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetCounters {
    /// The interface's name.
    pub name: String,
    /// Bytes received so far.
    pub rx_bytes: u64,
    /// Bytes sent so far.
    pub tx_bytes: u64,
    /// Receive errors so far.
    pub rx_errs: u64,
    /// Send errors so far.
    pub tx_errs: u64,
    /// Connected.
    pub up: bool,
    /// Link speed in megabits, 0 when not known.
    pub speed_mbps: i64,
}

/// Disk counters of one disk at one moment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiskCounters {
    /// The system's name for the disk.
    pub name: String,
    /// Bytes read so far.
    pub read_bytes: u64,
    /// Bytes written so far.
    pub write_bytes: u64,
    /// Milliseconds it had something to do; 0 where the system does not say.
    pub busy_ms: u64,
}

/// Everything one reading finds, before speeds are worked out.
#[derive(Debug, Clone, Default)]
pub struct Raw {
    /// Overall and per-processor percent since the last reading (None: the system gives none).
    pub cpu: Option<(f64, Vec<f64>)>,
    /// Memory.
    pub memory: Option<MemoryView>,
    /// Network counters.
    pub net: Vec<NetCounters>,
    /// Disk counters.
    pub disks: Vec<DiskCounters>,
    /// This process: processor time used so far in milliseconds, memory, threads, handles.
    pub process: Option<(u64, u64, usize, usize)>,
    /// Temperatures (full readings only).
    pub temps: Vec<Temp>,
    /// Volumes (full readings only).
    pub volumes: Vec<VolumeView>,
}

/// How far a counter has moved. A counter that went back (a reset, a replaced device) moved by nothing.
pub fn delta(now: u64, was: u64) -> u64 {
    now.saturating_sub(was)
}

/// A speed in units a second from two counter values and the seconds between them.
pub fn speed(now: u64, was: u64, seconds: f64) -> f64 {
    if seconds <= 0.0 { 0.0 } else { delta(now, was) as f64 / seconds }
}

/// Percent of `total` that `part` is, never above 100.
pub fn percent(part: u64, total: u64) -> f64 {
    if total == 0 { 0.0 } else { (part as f64 * 100.0 / total as f64).min(100.0) }
}

struct Previous {
    at: Instant,
    net: HashMap<String, NetCounters>,
    disks: HashMap<String, DiskCounters>,
    process_ms: Option<u64>,
}

/// Takes readings of the machine and remembers the last one so speeds can be worked out.
pub struct Reader {
    // None of these where the system can't be asked: the reading then says nothing of them.
    sys: Option<sysinfo::System>,
    nets: Option<sysinfo::Networks>,
    disks: Option<sysinfo::Disks>,
    pid: Option<sysinfo::Pid>,
    started: Instant,
    cores: usize,
    last: Option<Previous>,
}

impl Default for Reader {
    fn default() -> Self {
        Self::new()
    }
}

impl Reader {
    /// A reader. Its first reading has no speeds, as there is nothing to compare with.
    pub fn new() -> Self {
        Self {
            sys: sysinfo::System::new().ok(),
            nets: sysinfo::Networks::new().ok(),
            disks: sysinfo::Disks::new().ok(),
            pid: sysinfo::get_current_pid().ok(),
            started: Instant::now(),
            cores: std::thread::available_parallelism().map_or(1, usize::from),
            last: None,
        }
    }

    /// Takes a reading now. A `full` one also reads temperatures and volumes; leave those out of frequent
    /// readings, as asking a sleeping drive for its space would wake it.
    pub fn read(&mut self, full: bool) -> Sample {
        let raw = self.collect(full);
        self.work_out(raw, Instant::now(), unix_now())
    }

    /// Two readings a moment apart, which a speed needs: for a one-off look. Waits `gap` between them.
    pub async fn read_twice(&mut self, gap: std::time::Duration) -> Sample {
        self.read(false);
        tokio::time::sleep(gap).await;
        self.read(true)
    }

    fn collect(&mut self, full: bool) -> Raw {
        let mut raw = Raw::default();
        if let Some(sys) = &mut self.sys {
            sys.refresh_cpu_usage();
            let cpus = sys.cpus();
            if !cpus.is_empty() {
                raw.cpu =
                    Some((f64::from(sys.global_cpu_usage()), cpus.iter().map(|c| f64::from(c.usage())).collect()));
            }
            sys.refresh_memory();
            let (total, avail) = (sys.total_memory(), sys.available_memory());
            if total > 0 {
                raw.memory = Some(MemoryView {
                    total,
                    used: total.saturating_sub(avail),
                    available: avail,
                    swap_total: sys.total_swap(),
                    swap_used: sys.total_swap().saturating_sub(sys.free_swap()),
                });
            }
        }
        if let Some(nets) = &mut self.nets {
            nets.refresh(true);
            for (name, d) in &*nets {
                let name = name.to_string_lossy();
                if is_loopback(&name) {
                    continue;
                }
                let (up, speed_mbps) = link_state(&name);
                raw.net.push(NetCounters {
                    name: name.into_owned(),
                    rx_bytes: d.total_received(),
                    tx_bytes: d.total_transmitted(),
                    rx_errs: d.total_errors_on_received(),
                    tx_errs: d.total_errors_on_transmitted(),
                    up,
                    speed_mbps,
                });
            }
        }
        raw.net.sort_by(|a, b| a.name.cmp(&b.name));
        raw.disks = disk_counters(self.disks.as_mut());
        if let (Some(pid), Some(sys)) = (self.pid, &mut self.sys) {
            sys.refresh_processes_specifics(
                sysinfo::ProcessesToUpdate::Some(&[pid]),
                true,
                sysinfo::ProcessRefreshKind::nothing().with_cpu().with_memory(),
            );
            if let Some(p) = sys.process(pid) {
                let (threads, handles) = own_threads_and_handles();
                raw.process = Some((p.accumulated_cpu_time(), p.memory(), threads, handles));
            }
        }
        if full {
            let comps = sysinfo::Components::new_with_refreshed_list().ok();
            raw.temps = comps
                .iter()
                .flatten()
                .filter_map(|c| {
                    c.temperature().map(|t| Temp { name: c.label().trim().to_string(), celsius: f64::from(t) })
                })
                .filter(|t| t.celsius > 0.0 && t.celsius < 200.0)
                .collect();
            raw.temps.sort_by(|a, b| a.name.cmp(&b.name));
            raw.volumes = volumes();
        }
        raw
    }

    /// Turns raw counters into a sample, with speeds from the change since the previous reading.
    pub fn work_out(&mut self, raw: Raw, now: Instant, time: i64) -> Sample {
        let was = self.last.take();
        let dt = was.as_ref().map(|w| now.saturating_duration_since(w.at).as_secs_f64()).filter(|d| *d > 0.0);
        let mut s = Sample { time, memory: raw.memory, volumes: raw.volumes, ..Sample::default() };
        if let Some((all, cores)) = raw.cpu {
            // The processor percentages cover the time since the last refresh, so the first reading has none.
            let first = dt.is_none();
            let clamp = |v: f64| if first { 0.0 } else { v.clamp(0.0, 100.0) };
            s.cpu =
                Some(CpuView { percent: clamp(all), cores: cores.into_iter().map(clamp).collect(), temps: raw.temps });
        }
        let mut next_net = HashMap::new();
        for n in raw.net {
            let mut v = NetView {
                name: n.name.clone(),
                up: n.up,
                speed_mbps: n.speed_mbps,
                rx_bytes: n.rx_bytes,
                tx_bytes: n.tx_bytes,
                rx_errs: n.rx_errs,
                tx_errs: n.tx_errs,
                ..NetView::default()
            };
            if let (Some(dt), Some(w)) = (dt, was.as_ref().and_then(|w| w.net.get(&n.name))) {
                v.rx_rate = speed(n.rx_bytes, w.rx_bytes, dt);
                v.tx_rate = speed(n.tx_bytes, w.tx_bytes, dt);
            }
            s.net.push(v);
            next_net.insert(n.name.clone(), n);
        }
        let mut next_disks = HashMap::new();
        for d in raw.disks {
            let mut v = DiskView { name: d.name.clone(), ..DiskView::default() };
            if let (Some(dt), Some(w)) = (dt, was.as_ref().and_then(|w| w.disks.get(&d.name))) {
                v.read_rate = speed(d.read_bytes, w.read_bytes, dt);
                v.write_rate = speed(d.write_bytes, w.write_bytes, dt);
                v.busy_percent = (delta(d.busy_ms, w.busy_ms) as f64 / (dt * 10.0)).min(100.0);
            }
            s.disks.push(v);
            next_disks.insert(d.name.clone(), d);
        }
        let mut process_ms = None;
        if let Some((ms, rss, threads, handles)) = raw.process {
            let mut p = ProcessView {
                rss,
                threads,
                handles,
                uptime_sec: now.saturating_duration_since(self.started).as_secs(),
                ..ProcessView::default()
            };
            if let (Some(dt), Some(w)) = (dt, was.as_ref().and_then(|w| w.process_ms)) {
                p.cpu_percent = (delta(ms, w) as f64 / 1000.0 * 100.0 / dt / self.cores as f64).min(100.0);
            }
            process_ms = Some(ms);
            s.process = Some(p);
        }
        self.last = Some(Previous { at: now, net: next_net, disks: next_disks, process_ms });
        s
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// True for an interface that only talks to this machine.
pub fn is_loopback(name: &str) -> bool {
    name == "lo" || name == "lo0" || name.to_lowercase().contains("loopback")
}

/// Whether an interface is connected and its link speed in megabits (Linux; elsewhere connected, speed unknown).
fn link_state(name: &str) -> (bool, i64) {
    if !cfg!(target_os = "linux") {
        return (true, 0);
    }
    let base = format!("/sys/class/net/{name}");
    let up =
        std::fs::read_to_string(format!("{base}/operstate")).map_or(true, |s| matches!(s.trim(), "up" | "unknown"));
    let speed = std::fs::read_to_string(format!("{base}/speed"))
        .ok()
        .and_then(|s| s.trim().parse::<i64>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(0);
    (up, speed)
}

fn own_threads_and_handles() -> (usize, usize) {
    if !cfg!(target_os = "linux") {
        return (0, 0);
    }
    let threads = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|t| t.lines().find_map(|l| l.strip_prefix("Threads:")).and_then(|v| v.trim().parse().ok()))
        .unwrap_or(0);
    let handles = std::fs::read_dir("/proc/self/fd").map_or(0, Iterator::count);
    (threads, handles)
}

fn disk_counters(disks: Option<&mut sysinfo::Disks>) -> Vec<DiskCounters> {
    if cfg!(target_os = "linux")
        && let Ok(text) = std::fs::read_to_string("/proc/diskstats")
    {
        return parse_diskstats(&text, |name| {
            std::path::Path::new(&format!("/sys/class/block/{name}/partition")).exists()
        });
    }
    let Some(disks) = disks else { return Vec::new() };
    disks.refresh_specifics(true, sysinfo::DiskRefreshKind::nothing().with_io_usage());
    let mut seen: HashMap<String, DiskCounters> = HashMap::new();
    for d in &*disks {
        let name = d.name().to_string_lossy().trim_start_matches("/dev/").to_string();
        if name.is_empty() {
            continue;
        }
        let u = d.usage();
        // Several volumes can share a disk: count each name once.
        seen.entry(name.clone()).or_insert(DiskCounters {
            name,
            read_bytes: u.total_read_bytes,
            write_bytes: u.total_written_bytes,
            busy_ms: 0,
        });
    }
    let mut out: Vec<_> = seen.into_values().collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Reads Linux's `/proc/diskstats`: whole disks only (`is_partition` says which names are partitions).
pub fn parse_diskstats(text: &str, is_partition: impl Fn(&str) -> bool) -> Vec<DiskCounters> {
    let mut out = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 13 {
            continue;
        }
        let name = f[2];
        if ["loop", "ram", "zram"].iter().any(|p| name.starts_with(p)) || is_partition(name) {
            continue;
        }
        let n = |i: usize| f[i].parse::<u64>().unwrap_or(0);
        out.push(DiskCounters {
            name: name.to_string(),
            read_bytes: n(5) * 512,
            write_bytes: n(9) * 512,
            busy_ms: n(12),
        });
    }
    out
}

/// File system types that are not places files go.
const PSEUDO: &[&str] = &[
    "proc",
    "sysfs",
    "devtmpfs",
    "devpts",
    "tmpfs",
    "cgroup",
    "cgroup2",
    "securityfs",
    "pstore",
    "debugfs",
    "tracefs",
    "bpf",
    "mqueue",
    "hugetlbfs",
    "configfs",
    "fusectl",
    "binfmt_misc",
    "autofs",
    "overlay",
    "squashfs",
    "nsfs",
    "rpc_pipefs",
    "ramfs",
    "efivarfs",
    "devfs",
];

/// True for a mounted volume that is not worth showing: system pseudo file systems and macOS's internal volumes.
pub fn skip_volume(fs_type: &str, mount: &str) -> bool {
    PSEUDO.contains(&fs_type.to_lowercase().as_str())
        || (mount.starts_with("/System/Volumes/") && mount != "/System/Volumes/Data")
        || mount.starts_with("/private/var/vm")
}

fn volumes() -> Vec<VolumeView> {
    let disks =
        sysinfo::Disks::new_with_refreshed_list_specifics(sysinfo::DiskRefreshKind::nothing().with_storage()).ok();
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for d in disks.iter().flatten() {
        let fs_type = d.file_system().to_string_lossy().to_lowercase();
        let mount = d.mount_point().to_string_lossy().into_owned();
        if d.total_space() == 0 || skip_volume(&fs_type, &mount) {
            continue;
        }
        let device = d.name().to_string_lossy().rsplit(['/', '\\']).next().unwrap_or("").to_string();
        if !seen.insert((device.clone(), fs_type.clone())) {
            continue;
        }
        let kind = if NETWORK_TYPES.contains(&fs_type.as_str()) {
            "network"
        } else if d.is_removable() {
            "removable"
        } else {
            "fixed"
        };
        let room = crate::machine::info::room(d.mount_point(), (d.available_space(), d.total_space()));
        out.push(VolumeView {
            mount,
            device,
            fs_type,
            kind: kind.into(),
            total: room.total,
            free: room.free,
        });
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::unwrap_in_result)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_counter_going_back_is_not_a_huge_speed() {
        assert_eq!(delta(5, 10), 0);
        assert_eq!(speed(5, 10, 2.0), 0.0);
        assert_eq!(speed(110, 10, 2.0), 50.0);
        assert_eq!(speed(10, 5, 0.0), 0.0);
    }

    fn raw(rx: u64, read: u64, cpu_ms: u64) -> Raw {
        Raw {
            cpu: Some((50.0, vec![40.0, 60.0])),
            net: vec![NetCounters {
                name: "eth0".into(),
                rx_bytes: rx,
                tx_bytes: rx / 2,
                up: true,
                ..NetCounters::default()
            }],
            disks: vec![DiskCounters { name: "sda".into(), read_bytes: read, write_bytes: 0, busy_ms: read / 1000 }],
            process: Some((cpu_ms, 1 << 20, 3, 4)),
            ..Raw::default()
        }
    }

    #[test]
    fn the_reader_works_out_speeds() {
        let mut r = Reader::new();
        let t0 = Instant::now();
        let first = r.work_out(raw(1000, 10_000, 100), t0, 1);
        assert_eq!(first.net[0].rx_rate, 0.0, "the first reading has nothing to compare with");
        assert_eq!(first.cpu.as_ref().unwrap().percent, 0.0);
        let s = r.work_out(raw(3000, 30_000, 100 + 1000), t0 + Duration::from_secs(2), 3);
        assert_eq!(s.net[0].rx_rate, 1000.0);
        assert_eq!(s.net[0].tx_rate, 500.0);
        assert_eq!(s.disks[0].read_rate, 10_000.0);
        assert_eq!(s.cpu.as_ref().unwrap().cores, vec![40.0, 60.0]);
        let p = s.process.unwrap();
        assert!(p.cpu_percent > 0.0 && p.cpu_percent <= 100.0 && p.rss == 1 << 20);
        // The counters go back (an interface was replaced): no huge speed.
        let s = r.work_out(raw(10, 5, 50), t0 + Duration::from_secs(4), 5);
        assert_eq!((s.net[0].rx_rate, s.disks[0].read_rate, s.process.unwrap().cpu_percent), (0.0, 0.0, 0.0));
    }

    #[test]
    fn loopback_is_left_out_and_partitions_are_not_counted_twice() {
        assert!(is_loopback("lo") && is_loopback("lo0") && !is_loopback("eth0"));
        let text = "   8       0 sda 100 0 2048 10 50 0 1024 5 0 100 15\n   8       1 sda1 90 0 1000 8 40 0 500 4 0 90 12\n   7       0 loop0 1 0 8 0 0 0 0 0 0 0 0\n";
        let d = parse_diskstats(text, |n| n == "sda1");
        assert_eq!(d.len(), 1);
        assert_eq!((d[0].read_bytes, d[0].write_bytes, d[0].busy_ms), (2048 * 512, 1024 * 512, 100));
    }

    #[test]
    fn pseudo_volumes_are_skipped() {
        assert!(skip_volume("tmpfs", "/run") && skip_volume("apfs", "/System/Volumes/VM"));
        assert!(!skip_volume("apfs", "/System/Volumes/Data") && !skip_volume("ext4", "/"));
    }

    #[test]
    fn live_readings_are_sensible() {
        let mut r = Reader::new();
        let first = r.read(true);
        std::thread::sleep(Duration::from_millis(250));
        let s = r.read(true);
        let m = s.memory.expect("memory");
        assert!(m.total > 0 && m.available <= m.total && m.swap_used <= m.swap_total);
        let c = s.cpu.expect("cpu");
        assert!((0.0..=100.0).contains(&c.percent) && !c.cores.is_empty());
        let p = s.process.expect("process");
        assert!(p.rss > 0 && p.cpu_percent <= 100.0);
        assert!(!first.volumes.is_empty(), "a full reading has volumes");
        for v in &s.volumes {
            assert!(!v.mount.is_empty() && v.total > 0 && v.free <= v.total, "{v:?}");
        }
        for n in &s.net {
            assert!(!n.name.is_empty());
        }
        let quick = r.read(false);
        assert!(quick.volumes.is_empty(), "a quick reading leaves the disks alone");
    }
}
