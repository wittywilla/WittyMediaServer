// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The storage check: looks at a library folder or one of the server's own folders and says in plain words what it
//! found. It reads, and only the write test writes: one temporary file in one of the server's own folders, never in or
//! around a library, always removed.
//!
//! A check runs as a [diagnostic job](job) on a thread of its own, with progress and cancellation, and its
//! [report](report) is saved as JSON and can be copied as plain text with names and labels hidden.

pub mod job;
pub mod report;

use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub use job::{JobCtx, JobEnv, Manager, QueueFull, View};
pub use report::{Finding, Report, Severity, plural};

const GIB: u64 = 1 << 30;
/// How many examples a finding carries.
const EXAMPLES: usize = 50;
const PICK_ENTRIES: usize = 5000;
const PICK_BUDGET: Duration = Duration::from_secs(15);
const MAX_ITEM_CHECKS: usize = 20_000;
const SPEED_RANDOM: usize = 32;
const WRITE_TEMP_PREFIX: &str = ".wms-diag-";
/// An hour of 1080p from the transcoder takes about this much room.
const TRANSCODE_HOUR_BYTES: u64 = 4 * GIB;
/// How fast streams read, in bits a second.
const REMUX_BITS: f64 = 100e6;
const BLURAY_BITS: f64 = 40e6;
const HD_BITS: f64 = 10e6;

/// The folders the write test may put its file in.
const WRITE_ROLES: [&str; 5] = ["data", "transcode", "cache", "logs", "images"];

/// The limits of a check. The defaults are the real ones; tests use smaller.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The most entries the folder walk looks at.
    pub walk_entries: usize,
    /// The longest the folder walk runs.
    pub walk_budget: Duration,
    /// How much the speed test reads.
    pub speed_bytes: u64,
    /// The longest the speed test runs.
    pub speed_budget: Duration,
    /// How much the write test writes.
    pub write_bytes: u64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            walk_entries: 200_000,
            walk_budget: Duration::from_secs(120),
            speed_bytes: 256 << 20,
            speed_budget: Duration::from_secs(15),
            write_bytes: 32 << 20,
        }
    }
}

/// A folder to check. A target is only ever chosen by its id, so a request can't name a path.
#[derive(Debug, Clone)]
pub struct StorageTarget {
    /// Its id.
    pub id: String,
    /// "library", "data", "cache", "transcode", "images" or "logs".
    pub role: String,
    /// What to call it.
    pub label: String,
    /// What to call it with the owner's names taken out.
    pub plain: String,
    /// Where it is.
    pub path: PathBuf,
    /// For a library folder, the library, or 0.
    pub library_id: i64,
}

/// The parts of a storage check.
#[derive(Debug, Clone, Default)]
pub struct StorageOptions {
    /// Measure how fast it reads.
    pub read_test: bool,
    /// Try a small write, where that's allowed.
    pub write_test: bool,
    /// Go through every file.
    pub walk: bool,
    /// Every library folder: the write test stays out of them, whichever folder it's asked to write in.
    pub libraries: Vec<PathBuf>,
    /// The limits.
    pub limits: Limits,
}

/// What the system says about the file system a folder is on.
#[derive(Debug, Clone, Default)]
pub struct FsInfo {
    /// "fixed", "removable", "sdcard", "network", "optical" or "ram".
    pub kind: String,
    /// The file system, lower case: "ntfs", "ext4" and so on.
    pub fs_type: String,
    /// Mounted read-only.
    pub read_only: bool,
    /// A mapped drive letter for a share.
    pub mapped: bool,
    /// Where it's mounted.
    pub mount: String,
}

impl FsInfo {
    fn network(&self) -> bool {
        self.kind == "network"
    }
}

/// What the system says about a drive's health.
#[derive(Debug, Clone, Default)]
pub struct DriveHealth {
    /// The lines it gave.
    pub lines: Vec<String>,
    /// It says the drive isn't healthy.
    pub bad: bool,
    /// Why it wasn't checked.
    pub note: String,
    /// The system answered.
    pub checked: bool,
}

/// What the check asks the system. The default is [`SystemProbe`]; the program can put in one that also reads drive
/// health.
pub trait StorageProbe: Send + Sync {
    /// The file system a folder is on.
    fn fs_info(&self, path: &Path) -> Option<FsInfo>;
    /// Free and total bytes of the disk a folder is on.
    fn usage(&self, path: &Path) -> Option<(u64, u64)>;
    /// The drive's own report of its health.
    fn drive_health(&self, _path: &Path, _info: Option<&FsInfo>) -> DriveHealth {
        DriveHealth {
            note: "This build can't ask the system about the drive's health.".into(),
            ..DriveHealth::default()
        }
    }
}

/// Asks the system through `sysinfo`.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemProbe;

fn disk_of(path: &Path) -> Option<(String, String, bool, bool, u64, u64)> {
    let path = crate::machine::info::plain(fs::canonicalize(path).ok()?);
    let disks = sysinfo::Disks::new_with_refreshed_list().ok()?;
    disks.iter().filter(|d| path.starts_with(d.mount_point())).max_by_key(|d| d.mount_point().as_os_str().len()).map(
        |d| {
            let room = crate::machine::info::room(&path, (d.available_space(), d.total_space()));
            (
                d.mount_point().to_string_lossy().into_owned(),
                d.file_system().to_string_lossy().to_lowercase(),
                d.is_removable(),
                d.is_read_only(),
                room.free,
                room.total,
            )
        },
    )
}

impl StorageProbe for SystemProbe {
    fn fs_info(&self, path: &Path) -> Option<FsInfo> {
        let (mount, fs_type, removable, read_only, _, _) = disk_of(path)?;
        let kind = match fs_type.as_str() {
            "nfs" | "nfs4" | "cifs" | "smb" | "smbfs" | "smb3" | "afpfs" | "9p" | "webdav" | "davfs" => "network",
            "tmpfs" | "ramfs" => "ram",
            "iso9660" | "udf" | "cd9660" => "optical",
            _ if removable => "removable",
            _ => "fixed",
        };
        Some(FsInfo { kind: kind.into(), fs_type, read_only, mapped: false, mount })
    }

    fn usage(&self, path: &Path) -> Option<(u64, u64)> {
        disk_of(path).map(|d| (d.4, d.5))
    }
}

/// Finds up to a number of file paths of a library's items.
pub type ItemPaths = Arc<dyn Fn(i64, usize) -> Vec<PathBuf> + Send + Sync>;

/// What a storage check needs besides the job: the system, and the database's list of a library's files.
#[derive(Clone)]
pub struct StorageContext {
    /// Asks the system.
    pub probe: Arc<dyn StorageProbe>,
    /// The files the database knows in a library, at most `limit`.
    pub item_paths: Option<ItemPaths>,
}

impl Default for StorageContext {
    fn default() -> StorageContext {
        StorageContext { probe: Arc::new(SystemProbe), item_paths: None }
    }
}

impl Manager {
    /// Queues a check of some folders.
    pub fn submit_storage(
        &self,
        targets: Vec<StorageTarget>,
        options: StorageOptions,
        context: StorageContext,
    ) -> Result<String, QueueFull> {
        let scrub =
            targets.iter().map(|t| (t.path.to_string_lossy().into_owned(), "this folder".to_string())).collect();
        let opts = BTreeMap::from([
            ("readTest".to_string(), options.read_test),
            ("writeTest".to_string(), options.write_test),
            ("walk".to_string(), options.walk),
        ]);
        let subject = plural(targets.len(), "folder", "folders");
        self.submit("storage", &subject, opts, scrub, move |job| {
            let count = targets.len().max(1) as f64;
            let mut health: BTreeMap<String, DriveHealth> = BTreeMap::new();
            for (i, t) in targets.iter().enumerate() {
                if job.cancelled() {
                    return;
                }
                let mut c = Check {
                    job,
                    t,
                    o: &options,
                    cx: &context,
                    from: i as f64 / count,
                    span: 1.0 / count,
                    fs: None,
                    health: &mut health,
                };
                job.engine("checking a folder", || c.run());
            }
        })
    }
}

struct Check<'a> {
    job: &'a JobCtx,
    t: &'a StorageTarget,
    o: &'a StorageOptions,
    cx: &'a StorageContext,
    from: f64,
    span: f64,
    fs: Option<FsInfo>,
    health: &'a mut BTreeMap<String, DriveHealth>,
}

/// The system's own words for a file error, without the path.
fn plain_err(e: &std::io::Error) -> String {
    let s = e.to_string();
    match s.find(" (os error") {
        Some(i) => s[..i].to_string(),
        None => s,
    }
}

fn bytes_text(n: u64) -> String {
    if n >= GIB {
        format!("{:.1} GB", n as f64 / GIB as f64)
    } else if n >= 1 << 20 {
        format!("{} MB", n >> 20)
    } else {
        format!("{} KB", n.div_ceil(1024))
    }
}

/// Whether `target` is `root` or inside it. `/media/a` does not hold `/media/ab`.
pub fn within(root: &Path, target: &Path) -> bool {
    !root.as_os_str().is_empty() && !target.as_os_str().is_empty() && target.starts_with(root)
}

/// Whether one folder holds the other.
pub fn overlap(a: &Path, b: &Path) -> bool {
    within(a, b) || within(b, a)
}

impl Check<'_> {
    fn add(&self, mut f: Finding) {
        f.target = self.t.label.clone();
        f.target_plain = self.t.plain.clone();
        self.job.add(f);
    }

    fn step(&self, what: &str, part: f64) {
        self.job.step(&format!("{}: {what}", self.t.label), self.from + self.span * part);
    }

    fn run(&mut self) {
        let t = self.t;
        let library = t.role == "library";
        self.step("looking at the folder", 0.02);
        let meta = match fs::metadata(&t.path) {
            Ok(m) => m,
            Err(e) => {
                let mut f = Finding::new(Severity::Problem, "This folder can't be reached")
                    .what(format!("The server got this answer: {}.", plain_err(&e)));
                if e.kind() == std::io::ErrorKind::NotFound {
                    f.what = "It isn't there. If it's on another drive, that drive may not be connected.".into();
                }
                f.fix = "Check that the drive is connected and that the folder wasn't moved or renamed.".into();
                if library {
                    f.what
                        .push_str(" Items in this library are kept while their folder is away, and come back with it.");
                }
                self.add(f);
                return;
            }
        };
        if !meta.is_dir() {
            self.add(
                Finding::new(Severity::Problem, "This isn't a folder")
                    .what("A file is where the folder should be.")
                    .fix("Point the server at the folder that holds it."),
            );
            return;
        }
        self.fs = self.cx.probe.fs_info(&t.path);
        if self.fs.is_some() {
            self.fs_finding();
        } else {
            self.add(
                Finding::new(Severity::Info, "The file system couldn't be identified")
                    .what("The system didn't say. The checks that depend on it are left out."),
            );
        }
        self.space_finding();
        self.step("trying to read it", 0.08);
        self.readable();
        if self.job.cancelled() {
            return;
        }
        let mut walked: Option<WalkResult> = None;
        if self.o.walk {
            self.step("going through every file", 0.1);
            let w = self.walk(self.o.limits.walk_entries, self.o.limits.walk_budget, true);
            self.walk_findings(&w);
            walked = Some(w);
        }
        if self.job.cancelled() {
            return;
        }
        if library && self.o.walk {
            self.step("looking for items that have gone", 0.45);
            self.missing_items();
        }
        if self.job.cancelled() {
            return;
        }
        if self.o.read_test {
            self.step("measuring how fast it reads", 0.55);
            let pick = match walked.take() {
                Some(w) => w,
                None => self.walk(PICK_ENTRIES, PICK_BUDGET, false),
            };
            self.read_speed(&pick.largest);
        }
        if self.job.cancelled() {
            return;
        }
        if self.o.write_test {
            self.step("trying a small write", 0.82);
            self.write_test();
        }
        if self.job.cancelled() {
            return;
        }
        self.step("asking about the drive's health", 0.92);
        self.health_finding();
    }

    fn fs_finding(&self) {
        let Some(f) = &self.fs else { return };
        let role = self.t.role.as_str();
        let kind = match f.kind.as_str() {
            "fixed" => "a fixed drive",
            "removable" => "a removable drive",
            "sdcard" => "an SD card",
            "network" => "a network drive",
            "optical" => "an optical disc",
            "ram" => "memory",
            _ => "a drive of a kind the system didn't name",
        };
        let name = if f.fs_type.is_empty() { "An unnamed file system".to_string() } else { f.fs_type.to_uppercase() };
        let details = if f.read_only { vec!["Mounted read-only".to_string()] } else { vec![] };
        self.add(Finding::new(Severity::Info, format!("{name} on {kind}")).details(details));

        let own = role != "library";
        let removable = f.kind == "removable" || f.kind == "sdcard";
        if f.network() && role == "data" {
            self.add(Finding::new(Severity::Problem, "The server's database is on a network drive")
                .what("The database needs file locks that network drives don't keep reliably. It can slow to a crawl, or be damaged.")
                .fix("Strongly advised: move the data folder to a drive inside this computer."));
        } else if f.network() && role == "transcode" {
            self.add(Finding::new(Severity::Warn, "The transcode folder is on a network drive")
                .what("Video being converted is written here and read back right away, and that's slow over a network: playback may stall.")
                .fix("Move it to a drive inside this computer."));
        } else if f.network() && own {
            self.add(
                Finding::new(Severity::Info, "This folder is on a network drive")
                    .what("It works, but more slowly than a drive inside this computer."),
            );
        } else if removable && role == "transcode" {
            self.add(Finding::new(Severity::Warn, "The transcode folder is on a removable drive or SD card")
                .what("Converting video writes a lot, all the time. Cards and small USB drives are slow at it and wear out early.")
                .fix("Move it to a drive inside this computer."));
        } else if removable && role == "data" {
            self.add(Finding::new(Severity::Warn, "The data folder is on a removable drive or SD card")
                .what("If it's unplugged, the server loses its database while it's running. Cards are also slow at what a database asks of them.")
                .fix("Move it to a drive inside this computer."));
        } else if f.kind == "ram" && role == "data" {
            self.add(
                Finding::new(Severity::Problem, "The data folder is held in memory")
                    .what("Your database is gone at the next restart.")
                    .fix("Move it to a real drive."),
            );
        }
        if f.mapped {
            self.add(Finding::new(Severity::Warn, "This is a mapped drive letter")
                .what("A drive letter for a share only exists for the person who mapped it. A server run as a service can't see it, and neither can it after a restart, before someone signs in.")
                .fix("Use the share's own address instead, in the form \\\\server\\share\\folder."));
        }
        if f.read_only {
            if own {
                self.add(
                    Finding::new(Severity::Problem, "This folder can't be written to")
                        .what("It's on a read-only file system, and the server needs to save things here.")
                        .fix("Mount it read-write, or move the folder."),
                );
            } else {
                self.add(Finding::new(Severity::Info, "This library is read-only")
                    .what("That's fine for watching. Anything saved next to the media, such as artwork or metadata, won't work.")
                    .fix("Nothing, unless you want those saved beside the files."));
            }
        }
        let ty = f.fs_type.as_str();
        if matches!(ty, "fat32" | "vfat" | "msdos" | "fat") {
            self.add(Finding::new(Severity::Warn, "FAT32 can't hold files of 4 GB or more")
                .what("A disc image or a movie at good quality is usually bigger. A copy to this drive fails or gets cut short at 4 GB.")
                .fix("Use the drive with NTFS, exFAT or ext4. This means copying everything off it first."));
        } else if ty == "exfat" && role == "data" {
            self.add(
                Finding::new(Severity::Warn, "The data folder is on exFAT")
                    .what("exFAT keeps no journal, so a power cut or an unplugged drive can damage the database.")
                    .fix("Prefer NTFS, ext4, or another journaling file system for the data folder."),
            );
        } else if matches!(ty, "ntfs3" | "ntfs" | "fuseblk") && !cfg!(windows) && role == "data" {
            self.add(
                Finding::new(Severity::Warn, "The data folder is on NTFS, from Linux")
                    .what("Locks and speed on this driver aren't what a database wants.")
                    .fix("Prefer ext4 or XFS for the data folder."),
            );
        } else if ty == "overlay" && own {
            self.add(
                Finding::new(Severity::Warn, "This folder is inside the container")
                    .what("What's in it goes away when the container is replaced.")
                    .fix("Mount a volume here, as the sample compose file does."),
            );
        } else if ty.starts_with("fuse.") && role == "data" {
            self.add(
                Finding::new(Severity::Warn, "The data folder is on a user-space file system")
                    .what("These often don't keep file locks as a database needs. Damage to the database is possible.")
                    .fix("Move the data folder to a plain local drive."),
            );
        } else if ty.starts_with("fuse.") {
            self.add(Finding::new(Severity::Info, "This folder is on a user-space file system").what(
                "These add some delay to each read: fine for most uses, and seen most when jumping around in a movie.",
            ));
        }
    }

    fn space_finding(&self) {
        let Some((free, total)) = self.cx.probe.usage(&self.t.path) else {
            self.add(Finding::new(Severity::Info, "Free space couldn't be read").what("The system didn't say."));
            return;
        };
        let pct = if total > 0 { 100.0 * free as f64 / total as f64 } else { 0.0 };
        let line = format!("{} free of {} ({pct:.0}%)", bytes_text(free), bytes_text(total));
        let transcodes = matches!(self.t.role.as_str(), "transcode" | "data" | "cache");
        let hours = free as f64 / TRANSCODE_HOUR_BYTES as f64;
        if transcodes && free < GIB {
            self.add(
                Finding::new(Severity::Problem, "This drive is almost full")
                    .what(format!("{line}. Converting video will fail here, and the database can't grow."))
                    .fix("Free some space, or move this folder to a drive with more."),
            );
        } else if transcodes && free < 10 * GIB {
            self.add(Finding::new(Severity::Warn, "There's little room for converting video")
                .what(format!("{line}. That's about {hours:.1} hours of 1080p being converted, for everyone watching together."))
                .fix("Free some space, or move this folder to a drive with more."));
        } else if total > 0 && pct < 5.0 {
            self.add(
                Finding::new(Severity::Warn, "This drive is nearly full")
                    .what(format!("{line}. Drives slow down when this full, and new files may not fit."))
                    .fix("Free some space."),
            );
        } else if transcodes {
            self.add(
                Finding::new(Severity::Ok, "There's plenty of room")
                    .what(format!("{line}. That's about {hours:.0} hours of 1080p being converted.")),
            );
        } else {
            self.add(Finding::new(Severity::Ok, "There's room on this drive").what(format!("{line}.")));
        }
    }

    /// Lists the folder and opens a few files from it.
    fn readable(&self) {
        let entries = match fs::read_dir(&self.t.path) {
            Ok(e) => e,
            Err(e) => {
                self.add(Finding::new(Severity::Problem, "The server can't open this folder")
                    .what(format!("The system's answer: {}.", plain_err(&e)))
                    .fix("Give the account the server runs as permission to read it. If it runs as a service, that's a different account from yours."));
                return;
            }
        };
        let (mut listed, mut tried, mut failed) = (0usize, 0usize, 0usize);
        let (mut names, mut last): (Vec<String>, Option<std::io::Error>) = (vec![], None);
        for e in entries.flatten() {
            listed += 1;
            if tried >= 20 || !e.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            tried += 1;
            if let Err(err) = fs::File::open(e.path())
                && err.kind() != std::io::ErrorKind::NotFound
            {
                failed += 1;
                names.push(e.file_name().to_string_lossy().into_owned());
                last = Some(err);
            }
        }
        if failed > 0 {
            let why = last.as_ref().map(plain_err).unwrap_or_default();
            self.add(
                Finding::new(Severity::Warn, "Some files here can't be opened")
                    .what(format!("{failed} of the {tried} tried. The system's answer: {why}."))
                    .fix("Give the account the server runs as permission to read them.")
                    .names(names.clone(), failed),
            );
            return;
        }
        self.add(Finding::new(Severity::Ok, "The server can read this folder").what(format!(
            "It listed {} and opened {}.",
            plural(listed, "entry", "entries"),
            plural(tried, "file", "files")
        )));
    }

    /// Goes through the folder, bounded. `inspect` also opens every file and collects what's odd; without it, it only
    /// looks for the largest files.
    fn walk(&self, max_entries: usize, budget: Duration, inspect: bool) -> WalkResult {
        let mut r = WalkResult::default();
        let (began, mut chunk) = (Instant::now(), Instant::now());
        let mut any: Vec<(PathBuf, u64)> = vec![];
        let mut stack = vec![self.t.path.clone()];
        'all: while let Some(dir) = stack.pop() {
            let entries = match fs::read_dir(&dir) {
                Ok(e) => e,
                Err(e) => {
                    if e.kind() != std::io::ErrorKind::NotFound {
                        r.unreadable_dirs += 1;
                        keep(
                            &mut r.names_unreadable,
                            dir.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                        );
                    }
                    continue;
                }
            };
            for e in entries.flatten() {
                if self.job.cancelled() {
                    break 'all;
                }
                let os_name = e.file_name();
                let name = os_name.to_string_lossy().into_owned();
                let Ok(kind) = e.file_type() else { continue };
                if is_hidden(&name) {
                    continue;
                }
                r.entries += 1;
                if r.entries >= max_entries {
                    r.stopped_at = plural(max_entries, "entry", "entries");
                    break 'all;
                }
                if r.entries % 256 == 0 {
                    if began.elapsed() > budget {
                        r.stopped_at = format!("{} s", budget.as_secs());
                        break 'all;
                    }
                    self.job.progress(self.from + self.span * (0.1 + 0.3 * r.entries as f64 / max_entries as f64));
                    if !self.job.rest(chunk.elapsed()) {
                        break 'all;
                    }
                    chunk = Instant::now();
                }
                let path = e.path();
                if inspect {
                    if let Some(why) = odd_name(&os_name) {
                        r.odd += 1;
                        keep(&mut r.names_odd, format!("{name}: {why}"));
                    }
                    if long_windows_path(&path) {
                        r.long += 1;
                        keep(&mut r.names_long, name.clone());
                    }
                }
                if kind.is_dir() {
                    r.dirs += 1;
                    stack.push(path);
                    continue;
                }
                if !kind.is_file() {
                    continue;
                }
                let size = match e.metadata() {
                    Ok(m) => m.len(),
                    Err(err) => {
                        if inspect && err.kind() != std::io::ErrorKind::NotFound {
                            r.unreadable += 1;
                            keep(&mut r.names_unreadable, name);
                        }
                        continue;
                    }
                };
                r.files += 1;
                r.bytes += size;
                if is_media_name(&name) {
                    note_big(&mut r.largest, &path, size);
                } else {
                    note_big(&mut any, &path, size);
                }
                if !inspect {
                    continue;
                }
                if size == 0 {
                    r.zero += 1;
                    keep(&mut r.names_zero, name.clone());
                }
                if (4 * GIB - (1 << 20)..4 * GIB).contains(&size) {
                    r.near_fat += 1;
                }
                if let Err(err) = fs::File::open(&path)
                    && err.kind() != std::io::ErrorKind::NotFound
                {
                    r.unreadable += 1;
                    keep(&mut r.names_unreadable, name);
                }
            }
        }
        if r.largest.is_empty() {
            r.largest = any; // a folder of the server's own files has no media to read
        }
        r
    }

    fn walk_findings(&self, r: &WalkResult) {
        if self.job.cancelled() {
            return;
        }
        let library = self.t.role == "library";
        self.add(Finding::new(Severity::Info, "What's in this folder").what(format!(
            "{} in {}, {} in all.",
            plural(r.files, "file", "files"),
            plural(r.dirs, "folder", "folders"),
            bytes_text(r.bytes)
        )));
        if !r.stopped_at.is_empty() {
            self.add(Finding::new(Severity::Info, "Not every file was looked at").what(format!(
                "The walk stopped at its limit of {}, so the numbers here are for the part it saw.",
                r.stopped_at
            )));
        }
        let n = r.unreadable + r.unreadable_dirs;
        if n > 0 {
            self.add(
                Finding::new(
                    Severity::Warn,
                    plural(n, "file or folder can't be opened", "files or folders can't be opened"),
                )
                .what("They won't play or show up. It's usually a matter of permissions, or a file still being copied.")
                .fix("Give the account the server runs as permission to read them, or wait for the copy to finish.")
                .names(r.names_unreadable.clone(), n),
            );
        }
        if r.zero > 0 && library {
            self.add(
                Finding::new(Severity::Warn, plural(r.zero, "file is empty", "files are empty"))
                    .what("A size of zero usually means a copy or a download that failed.")
                    .fix("Copy those files again.")
                    .names(r.names_zero.clone(), r.zero),
            );
        }
        if r.long > 0 {
            self.add(Finding::new(Severity::Warn, plural(r.long, "path is too long for some programs", "paths are too long for some programs"))
                .what("These are over 260 characters. The server copes, but FFmpeg and many other Windows programs may not open them.")
                .fix("Shorten the folder names above them, or move the folder nearer the root of the drive.")
                .names(r.names_long.clone(), r.long));
        }
        if r.odd > 0 {
            self.add(
                Finding::new(
                    Severity::Warn,
                    plural(
                        r.odd,
                        "name has characters that may cause trouble",
                        "names have characters that may cause trouble",
                    ),
                )
                .what("FFmpeg and other tools may fail on these. Renaming them is enough.")
                .fix("Rename them to use plain letters, numbers, spaces and punctuation.")
                .names(r.names_odd.clone(), r.odd),
            );
        }
        if r.near_fat > 0 {
            self.add(
                Finding::new(
                    Severity::Warn,
                    plural(r.near_fat, "file is just under 4 GB", "files are just under 4 GB"),
                )
                .what("That's how a file looks when it was cut short by a drive that can't hold more (FAT32).")
                .fix("Check that it plays to the end, and copy it again from a drive that can hold it."),
            );
        }
        if r.unreadable + r.unreadable_dirs + r.long + r.odd == 0 && (r.zero == 0 || !library) {
            self.add(
                Finding::new(Severity::Ok, "Every file can be opened")
                    .what("None has a name or path likely to cause trouble."),
            );
        }
    }

    /// Looks for what the database knows but the disk doesn't have.
    fn missing_items(&self) {
        let Some(list) = &self.cx.item_paths else { return };
        if self.t.library_id == 0 {
            return;
        }
        let paths = list(self.t.library_id, MAX_ITEM_CHECKS);
        let (mut checked, mut missing, mut names) = (0usize, 0usize, vec![]);
        let mut chunk = Instant::now();
        for p in paths {
            if !p.is_absolute() || !within(&self.t.path, &p) {
                continue;
            }
            checked += 1;
            if matches!(fs::metadata(&p), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
                missing += 1;
                keep(&mut names, p.file_name().unwrap_or_default().to_string_lossy().into_owned());
            }
            if checked % 256 == 0 {
                if !self.job.rest(chunk.elapsed()) {
                    return;
                }
                chunk = Instant::now();
            }
        }
        if missing > 0 {
            self.add(Finding::new(Severity::Warn, plural(missing, "item in the library is missing from this folder", "items in the library are missing from this folder"))
                .what("The library knows these, but they aren't on the disk any more: moved, renamed or deleted, or the drive isn't all there.")
                .fix("Put them back, or scan the library to forget them.")
                .names(names, missing));
        } else if checked > 0 {
            self.add(
                Finding::new(Severity::Ok, "Everything the library knows is here")
                    .what(format!("{} checked.", plural(checked, "item", "items"))),
            );
        }
    }

    /// Reads from the largest files, from random places, at most so much for so long. It's a read: nothing changes.
    /// Time spent resting for playback doesn't count against the result.
    fn read_speed(&self, files: &[(PathBuf, u64)]) {
        let usable: Vec<&(PathBuf, u64)> = files.iter().filter(|f| f.1 >= 1 << 20).collect();
        if usable.is_empty() {
            self.add(
                Finding::new(Severity::Info, "Read speed wasn't measured")
                    .what("There's no file here big enough to measure with."),
            );
            return;
        }
        let speed_bytes = self.o.limits.speed_bytes;
        let mut rng = Rng::new();
        let mut buf = vec![0u8; 1 << 20];
        let (mut total, mut spent) = (0u64, Duration::ZERO);
        let share = speed_bytes / usable.len() as u64;
        let began = Instant::now();
        for (path, size) in &usable {
            let Ok(mut h) = fs::File::open(path) else { continue };
            let start = if *size > share { rng.below(size - share) } else { 0 };
            if h.seek(SeekFrom::Start(start)).is_err() {
                continue;
            }
            let mut done = 0u64;
            while done < share && began.elapsed() < self.o.limits.speed_budget && !self.job.cancelled() {
                let t = Instant::now();
                let n = h.read(&mut buf).unwrap_or(0);
                let took = t.elapsed();
                total += n as u64;
                done += n as u64;
                spent += took;
                self.job.progress(self.from + self.span * (0.55 + 0.2 * total as f64 / speed_bytes.max(1) as f64));
                if n == 0 {
                    break;
                }
                self.job.rest(took);
            }
        }
        if self.job.cancelled() {
            return;
        }
        if total == 0 {
            self.add(
                Finding::new(Severity::Warn, "Read speed couldn't be measured")
                    .what("None of the files tried could be read."),
            );
            return;
        }
        // Reads from memory can be quicker than the clock can tell, on Windows especially.
        let spent = spent.max(Duration::from_millis(1));
        // A few jumps, as when someone seeks in a film.
        let mut times: Vec<Duration> = vec![];
        for i in 0..SPEED_RANDOM {
            if self.job.cancelled() {
                return;
            }
            let (path, size) = usable[i % usable.len()];
            let Ok(mut h) = fs::File::open(path) else { continue };
            let off = rng.below((*size).saturating_sub(buf.len() as u64).max(1));
            if h.seek(SeekFrom::Start(off)).is_err() {
                continue;
            }
            let t = Instant::now();
            let ok = h.read(&mut buf).is_ok();
            let took = t.elapsed();
            if ok {
                times.push(took);
            }
            self.job.rest(took);
        }
        self.add(speed_finding(total, spent, &mut times));
    }

    fn write_test(&self) {
        if self.t.role == "library" {
            self.add(
                Finding::new(Severity::Info, "The write test isn't run on media folders")
                    .what("Nothing is ever written where your media is."),
            );
            return;
        }
        if !may_write(&self.t.role, &self.t.path, &self.o.libraries) {
            self.add(Finding::new(Severity::Info, "The write test wasn't run here").what(
                "A library folder is in or around this folder, and nothing is ever written where your media is.",
            ));
            return;
        }
        let size = self.o.limits.write_bytes;
        if self.cx.probe.usage(&self.t.path).is_some_and(|(free, _)| free < 2 * size) {
            self.add(
                Finding::new(Severity::Info, "The write test wasn't run here")
                    .what("There's too little free space to try it."),
            );
            return;
        }
        let result = write_probe(self.job, &self.t.path, size);
        if self.job.cancelled() {
            return;
        }
        let res = match result {
            Ok(r) => r,
            Err(e) => {
                self.add(Finding::new(Severity::Problem, "The server can't write here")
                    .what(format!("The system's answer: {}. The server needs to save things in this folder.", plain_err(&e)))
                    .fix("Give the account the server runs as permission to write here, and check that the drive isn't full or read-only."));
                return;
            }
        };
        if !res.matched {
            self.add(Finding::new(Severity::Problem, "What was written here came back different")
                .what("A small test file didn't read back the same as it was written. That points to a failing drive, or a bad cable or memory.")
                .fix("Copy anything important off this drive soon, and check the drive and its connection."));
            return;
        }
        let mb = size as f64 / (1 << 20) as f64;
        let rate = mb / res.write_secs.max(0.001);
        let details = vec![format!("Wrote {mb:.0} MB at {rate:.0} MB/s, down to the drive")];
        let (mut severity, mut title) = (Severity::Ok, "Writing here works");
        let mut what = "A small test file was written, read back the same, and removed.".to_string();
        if rate < 5.0 && matches!(self.t.role.as_str(), "transcode" | "data") {
            severity = Severity::Warn;
            title = "Writing here works, but slowly";
            what.push_str(" At this speed, converting video may not keep up.");
        }
        self.add(Finding::new(severity, title).what(what).details(details));
    }

    fn health_finding(&mut self) {
        if self.fs.as_ref().is_some_and(FsInfo::network) {
            self.add(
                Finding::new(Severity::Info, "Drive health wasn't checked")
                    .what("This drive is on another machine, so it's that machine's to report."),
            );
            return;
        }
        let key =
            self.fs.as_ref().map(|f| f.mount.clone()).unwrap_or_else(|| self.t.path.to_string_lossy().into_owned());
        let h = match self.health.get(&key) {
            Some(h) => h.clone(),
            None => {
                let h = self.cx.probe.drive_health(&self.t.path, self.fs.as_ref());
                self.health.insert(key, h.clone());
                h
            }
        };
        if h.bad {
            self.add(
                Finding::new(Severity::Problem, "The system says this drive isn't healthy")
                    .what("A drive that reports this can fail at any time.")
                    .fix("Copy anything important off it soon, and replace it.")
                    .details(h.lines),
            );
        } else if h.checked {
            self.add(
                Finding::new(Severity::Ok, "The system reports nothing wrong with this drive")
                    .what("This is only what the drive says about itself. A drive can fail without warning.")
                    .details(h.lines),
            );
        } else {
            let note = if h.note.is_empty() { "Needs administrator rights, not checked.".to_string() } else { h.note };
            self.add(Finding::new(Severity::Info, "Drive health wasn't checked").what(note).details(h.lines));
        }
    }
}

fn keep(list: &mut Vec<String>, name: String) {
    if list.len() < EXAMPLES {
        list.push(name);
    }
}

fn note_big(list: &mut Vec<(PathBuf, u64)>, path: &Path, size: u64) {
    if list.len() < 3 || size > list[list.len() - 1].1 {
        list.push((path.to_path_buf(), size));
        list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        list.truncate(3);
    }
}

fn is_hidden(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "@eaDir" | "$RECYCLE.BIN" | "System Volume Information" | "lost+found")
}

fn is_media_name(name: &str) -> bool {
    let ext = Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(
        ext.as_str(),
        "mkv"
            | "mp4"
            | "avi"
            | "mov"
            | "wmv"
            | "flv"
            | "webm"
            | "m4v"
            | "mpg"
            | "mpeg"
            | "ts"
            | "m2ts"
            | "ogv"
            | "mp3"
            | "flac"
            | "wav"
            | "aac"
            | "ogg"
            | "opus"
            | "m4a"
            | "wma"
            | "iso"
            | "img"
    )
}

/// Says what may trip up FFmpeg or other tools about a file name, or `None` if nothing does.
pub fn odd_name(name: &std::ffi::OsStr) -> Option<&'static str> {
    let Some(s) = name.to_str() else { return Some("isn't valid text") };
    for c in s.chars() {
        if c < ' ' || c == '\x7f' {
            return Some("has a control character in it");
        }
        if c == '\u{fffd}' {
            return Some("has a broken character in it");
        }
    }
    if s.trim() != s {
        return Some("starts or ends with a space");
    }
    if s.ends_with('.') {
        return Some("ends with a dot");
    }
    if !cfg!(windows) && s.contains([':', '*', '?', '"', '<', '>', '|', '\\']) {
        return Some("has a character Windows can't use, or that tools treat as special");
    }
    None
}

fn long_windows_path(p: &Path) -> bool {
    cfg!(windows) && p.to_string_lossy().encode_utf16().count() > 260
}

#[derive(Default)]
struct WalkResult {
    entries: usize,
    files: usize,
    dirs: usize,
    bytes: u64,
    unreadable: usize,
    zero: usize,
    long: usize,
    odd: usize,
    unreadable_dirs: usize,
    near_fat: usize,
    names_unreadable: Vec<String>,
    names_zero: Vec<String>,
    names_long: Vec<String>,
    names_odd: Vec<String>,
    largest: Vec<(PathBuf, u64)>,
    stopped_at: String,
}

/// A small generator for where to read and what to write. It needs to be unpredictable, not secret.
struct Rng(u64);

impl Rng {
    fn new() -> Rng {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        Rng((nanos ^ (u64::from(std::process::id()) << 32)) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next() % n }
    }
}

/// Words a speed measurement.
pub fn speed_finding(total: u64, spent: Duration, times: &mut [Duration]) -> Finding {
    let secs = spent.as_secs_f64().max(0.001);
    let mbs = total as f64 / (1 << 20) as f64 / secs;
    let bits = total as f64 * 8.0 / secs;
    let streams = |rate: f64| (bits / rate) as u64;
    let mut details = vec![
        format!("Read {} in {} ms", bytes_text(total), spent.as_millis()),
        format!("4K remux (about 100 Mbit/s): about {} at once", streams(REMUX_BITS)),
        format!("Blu-ray (about 40 Mbit/s): about {} at once", streams(BLURAY_BITS)),
        format!("1080p stream (about 10 Mbit/s): about {} at once", streams(HD_BITS)),
    ];
    if !times.is_empty() {
        times.sort();
        details.push(format!(
            "Jumping around, a 1 MB read took about {:.1} ms (the slowest {:.1} ms)",
            times[times.len() / 2].as_secs_f64() * 1000.0,
            times[times.len() - 1].as_secs_f64() * 1000.0
        ));
    }
    let caution = " The system's cache can flatter this, if these files were read lately.";
    if bits >= REMUX_BITS * 1.2 {
        Finding::new(Severity::Ok, format!("Reads at about {mbs:.0} MB/s"))
            .what(format!("It can keep up with what you're likely to play.{caution}"))
            .details(details)
    } else if bits >= HD_BITS * 1.2 {
        Finding::new(Severity::Info, format!("Reads at about {mbs:.0} MB/s"))
            .what(format!("Fine for most movies. The very largest may stall.{caution}"))
            .details(details)
    } else {
        Finding::new(Severity::Warn, format!("Reads slowly, at about {mbs:.1} MB/s"))
            .what(format!("That's too slow for a good 1080p stream. Something may be wrong with the drive or the connection to it, or it may be busy.{caution}"))
            .details(details)
    }
}

struct Probe {
    write_secs: f64,
    matched: bool,
}

/// Writes a temp file in `dir`, makes sure it reached the drive, reads it back to compare, and always removes it.
fn write_probe(job: &JobCtx, dir: &Path, size: u64) -> std::io::Result<Probe> {
    let mut rng = Rng::new();
    let path = dir.join(format!("{WRITE_TEMP_PREFIX}{}-{:x}", std::process::id(), rng.next() & 0xffff_ffff));
    let file = fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
    let result = probe_inner(job, file, &path, size, &mut rng);
    let removed = fs::remove_file(&path);
    match (result, removed) {
        (Ok(p), Ok(())) => Ok(p),
        (Ok(_), Err(e)) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        (Ok(p), Err(_)) => Ok(p),
        (Err(e), _) => Err(e),
    }
}

fn probe_inner(job: &JobCtx, mut file: fs::File, path: &Path, size: u64, rng: &mut Rng) -> std::io::Result<Probe> {
    // A pattern that doesn't compress, so the drive really takes the bytes.
    let mut buf = vec![0u8; 1 << 20];
    for chunk in buf.as_chunks_mut::<8>().0 {
        chunk.copy_from_slice(&rng.next().to_le_bytes());
    }
    let first = buf[0];
    let start = Instant::now();
    let (mut done, mut n) = (0u64, 0u8);
    while done < size {
        if job.cancelled() {
            return Err(std::io::Error::other("cancelled"));
        }
        buf[0] = first.wrapping_add(n); // each mebibyte differs
        n = n.wrapping_add(1);
        file.write_all(&buf)?;
        done += buf.len() as u64;
    }
    file.sync_all()?;
    let write_secs = start.elapsed().as_secs_f64();
    drop(file);
    let mut reader = fs::File::open(path)?;
    let mut got = vec![0u8; buf.len()];
    let (mut done, mut n, mut matched) = (0u64, 0u8, true);
    while done < size {
        if job.cancelled() {
            return Err(std::io::Error::other("cancelled"));
        }
        buf[0] = first.wrapping_add(n);
        n = n.wrapping_add(1);
        reader.read_exact(&mut got)?;
        if got != buf {
            matched = false;
            break;
        }
        done += buf.len() as u64;
    }
    Ok(Probe { write_secs, matched })
}

/// Whether the write test may touch a folder. It may only go in the server's own folders, and only when no library is
/// in or around them, links followed.
pub fn may_write(role: &str, path: &Path, libraries: &[PathBuf]) -> bool {
    if !WRITE_ROLES.contains(&role) {
        return false;
    }
    let Ok(real) = fs::canonicalize(path) else { return false };
    for lib in libraries {
        if overlap(path, lib) || overlap(&real, lib) {
            return false;
        }
        if fs::canonicalize(lib).is_ok_and(|l| overlap(&real, &l)) {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests;
