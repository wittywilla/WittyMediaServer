// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Finding FFmpeg and ffprobe, and what they can do (LIB2-080).

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Semaphore;

use crate::error::{MediaError, Result};
use crate::proc::{self, RunOptions};

/// Where to look for FFmpeg and ffprobe.
///
/// Order, for each: the path configured for it; for ffprobe, the one beside the FFmpeg in use, as a pair from two builds
/// doesn't read the same files; then the program's own folders (`search_dirs`, which
/// [`Locate::from_env`] fills with the folder of the running program, its `bin` and `ffmpeg` folders and the
/// `ffmpeg` folder beside it); then the `PATH`. A configured path that isn't a file is an error, not a reason
/// to look elsewhere.
#[derive(Debug, Clone, Default)]
pub struct Locate {
    /// The configured path of FFmpeg (the setting, or `WITTY_FFMPEG`).
    pub ffmpeg: Option<PathBuf>,
    /// The configured path of ffprobe (the setting, or `WITTY_FFPROBE`).
    pub ffprobe: Option<PathBuf>,
    /// Folders to look in before the `PATH`.
    pub search_dirs: Vec<PathBuf>,
    /// The `PATH` to search; the environment's when `None`.
    pub path_var: Option<OsString>,
    /// How many ffprobe processes may run at once; 0 chooses by the machine (up to 4).
    pub probe_slots: usize,
}

impl Locate {
    /// `WITTY_FFMPEG` and `WITTY_FFPROBE` from the environment, and the folders beside the running program.
    pub fn from_env() -> Locate {
        Locate::from_vars(|n| std::env::var_os(n))
    }

    fn from_vars(env: impl Fn(&str) -> Option<OsString>) -> Locate {
        let var = |n: &str| env(n).filter(|v| !v.is_empty()).map(PathBuf::from);
        let mut l = Locate { ffmpeg: var("WITTY_FFMPEG"), ffprobe: var("WITTY_FFPROBE"), ..Locate::default() };
        l.search_dirs = program_dirs();
        l
    }

    /// Where FFmpeg and ffprobe are, those that are there, without starting either.
    pub fn paths(&self) -> impl Iterator<Item = (&'static str, PathBuf)> {
        let one = |name, set: &Option<PathBuf>| {
            Some((name, find(name, set.as_deref(), &self.search_dirs, &self.path_var).ok()??))
        };
        let ffmpeg = one("ffmpeg", &self.ffmpeg);
        let ffprobe = self.ffprobe_with(ffmpeg.as_ref().map(|(_, at)| at.as_path())).ok().flatten();
        [ffmpeg, ffprobe.map(|at| ("ffprobe", at))].into_iter().flatten()
    }

    fn ffprobe_with(&self, ffmpeg: Option<&Path>) -> Result<Option<PathBuf>> {
        let beside = ffmpeg.and_then(Path::parent).map(|d| d.join(exe_name("ffprobe"))).filter(|p| is_file(p));
        if self.ffprobe.is_none() && beside.is_some() {
            return Ok(beside);
        }
        find("ffprobe", self.ffprobe.as_deref(), &self.search_dirs, &self.path_var)
    }
}

/// The folders FFmpeg may sit in beside the program.
pub fn program_dirs() -> Vec<PathBuf> {
    let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) else {
        return Vec::new();
    };
    let mut v = vec![dir.clone(), dir.join("bin"), dir.join("ffmpeg"), dir.join("ffmpeg").join("bin")];
    if let Some(up) = dir.parent() {
        v.push(up.join("ffmpeg"));
    }
    v
}

fn exe_name(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.to_string() }
}

fn is_file(p: &Path) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.is_file())
}

fn find(
    name: &str,
    configured: Option<&Path>,
    dirs: &[PathBuf],
    path_var: &Option<OsString>,
) -> Result<Option<PathBuf>> {
    if let Some(p) = configured {
        return if is_file(p) {
            Ok(Some(p.to_path_buf()))
        } else {
            Err(MediaError::NotFound(format!("{name} isn't at {}", p.display())))
        };
    }
    let file = exe_name(name);
    for d in dirs {
        let p = d.join(&file);
        if is_file(&p) {
            return Ok(Some(p));
        }
    }
    let path = path_var.clone().or_else(|| std::env::var_os("PATH")).unwrap_or_default();
    for d in std::env::split_paths(&path) {
        let p = d.join(&file);
        if is_file(&p) {
            return Ok(Some(p));
        }
    }
    Ok(None)
}

/// FFmpeg and ffprobe, where they are and what they are.
#[derive(Debug, Clone)]
pub struct Tools {
    /// FFmpeg's program.
    pub ffmpeg: PathBuf,
    /// ffprobe's program.
    pub ffprobe: PathBuf,
    /// FFmpeg's own line about itself ("ffmpeg version 7.1 ..."), read once. None if it couldn't be started.
    pub version: Option<String>,
    /// The encoders FFmpeg has (names such as `libx264`, `aac`), read once with the version.
    pub encoders: BTreeSet<String>,
    pub(crate) probe_slots: Arc<Semaphore>,
}

impl Tools {
    /// Finds FFmpeg and ffprobe and starts FFmpeg once, to read both its version and its encoders: the server can't
    /// listen until this is done, and each start is slow on a busy machine. ffprobe is only found, not started.
    pub async fn locate(l: Locate) -> Result<Tools> {
        let ffmpeg = find("ffmpeg", l.ffmpeg.as_deref(), &l.search_dirs, &l.path_var)?.ok_or_else(|| {
            MediaError::NotFound("ffmpeg not found: put it in the program's bin folder or set WITTY_FFMPEG".into())
        })?;
        let ffprobe = l.ffprobe_with(Some(&ffmpeg))?.unwrap_or_else(|| exe_name("ffprobe").into());
        let slots = if l.probe_slots > 0 {
            l.probe_slots
        } else {
            std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 4)
        };
        let mut tools = Tools {
            ffmpeg,
            ffprobe,
            version: None,
            encoders: BTreeSet::new(),
            probe_slots: Arc::new(Semaphore::new(slots)),
        };
        let opts = RunOptions {
            timeout: Some(Duration::from_secs(15)),
            stderr_head: 1024,
            stderr_end: 0,
            ..RunOptions::default()
        };
        match proc::run(&tools.ffmpeg, &proc::args(["-nostdin", "-encoders"]), &opts).await {
            Ok(out) if out.success() => {
                // Without -hide_banner FFmpeg names itself first on standard error.
                if let Some(line) = out.stderr.lines().next().filter(|l| l.starts_with("ffmpeg version")) {
                    tools.version = Some(line.trim().to_string());
                }
                tools.encoders = parse_encoders(&String::from_utf8_lossy(&out.stdout));
            }
            Ok(out) => tracing::warn!(status = %proc::describe_status(&out.status), "ffmpeg -encoders failed"),
            Err(e) => tracing::warn!("ffmpeg can't be started: {e}"),
        }
        Ok(tools)
    }

    /// Whether this FFmpeg has an encoder.
    pub fn has_encoder(&self, name: &str) -> bool {
        self.encoders.contains(name)
    }
}

/// The names in `ffmpeg -encoders`: lines of six flag characters (the first V or A) and a name.
pub fn parse_encoders(listing: &str) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    for line in listing.lines() {
        let mut f = line.split_whitespace();
        if let (Some(flags), Some(name)) = (f.next(), f.next())
            && flags.len() == 6
            && (flags.starts_with('V') || flags.starts_with('A'))
        {
            set.insert(name.to_string());
        }
    }
    set
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod testing {
    use std::path::PathBuf;

    /// The FFmpeg on this machine, or None to skip a test. `WMS_TEST_FFMPEG_DIR` tries another build.
    pub fn real_tools() -> Option<(PathBuf, PathBuf)> {
        let dir = std::env::var_os("WMS_TEST_FFMPEG_DIR").map(PathBuf::from);
        let find = |n: &str| -> Option<PathBuf> {
            if let Some(d) = &dir {
                return Some(d.join(n));
            }
            for d in std::env::split_paths(&std::env::var_os("PATH")?) {
                if d.join(n).is_file() {
                    return Some(d.join(n));
                }
            }
            for d in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"] {
                if PathBuf::from(d).join(n).is_file() {
                    return Some(PathBuf::from(d).join(n));
                }
            }
            None
        };
        Some((find("ffmpeg")?, find("ffprobe")?))
    }

    pub async fn tools() -> Option<crate::Tools> {
        let (ffmpeg, ffprobe) = real_tools()?;
        crate::Tools::locate(crate::Locate { ffmpeg: Some(ffmpeg), ffprobe: Some(ffprobe), ..Default::default() })
            .await
            .ok()
    }

    /// Makes a file with ffmpeg and the given arguments (inputs first), or None when this build can't.
    pub fn sample(tools: &crate::Tools, dir: &std::path::Path, name: &str, args: &[&str]) -> Option<PathBuf> {
        let p = dir.join(name);
        let out = std::process::Command::new(&tools.ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
            .args(args)
            .arg(&p)
            .output()
            .ok()?;
        if out.status.success() {
            Some(p)
        } else {
            eprintln!("{name}: this build can't make one: {}", String::from_utf8_lossy(&out.stderr));
            None
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Finding FFmpeg starts it once, for both its version and its encoders.
    #[cfg(unix)]
    #[tokio::test]
    async fn locate_starts_ffmpeg_once() {
        let Some((real, _)) = testing::real_tools() else { return };
        let dir = tempfile::tempdir().unwrap();
        let starts = dir.path().join("starts");
        let wrapper = dir.path().join("ffmpeg");
        let script = format!("#!/bin/sh\necho start >> '{}'\nexec '{}' \"$@\"\n", starts.display(), real.display());
        crate::proc::write_program(&wrapper, &script).unwrap();
        let tools = Tools::locate(Locate { ffmpeg: Some(wrapper.clone()), ..Locate::default() }).await.unwrap();
        let v = tools.version.as_deref().unwrap();
        assert!(v.starts_with("ffmpeg version ") && !v.contains(['\r', '\n']), "{v}");
        assert!(tools.has_encoder("aac") && !tools.has_encoder("Encoders:"), "{:?}", tools.encoders.len());
        assert_eq!(std::fs::read_to_string(&starts).unwrap().matches("start").count(), 1);
    }

    #[test]
    fn the_order_is_configured_then_beside_then_path() {
        let beside = tempfile::tempdir().unwrap();
        let on_path = tempfile::tempdir().unwrap();
        let name = exe_name("ffmpeg");
        std::fs::write(on_path.path().join(&name), "").unwrap();
        let path_var = Some(std::env::join_paths([on_path.path()]).unwrap());
        // Only on the PATH.
        let got = find("ffmpeg", None, &[beside.path().to_path_buf()], &path_var).unwrap().unwrap();
        assert_eq!(got, on_path.path().join(&name));
        // Beside the program wins over the PATH.
        std::fs::write(beside.path().join(&name), "").unwrap();
        let got = find("ffmpeg", None, &[beside.path().to_path_buf()], &path_var).unwrap().unwrap();
        assert_eq!(got, beside.path().join(&name));
        // A configured path wins over both, and a missing one is an error.
        let own = beside.path().join("mine");
        std::fs::write(&own, "").unwrap();
        assert_eq!(find("ffmpeg", Some(&own), &[], &path_var).unwrap().unwrap(), own);
        assert!(find("ffmpeg", Some(&beside.path().join("none")), &[], &path_var).is_err());
        // ffprobe is the one beside the FFmpeg in use, before any other, unless one is configured.
        let probe = exe_name("ffprobe");
        std::fs::write(on_path.path().join(&probe), "").unwrap();
        let mut l = Locate { ffmpeg: Some(own.clone()), path_var: path_var.clone(), ..Locate::default() };
        let named = |l: &Locate| l.paths().map(|(_, at)| at).nth(1);
        assert_eq!(named(&l), Some(on_path.path().join(&probe)));
        std::fs::write(beside.path().join(&probe), "").unwrap();
        assert_eq!(named(&l), Some(beside.path().join(&probe)));
        l.ffprobe = Some(on_path.path().join(&probe));
        assert_eq!(named(&l), l.ffprobe);
        // Nothing anywhere.
        let empty = Some(std::env::join_paths([beside.path().join("x")]).unwrap());
        assert!(find("ffprobe", None, &[], &empty).unwrap().is_none());
    }

    #[test]
    fn encoders_are_read_from_the_listing() {
        let set = parse_encoders(
            "Encoders:\n V..... = Video\n ------\n V....D libx264              libx264 H.264\n A....D aac                  AAC\n S..... srt  Subtitle\n",
        );
        assert!(set.contains("libx264") && set.contains("aac") && !set.contains("srt") && !set.contains("Encoders:"));
    }

    /// LIB2-080: the two environment settings.
    #[test]
    fn the_environment_names_the_programs() {
        let l = Locate::from_vars(|n| match n {
            "WITTY_FFMPEG" => Some("/x/ffmpeg".into()),
            "WITTY_FFPROBE" => Some(OsString::new()),
            _ => None,
        });
        assert_eq!((l.ffmpeg, l.ffprobe), (Some(PathBuf::from("/x/ffmpeg")), None));
    }
}
