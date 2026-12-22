// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Finding a stem separator the owner already has, on the `PATH` and in the places pip, pipx,
//! Homebrew and Conda put programs. It never installs anything, and what it finds is a program on
//! this machine, never a name from a request.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use wms_media::proc::{self, RunOptions};

use crate::accel::Accel;
use crate::command::CommandLine;

/// Where a separator came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    /// The command the owner named in the configuration.
    Config,
    /// Demucs as this server installed it.
    Installed,
    /// One found on the machine.
    Found,
}

/// A separator that can be run.
#[derive(Debug, Clone)]
pub struct Found {
    /// What it is called for people: "Demucs", "Spleeter", "audio-separator".
    pub name: String,
    /// What it says its version is, when it says.
    pub version: Option<String>,
    /// Where it came from.
    pub origin: Origin,
    /// How it is run for one song.
    pub command: CommandLine,
    /// What is added to its environment.
    pub env: Vec<(OsString, OsString)>,
    /// What the installed one runs on; None for any other.
    pub accel: Option<Accel>,
    /// The arguments it is kept running with between songs (the program is the command's); None for one
    /// run afresh for each song.
    pub worker: Option<Vec<OsString>>,
}

/// The separators known, best first. Demucs separates best; Spleeter is faster and rougher;
/// audio-separator wraps several models and names its files its own way.
const KINDS: [(&str, &str, &[&str]); 3] = [
    ("Demucs", "demucs", &["-n", "htdemucs", "-o", "{output}", "{input}"]),
    ("Spleeter", "spleeter", &["separate", "-p", "spleeter:4stems", "-o", "{output}", "{input}"]),
    ("audio-separator", "audio-separator", &["{input}", "--output_dir", "{output}", "--output_format", "FLAC"]),
];

/// The most versions of Python or Conda environments looked into for one pattern.
const MAX_GLOB: usize = 16;

/// Where to look.
#[derive(Debug, Clone)]
pub struct Search {
    /// Folders, in order. Only absolute ones are used.
    pub dirs: Vec<PathBuf>,
    /// The interpreters asked for the Python module.
    pub pythons: Vec<String>,
    /// How long each question (a version, whether a module imports) may take.
    pub timeout: Duration,
}

impl Search {
    /// The `PATH`, then the usual folders: a server started as a service often has a short `PATH`.
    pub fn system() -> Search {
        let mut dirs: Vec<PathBuf> =
            std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
        dirs.extend(usual_dirs());
        Search { dirs, ..Search::in_dirs(Vec::new()) }
    }

    /// Only these folders.
    pub fn in_dirs(dirs: Vec<PathBuf>) -> Search {
        let pythons: &[&str] = if cfg!(windows) { &["python", "python3"] } else { &["python3", "python"] };
        Search { dirs, pythons: pythons.iter().map(|s| (*s).to_owned()).collect(), timeout: Duration::from_secs(20) }
    }

    /// The first program called `name` in the folders.
    pub fn look(&self, name: &str) -> Option<PathBuf> {
        let names: Vec<String> = if cfg!(windows) {
            ["exe", "cmd", "bat"].iter().map(|e| format!("{name}.{e}")).collect()
        } else {
            vec![name.to_owned()]
        };
        self.dirs
            .iter()
            .filter(|d| d.is_absolute())
            .flat_map(|d| names.iter().map(|n| d.join(n)))
            .find(|p| runnable(p))
    }
}

#[cfg(unix)]
fn runnable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn runnable(p: &Path) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.is_file())
}

/// The folders pip, pipx, Homebrew and Conda use, beyond the `PATH`.
pub fn usual_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    let mut out = Vec::new();
    let condas = ["miniconda3", "anaconda3", "miniforge3"];
    if cfg!(windows) {
        if let Some(home) = home.filter(|h| h.is_absolute()) {
            for base in [["AppData", "Roaming", "Python"].as_slice(), &["AppData", "Local", "Programs", "Python"]] {
                let base = base.iter().fold(home.clone(), |p, s| p.join(s));
                out.extend(children(&base).into_iter().map(|d| d.join("Scripts")));
            }
            out.push(home.join(".local").join("bin"));
            for c in condas {
                out.push(home.join(c).join("Scripts"));
            }
        }
        return out;
    }
    if let Some(home) = home.filter(|h| h.is_absolute()) {
        out.push(home.join(".local/bin"));
        out.extend(children(&home.join("Library/Python")).into_iter().map(|d| d.join("bin")));
        for c in condas {
            out.push(home.join(c).join("bin"));
            out.extend(children(&home.join(c).join("envs")).into_iter().map(|d| d.join("bin")));
        }
    }
    out.extend(["/opt/homebrew/bin", "/usr/local/bin", "/opt/conda/bin", "/usr/bin"].map(PathBuf::from));
    out
}

fn children(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_dir()).collect();
    v.sort();
    v.truncate(MAX_GLOB);
    v
}

/// The first line a program prints, if it ends well and in time.
async fn ask(timeout: Duration, program: &Path, args: &[&str]) -> Option<String> {
    let opts = RunOptions { timeout: Some(timeout), stdout_limit: 64 << 10, ..RunOptions::default() };
    let out = proc::run(program, &proc::args(args), &opts).await.ok().filter(|o| o.success())?;
    let text = String::from_utf8_lossy(&out.stdout);
    Some(text.trim().lines().next().unwrap_or("").trim().chars().take(60).collect())
}

/// The last word of what `--version` prints, when it looks like a version.
async fn version(timeout: Duration, program: &Path) -> Option<String> {
    let line = ask(timeout, program, &["--version"]).await?;
    let word = line.split_whitespace().last()?;
    word.starts_with(|c: char| c.is_ascii_digit() || c == 'v').then(|| word.to_owned())
}

fn found(name: &str, version: Option<String>, program: &Path, lead: &[&str], args: &[&str]) -> Option<Found> {
    let mut words = vec![program.to_str()?.to_owned()];
    words.extend(lead.iter().chain(args).map(|s| (*s).to_owned()));
    Some(Found {
        name: name.to_owned(),
        version,
        origin: Origin::Found,
        command: CommandLine::from_words(words).ok()?,
        env: Vec::new(),
        accel: None,
        worker: None,
    })
}

/// Looks for a separator, best first: a demucs program, Python's demucs module, Spleeter,
/// audio-separator. None when there is none.
pub async fn discover(search: &Search) -> Option<Found> {
    for (i, (name, program, args)) in KINDS.iter().enumerate() {
        if let Some(path) = search.look(program)
            && let Some(f) = found(name, version(search.timeout, &path).await, &path, &[], args)
        {
            return Some(f);
        }
        if i > 0 {
            continue;
        }
        // Demucs installed with pip, its launcher in no folder we know.
        for python in &search.pythons {
            let Some(path) = search.look(python) else { continue };
            let question = "import demucs;print(getattr(demucs,'__version__',''))";
            if let Some(v) = ask(search.timeout, &path, &["-c", question]).await {
                let v = (!v.is_empty()).then_some(v);
                if let Some(f) = found(name, v, &path, &["-m", "demucs"], args) {
                    return Some(f);
                }
            }
        }
    }
    None
}
