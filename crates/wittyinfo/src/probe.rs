// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Asking ffprobe (from FFmpeg) how long a video is and what its chapters are. It is run with arguments, never through
//! a shell, and given a time limit.

use std::ffi::OsString;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

/// The variable that names the ffprobe program.
pub const ENV: &str = "WITTYINFO_FFPROBE";
const TIMEOUT: Duration = Duration::from_secs(60);
const MAX_OUTPUT: u64 = 4 << 20;

/// A chapter the video has of its own.
#[derive(Debug, Clone, PartialEq)]
pub struct Chapter {
    /// Where it starts, in seconds.
    pub start: f64,
    /// Its title, "" when it has none.
    pub title: String,
}

/// What ffprobe said.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Probe {
    /// The length in seconds; 0 when it didn't say.
    pub duration: f64,
    /// The chapters.
    pub chapters: Vec<Chapter>,
}

/// Why nothing is known.
#[derive(Debug, thiserror::Error)]
pub enum ProbeError {
    /// No ffprobe to run.
    #[error("ffprobe (part of FFmpeg) wasn't found. Name it with --ffprobe <program> or the {ENV} variable")]
    Missing,
    /// It couldn't be run, or what it said couldn't be used.
    #[error("{0} couldn't read the video: {1}")]
    Failed(String, String),
}

/// The program to run: the one asked for, else the variable's, else "ffprobe" from the PATH.
pub fn program(flag: Option<&Path>) -> OsString {
    flag.map(|p| p.as_os_str().to_owned())
        .or_else(|| std::env::var_os(ENV).filter(|v| !v.is_empty()))
        .unwrap_or_else(|| "ffprobe".into())
}

/// Reads a video's length and chapters.
pub fn probe(flag: Option<&Path>, video: &Path) -> Result<Probe, ProbeError> {
    let bin = program(flag);
    let name = bin.to_string_lossy().into_owned();
    let failed = |why: String| ProbeError::Failed(name.clone(), why);
    // An absolute path, so a file's name is never taken for an option or a protocol.
    let video = std::path::absolute(video).map_err(|e| failed(e.to_string()))?;
    let mut child = Command::new(&bin)
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration:chapter=start_time:chapter_tags=title",
            "-of",
            "json",
            "--",
        ])
        .arg(video)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => ProbeError::Missing,
            _ => failed(e.to_string()),
        })?;
    let stdout = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        if let Some(s) = stdout {
            let mut limited = s.take(MAX_OUTPUT);
            // What could not be read fails to parse below.
            let _ = limited.read_to_end(&mut out);
            let _ = std::io::copy(&mut limited.into_inner(), &mut std::io::sink());
        }
        out
    });
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| failed(e.to_string()))? {
            break status;
        }
        if started.elapsed() > TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(failed("it took more than a minute".into()));
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let out = reader.join().map_err(|_| failed("its answer couldn't be read".into()))?;
    if !status.success() {
        return Err(failed(format!("it ended with {status}")));
    }
    let v: Value = serde_json::from_slice(&out).map_err(|_| failed("its answer couldn't be read".into()))?;
    let number = |v: Option<&Value>| {
        v.and_then(Value::as_str).and_then(|s| s.parse::<f64>().ok()).filter(|n| n.is_finite() && *n >= 0.0)
    };
    let chapters = v["chapters"]
        .as_array()
        .into_iter()
        .flatten()
        .take(crate::MAX_SCENES)
        .filter_map(|c| {
            let title = c["tags"]["title"].as_str().unwrap_or("");
            Some(Chapter {
                start: number(c.get("start_time"))?,
                title: title.chars().filter(|c| !c.is_control()).take(200).collect(),
            })
        })
        .collect();
    Ok(Probe { duration: number(v["format"].get("duration")).unwrap_or(0.0), chapters })
}
