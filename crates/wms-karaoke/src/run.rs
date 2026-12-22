// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Running a separator (or one of the install's programs) to its end, reading what it says as it
//! says it, and keeping only the start and the end of that for the log.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::sync::mpsc;
use wms_media::Tail;
use wms_media::proc::{Child, describe_status};

use crate::error::{Error, Result};

/// The environment a program gets on top of the server's own.
#[derive(Debug, Clone, Default)]
pub(crate) struct Env {
    pub set: Vec<(OsString, OsString)>,
    pub remove: Vec<OsString>,
    /// Folders put first on the `PATH`.
    pub path_first: Vec<PathBuf>,
}

impl Env {
    pub fn apply(&self, cmd: &mut Command) {
        for k in &self.remove {
            cmd.env_remove(k);
        }
        cmd.envs(self.set.iter().map(|(k, v)| (k, v)));
        if !self.path_first.is_empty() {
            let old = std::env::var_os("PATH").unwrap_or_default();
            let dirs = self.path_first.iter().cloned().chain(std::env::split_paths(&old));
            if let Ok(path) = std::env::join_paths(dirs) {
                cmd.env("PATH", path);
            }
        }
    }
}

/// One run.
pub(crate) struct Run<'a> {
    pub program: &'a Path,
    pub args: &'a [OsString],
    pub env: &'a Env,
    pub cwd: &'a Path,
    pub low: bool,
    pub timeout: Duration,
}

async fn pump(r: Option<impl AsyncRead + Unpin>, tx: mpsc::Sender<Vec<u8>>) {
    let Some(mut r) = r else { return };
    let mut buf = [0u8; 4096];
    while let Ok(n) = r.read(&mut buf).await {
        if n == 0 || tx.send(buf[..n].to_vec()).await.is_err() {
            break;
        }
    }
}

/// Runs a program to its end. Dropping the future stops it. A program that fails is
/// [`Error::Separator`], with what it said.
pub(crate) async fn run(job: Run<'_>, on_output: &mut (dyn FnMut(&[u8]) + Send)) -> Result<()> {
    let name = job.program.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut child = Child::spawn_with(job.program, job.args, job.low, |c| {
        job.env.apply(c);
        c.current_dir(job.cwd).stdin(Stdio::null());
    })?;
    let out = child.inner_mut().stdout.take();
    let err = child.inner_mut().stderr.take();
    let mut tail = Tail::new(2 << 10, 6 << 10);
    let (tx, mut rx) = mpsc::channel::<Vec<u8>>(16);
    let work = async {
        let drain = async {
            while let Some(piece) = rx.recv().await {
                tail.write(&piece);
                on_output(&piece);
            }
        };
        tokio::join!(pump(out, tx.clone()), pump(err, tx), drain);
        child.wait().await
    };
    let status = tokio::time::timeout(job.timeout, work)
        .await
        .map_err(|_| Error::Separator(format!("{name} was stopped after {} s without finishing", job.timeout.as_secs())))??;
    if status.success() {
        return Ok(());
    }
    Err(Error::Separator(format!("{name}: {}: {}", describe_status(&status), tail.text().trim())))
}

/// Reads the "40%" a separator prints as it goes (Demucs and the others draw a progress bar) and
/// passes on each new figure.
#[derive(Debug, Default)]
pub(crate) struct Percent {
    digits: u32,
    count: u8,
    last: Option<u8>,
}

impl Percent {
    pub fn read(&mut self, bytes: &[u8], say: &mut dyn FnMut(u8)) {
        for &c in bytes {
            match c {
                b'0'..=b'9' if self.count < 3 => {
                    self.digits = self.digits * 10 + u32::from(c - b'0');
                    self.count += 1;
                    continue;
                }
                b'%' if self.count > 0 && self.digits <= 100 => {
                    let p = self.digits as u8;
                    if self.last != Some(p) {
                        self.last = Some(p);
                        say(p);
                    }
                }
                _ => {}
            }
            (self.digits, self.count) = (0, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentages_are_read_from_a_progress_bar_in_pieces() {
        let mut p = Percent::default();
        let mut got = Vec::new();
        for piece in ["  4", "0%|####   | 2.", "5s\r100%|#", "|100%", " 1234% x% 7 %"] {
            p.read(piece.as_bytes(), &mut |n| got.push(n));
        }
        assert_eq!(got, [40, 100]);
    }
}
