// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The support bundle: a ZIP the owner makes on request and may send to someone. Recent logs, crash reports and what
//! the caller adds (a summary of the machine). It is made here, on this machine, and never uploaded. Secrets are removed
//! again on the way in, in case a file is from before a rule existed. Sanitized, as it is unless someone asks otherwise,
//! names, addresses, titles and paths come out too.

use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Seek, Write},
    path::{Path, PathBuf},
};

use jiff::{Timestamp, ToSpan, civil::Date};
use serde::Serialize;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use crate::{
    redact::redact,
    sanitize::{Known, Sanitizer},
    writer::is_log_file,
};

/// The most days a bundle goes back.
pub const MAX_DAYS: u32 = 14;
/// How many days it goes back when not told.
pub const DEFAULT_DAYS: u32 = 3;
/// The most bytes of log text in one bundle.
pub const MAX_LOG_BYTES: u64 = 64 << 20;

/// Why a bundle couldn't be made.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A file couldn't be read or written.
    #[error("{path}: {message}")]
    Io {
        /// The file.
        path: String,
        /// What went wrong.
        message: String,
    },
    /// The ZIP couldn't be written.
    #[error("The ZIP file couldn't be written: {0}")]
    Zip(String),
}

fn io(path: &Path, e: &std::io::Error) -> Error {
    Error::Io { path: path.display().to_string(), message: e.to_string() }
}

/// Something more to include.
#[derive(Debug, Clone)]
pub struct BundleFile {
    /// The name in the ZIP.
    pub name: String,
    /// What it is, for the preview.
    pub description: String,
    /// Its contents.
    pub data: Vec<u8>,
    /// JSON keys whose text is the program's own words (a finding's title): sanitized as free text, so paths and
    /// addresses inside are still hidden but the sentence stays readable. Any other key is judged by its name.
    pub plain: Vec<String>,
}

/// Logs and crash reports a reset set aside.
#[derive(Debug, Clone)]
pub struct Earlier {
    /// The copy's name, such as `before-reset-20261102-165543`.
    pub name: String,
    /// The log folder inside it.
    pub logs: Option<PathBuf>,
    /// Its crash folder.
    pub crashes: Option<PathBuf>,
}

/// What goes in a bundle.
#[derive(Debug, Clone)]
pub struct BundleOptions {
    /// How far back, 1 to 14 days.
    pub days: u32,
    /// Replace names, addresses, titles and paths with placeholders.
    pub sanitize: bool,
    /// Most bytes of log text; 0 means [`MAX_LOG_BYTES`].
    pub max_logs: u64,
    /// What the server can name exactly.
    pub known: Known,
    /// Library folders, added to the known folders.
    pub roots: Vec<String>,
    /// More files.
    pub extra: Vec<BundleFile>,
    /// Copies a reset made, whose files within the days go in beside today's.
    pub earlier: Vec<Earlier>,
    /// The day counted as today (tests set it).
    pub today: Option<Date>,
}

impl Default for BundleOptions {
    fn default() -> Self {
        BundleOptions {
            days: DEFAULT_DAYS,
            sanitize: true,
            max_logs: 0,
            known: Known::default(),
            roots: Vec::new(),
            extra: Vec::new(),
            earlier: Vec::new(),
            today: None,
        }
    }
}

/// One file in a bundle.
#[derive(Debug, Clone, Serialize)]
pub struct BundlePart {
    /// Its name in the ZIP.
    pub name: String,
    /// What it is.
    pub description: String,
    /// Its size in bytes before packing.
    pub size: u64,
}

/// What sanitizing does to one line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChangedLine {
    /// The line as it is in the log. Secrets are never in it.
    pub before: String,
    /// The line as the bundle holds it.
    pub after: String,
}

/// How many of the newest lines a preview reads, how many changed ones it shows, and the most of one it shows.
const PREVIEW_LINES: usize = 5000;
const PREVIEW_CHANGED: usize = 6;
const PREVIEW_SAMPLE: usize = 40;
const PREVIEW_WIDTH: usize = 400;

/// What a bundle holds.
#[derive(Debug, Clone, Default, Serialize)]
pub struct BundleSummary {
    /// The files.
    pub parts: Vec<BundlePart>,
    /// Their size together.
    pub total: u64,
    /// Whether it was sanitized.
    pub sanitized: bool,
    /// How many places were changed, by kind.
    pub replaced: std::collections::BTreeMap<String, usize>,
    /// Log files left out because the size limit was reached.
    pub left_out: usize,
    /// In a preview: a few lines before and after.
    pub changed: Vec<ChangedLine>,
    /// In a preview: a few lines as they will read.
    pub sample: Vec<String>,
    /// In a preview: how many lines were looked at, and so what `replaced` counts.
    pub scanned: usize,
}

struct Source {
    name: String,
    path: PathBuf,
    kind: Kind,
    size: u64,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Kind {
    Log,
    Crash,
}

fn file_day(name: &str) -> Option<Date> {
    let d = name.strip_prefix("server-")?.get(..10)?;
    d.parse::<Date>().ok()
}

fn collect(opts: &BundleOptions, logs: &Path, crashes: &Path) -> Vec<Source> {
    let days = i64::from(opts.days.clamp(1, MAX_DAYS));
    let today = opts.today.unwrap_or_else(|| crate::writer::day_of(Timestamp::now()));
    let first = today.checked_sub((days - 1).days()).unwrap_or(Date::MIN);
    let mut out = Vec::new();
    let mut add = |prefix: &str, logs: &Path, crashes: &Path| {
        for e in fs::read_dir(logs).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if is_log_file(&name) && file_day(&name).is_some_and(|d| d >= first) {
                out.push(Source {
                    name: format!("{prefix}logs/{name}"),
                    size: e.metadata().map_or(0, |m| m.len()),
                    path: e.path(),
                    kind: Kind::Log,
                });
            }
        }
        for e in fs::read_dir(crashes).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let recent = e
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| Timestamp::try_from(t).is_ok_and(|t| crate::writer::day_of(t) >= first));
            if name.ends_with(".txt") && recent {
                out.push(Source {
                    name: format!("{prefix}crash/{name}"),
                    size: e.metadata().map_or(0, |m| m.len()),
                    path: e.path(),
                    kind: Kind::Crash,
                });
            }
        }
    };
    add("", logs, crashes);
    for e in &opts.earlier {
        let none = PathBuf::new();
        add(&format!("{}/", e.name), e.logs.as_deref().unwrap_or(&none), e.crashes.as_deref().unwrap_or(&none));
    }
    // Newest first, so the size limit drops the oldest.
    out.sort_by(|a, b| b.name.rsplit('/').next().cmp(&a.name.rsplit('/').next()));
    out
}

fn sanitizer(opts: &BundleOptions, sources: &[Source]) -> Option<Sanitizer> {
    if !opts.sanitize {
        return None;
    }
    let mut k = opts.known.clone();
    k.folders.extend(opts.roots.iter().cloned());
    let mut s = Sanitizer::with_known(k);
    // Learn names from everything going in before any of it is written, so a name is hidden from the first file even
    // when only the last one says what it is.
    for src in sources.iter().filter(|s| s.kind == Kind::Log) {
        if let Ok(f) = File::open(&src.path) {
            for line in BufReader::new(f).lines().map_while(Result::ok) {
                if let Some(r) = crate::record::Record::parse(&line) {
                    s.learn(&r);
                }
            }
        }
    }
    Some(s)
}

/// Copies the lines of `from` to `to`, hiding secrets and, with a sanitizer, names and places. Returns bytes written.
pub fn sanitize_stream(from: impl BufRead, to: &mut impl Write, s: Option<&mut Sanitizer>) -> std::io::Result<u64> {
    let mut s = s;
    let mut n = 0;
    for line in from.split(b'\n') {
        let line = line?;
        let text = String::from_utf8_lossy(&line);
        let text = text.trim_end_matches('\r');
        let out = match s.as_deref_mut() {
            Some(s) => s.line(text),
            None => redact(text),
        };
        to.write_all(out.as_bytes())?;
        to.write_all(b"\n")?;
        n += out.len() as u64 + 1;
    }
    s.map(|s| s.counts().len());
    Ok(n)
}

/// Makes a sanitized copy of one text log: `input` to `output`. Works on any text, not only this server's own log files.
pub fn sanitize_file(
    input: &Path,
    output: &Path,
    known: Known,
) -> Result<std::collections::BTreeMap<String, usize>, Error> {
    let mut s = Sanitizer::with_known(known);
    if let Ok(f) = File::open(input) {
        for line in BufReader::new(f).lines().map_while(Result::ok) {
            if let Some(r) = crate::record::Record::parse(&line) {
                s.learn(&r);
            }
        }
    }
    let from = BufReader::new(File::open(input).map_err(|e| io(input, &e))?);
    let mut to = std::io::BufWriter::new(File::create_new(output).map_err(|e| io(output, &e))?);
    sanitize_stream(from, &mut to, Some(&mut s)).map_err(|e| io(output, &e))?;
    to.flush().map_err(|e| io(output, &e))?;
    Ok(s.counts().clone())
}

/// The newest lines of the files, oldest first within each file, up to [`PREVIEW_LINES`].
fn newest_lines<'a>(paths: impl Iterator<Item = &'a Path>) -> Vec<String> {
    let mut all = Vec::new();
    for path in paths {
        let left = PREVIEW_LINES - all.len();
        if left == 0 {
            break;
        }
        let Ok(file) = File::open(path) else { continue };
        let mut last = std::collections::VecDeque::with_capacity(left.min(1024));
        for line in BufReader::new(file).split(b'\n').map_while(Result::ok) {
            if last.len() == left {
                last.pop_front();
            }
            last.push_back(String::from_utf8_lossy(&line).trim_end_matches('\r').to_owned());
        }
        all.extend(last);
    }
    all
}

/// The start of a line, for a page.
fn short(line: &str) -> String {
    match line.char_indices().nth(PREVIEW_WIDTH) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line.to_owned(),
    }
}

/// Counts what sanitizing changes in the newest lines, and keeps a few of them as they were and as they'd be.
fn try_out(opts: &BundleOptions, files: &[PathBuf], sum: &mut BundleSummary) {
    let lines = newest_lines(files.iter().map(PathBuf::as_path));
    sum.scanned = lines.len();
    let Some(mut s) = sanitizer(opts, &[]) else {
        sum.sample = lines.iter().take(PREVIEW_SAMPLE).map(|l| short(&redact(l))).collect();
        return;
    };
    for r in lines.iter().filter_map(|l| crate::record::Record::parse(l)) {
        s.learn(&r);
    }
    for line in &lines {
        let (before, after) = (redact(line), s.line(line));
        if sum.sample.len() < PREVIEW_SAMPLE {
            sum.sample.push(short(&after));
        }
        if sum.changed.len() < PREVIEW_CHANGED && before != after {
            let pair = ChangedLine { before: short(&before), after: short(&after) };
            if !sum.changed.contains(&pair) {
                sum.changed.push(pair);
            }
        }
    }
    sum.replaced = s.counts().clone();
}

/// What a bundle would hold, before making it. The counts of what is hidden come from the newest lines only.
pub fn preview(logs: &Path, crashes: &Path, opts: &BundleOptions) -> BundleSummary {
    let sources = collect(opts, logs, crashes);
    let mut sum = BundleSummary { sanitized: opts.sanitize, ..BundleSummary::default() };
    let limit = if opts.max_logs == 0 { MAX_LOG_BYTES } else { opts.max_logs };
    let mut used = 0;
    let mut read = Vec::new();
    for s in sources {
        if s.kind == Kind::Log {
            if used + s.size > limit {
                sum.left_out += 1;
                continue;
            }
            used += s.size;
        }
        read.push(s.path);
        sum.total += s.size;
        sum.parts.push(BundlePart {
            description: if s.kind == Kind::Log { "A log file".into() } else { "A crash report".into() },
            name: s.name,
            size: s.size,
        });
    }
    for e in &opts.extra {
        sum.total += e.data.len() as u64;
        sum.parts.push(BundlePart {
            name: e.name.clone(),
            description: e.description.clone(),
            size: e.data.len() as u64,
        });
    }
    try_out(opts, &read, &mut sum);
    sum
}

/// Writes the bundle ZIP to `out`.
pub fn write_bundle(
    logs: &Path,
    crashes: &Path,
    opts: &BundleOptions,
    out: impl Write + Seek,
) -> Result<BundleSummary, Error> {
    let sources = collect(opts, logs, crashes);
    let mut san = sanitizer(opts, &sources);
    let mut zip = ZipWriter::new(out);
    let zopts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let zerr = |e: zip::result::ZipError| Error::Zip(e.to_string());
    let mut sum = BundleSummary { sanitized: opts.sanitize, ..BundleSummary::default() };
    let limit = if opts.max_logs == 0 { MAX_LOG_BYTES } else { opts.max_logs };
    let mut used = 0;
    for s in sources {
        if s.kind == Kind::Log {
            if used + s.size > limit {
                sum.left_out += 1;
                continue;
            }
            used += s.size;
        }
        let f = BufReader::new(File::open(&s.path).map_err(|e| io(&s.path, &e))?);
        zip.start_file(s.name.clone(), zopts).map_err(zerr)?;
        let written = sanitize_stream(f, &mut zip, san.as_mut()).map_err(|e| io(&s.path, &e))?;
        sum.total += written;
        sum.parts.push(BundlePart {
            description: if s.kind == Kind::Log { "A log file".into() } else { "A crash report".into() },
            name: s.name,
            size: written,
        });
    }
    for e in &opts.extra {
        zip.start_file(e.name.clone(), zopts).map_err(zerr)?;
        let data = match (&mut san, serde_json::from_slice::<serde_json::Value>(&e.data)) {
            (Some(s), Ok(mut v)) => {
                let plain: Vec<&str> = e.plain.iter().map(String::as_str).collect();
                s.json(&mut v, &plain);
                serde_json::to_vec_pretty(&v).unwrap_or_default()
            }
            (Some(s), Err(_)) => s.text(&String::from_utf8_lossy(&e.data)).into_bytes(),
            (None, _) => redact(&String::from_utf8_lossy(&e.data)).into_bytes(),
        };
        zip.write_all(&data).map_err(|err| Error::Zip(err.to_string()))?;
        sum.total += data.len() as u64;
        sum.parts.push(BundlePart {
            name: e.name.clone(),
            description: e.description.clone(),
            size: data.len() as u64,
        });
    }
    if let Some(s) = &san {
        sum.replaced = s.counts().clone();
    }
    zip.finish().map_err(zerr)?;
    Ok(sum)
}

/// The default name of a bundle: `wittymediaserver-logs-<date>.zip`.
pub fn default_name() -> String {
    let d = crate::writer::day_of(Timestamp::now());
    format!("wittymediaserver-logs-{}.zip", d.strftime("%Y%m%d"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Read};

    fn read_zip(bytes: Vec<u8>) -> std::collections::BTreeMap<String, String> {
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
        (0..z.len())
            .map(|i| {
                let mut f = z.by_index(i).expect("entry");
                let mut s = String::new();
                f.read_to_string(&mut s).expect("text");
                (f.name().map(|n| n.to_string()).unwrap_or_default(), s)
            })
            .collect()
    }

    fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().expect("dir");
        let (logs, crashes) = (dir.path().join("logs"), dir.path().join("crash"));
        fs::create_dir_all(&logs).expect("logs");
        fs::create_dir_all(&crashes).expect("crash");
        let today = crate::writer::day_of(Timestamp::now());
        let line = r#"{"time":"2026-01-01T00:00:00Z","level":"info","cat":"auth","msg":"signed in","user":"zed","ip":"198.51.100.4","token":"abc123secret"}"#;
        fs::write(logs.join(crate::writer::file_name(today, 1)), format!("{line}\n")).expect("log");
        fs::write(logs.join("server-2001-01-01.log"), "old\n").expect("old");
        fs::write(crashes.join("crash-1.txt"), "panic at /home/zed/x.rs reading 198.51.100.4\n").expect("crash");
        (dir, logs, crashes)
    }

    #[test]
    fn a_raw_bundle_keeps_names_but_not_secrets() {
        let (_d, logs, crashes) = setup();
        let opts = BundleOptions { sanitize: false, ..BundleOptions::default() };
        let mut buf = Cursor::new(Vec::new());
        let sum = write_bundle(&logs, &crashes, &opts, &mut buf).expect("bundle");
        let files = read_zip(buf.into_inner());
        assert_eq!(files.len(), 2, "{:?}", files.keys());
        let log = files.iter().find(|(k, _)| k.starts_with("logs/")).expect("log").1;
        assert!(log.contains("198.51.100.4") && log.contains("zed"));
        assert!(!sum.sanitized);
    }

    #[test]
    fn a_sanitized_bundle_hides_names_and_places_consistently() {
        let (_d, logs, crashes) = setup();
        let mut buf = Cursor::new(Vec::new());
        let sum = write_bundle(&logs, &crashes, &BundleOptions::default(), &mut buf).expect("bundle");
        let files = read_zip(buf.into_inner());
        let all: String = files.values().cloned().collect();
        assert!(!all.contains("198.51.100.4") && !all.contains("abc123secret"), "{all}");
        assert!(sum.replaced["ip"] >= 2);
        let log = files.iter().find(|(k, _)| k.starts_with("logs/")).expect("log").1;
        assert!(log.contains("[user-1]") && log.contains("[ip-1]"), "{log}");
        let crash = &files["crash/crash-1.txt"];
        assert!(crash.contains("[ip-1]"), "{crash}");
    }

    #[test]
    fn a_preview_shows_lines_before_and_after_without_secrets() {
        let (_d, logs, crashes) = setup();
        let p = preview(&logs, &crashes, &BundleOptions::default());
        let line = p.changed.iter().find(|c| c.before.contains("signed in")).expect("the log's line");
        assert!(line.before.contains("zed") && line.before.contains("198.51.100.4"), "{line:?}");
        assert!(line.after.contains("[user-1]") && line.after.contains("[ip-1]"), "{line:?}");
        assert!(p.changed.iter().all(|c| !c.before.contains("abc123secret") && !c.after.contains("abc123secret")));
        assert!(p.replaced["ip"] >= 2);
        let raw = preview(&logs, &crashes, &BundleOptions { sanitize: false, ..BundleOptions::default() });
        assert!(raw.changed.is_empty() && raw.replaced.is_empty());
        assert!(p.scanned > 0 && p.scanned == raw.scanned);
        assert!(p.sample.iter().any(|l| l.contains("[ip-1]")) && raw.sample.iter().any(|l| l.contains("zed")));
    }

    #[test]
    fn days_and_size_limit_choose_the_files() {
        let (_d, logs, crashes) = setup();
        let all = BundleOptions { days: 14, ..BundleOptions::default() };
        assert_eq!(preview(&logs, &crashes, &all).parts.len(), 2); // the 2001 file is far older
        let small = BundleOptions { max_logs: 1, ..BundleOptions::default() };
        let p = preview(&logs, &crashes, &small);
        assert_eq!(p.left_out, 1);
    }

    #[test]
    fn extras_and_earlier_copies_go_in() {
        let (d, logs, crashes) = setup();
        let old = d.path().join("before-reset");
        fs::create_dir_all(&old).expect("dir");
        let today = crate::writer::day_of(Timestamp::now());
        fs::write(old.join(crate::writer::file_name(today, 1)), "{\"x\":1}\n").expect("log");
        let opts = BundleOptions {
            earlier: vec![Earlier { name: "before-reset-1".into(), logs: Some(old), crashes: None }],
            extra: vec![BundleFile {
                name: "machine.json".into(),
                description: "The machine".into(),
                data: br#"{"host":"mybox.local","title":"All fine at /srv/a"}"#.to_vec(),
                plain: vec!["title".into()],
            }],
            ..BundleOptions::default()
        };
        let mut buf = Cursor::new(Vec::new());
        write_bundle(&logs, &crashes, &opts, &mut buf).expect("bundle");
        let files = read_zip(buf.into_inner());
        assert!(
            files.contains_key("before-reset-1/logs/".to_string().as_str())
                || files.keys().any(|k| k.starts_with("before-reset-1/"))
        );
        assert!(files["machine.json"].contains("All fine at [") && !files["machine.json"].contains("mybox"));
    }

    #[test]
    fn a_file_can_be_sanitized_on_its_own() {
        let d = tempfile::tempdir().expect("dir");
        let (i, o) = (d.path().join("in.log"), d.path().join("out.txt"));
        fs::write(&i, "plain line from 203.0.113.7\nuser=bob password=hunter2\n").expect("write");
        let counts = sanitize_file(&i, &o, Known::default()).expect("sanitize");
        let out = fs::read_to_string(o).expect("read");
        assert!(out.contains("[ip-1]") && out.contains("password=[hidden]") && !out.contains("hunter2"), "{out}");
        assert_eq!(counts["ip"], 1);
    }
}
