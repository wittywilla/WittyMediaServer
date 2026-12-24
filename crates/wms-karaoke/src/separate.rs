// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Separating one song with the program the owner named, run afresh for the song. A song that fails on
//! a graphics card (its memory, its driver) is done again on the processor.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::command::CommandLine;
use crate::error::Result;
use crate::run::{self, Env, Percent, Run};

/// What separating a song needs, besides the song.
pub struct Separation<'a> {
    /// FFmpeg's folder, put first on the program's `PATH`.
    pub ffmpeg_dir: Option<&'a Path>,
    /// Gets how far it is, 0 to 100.
    pub progress: &'a (dyn Fn(u8) + Send + Sync),
    /// The longest the program may take for one song.
    pub timeout: Duration,
}

/// The folder emptied, for a try that starts clean.
async fn fresh(dir: &Path) -> std::io::Result<()> {
    match tokio::fs::remove_dir_all(dir).await {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    tokio::fs::create_dir_all(dir).await
}

impl Separation<'_> {
    fn path_first(&self) -> Vec<PathBuf> {
        self.ffmpeg_dir.map(Path::to_path_buf).into_iter().collect()
    }

    async fn once(&self, command: &CommandLine, input: &Path, work: &Path) -> Result<()> {
        fresh(work).await?;
        let args = command.args(input, work);
        let env = Env { path_first: self.path_first() };
        let mut percent = Percent::default();
        let progress = self.progress;
        let job =
            Run { program: command.program(), args: &args, env: &env, cwd: work, low: true, timeout: self.timeout };
        run::run(job, &mut |bytes| percent.read(bytes, &mut |p| progress(p))).await
    }

    /// Separates `input`; the parts are left somewhere under `work`, which is emptied first.
    pub async fn song(&self, command: &CommandLine, input: &Path, work: &Path) -> Result<()> {
        let Err(error) = self.once(command, input, work).await else { return Ok(()) };
        let Some(cpu) = command.on_processor() else { return Err(error) };
        tracing::warn!(cat = "extras", error = %error, "separating on the graphics card failed; doing it again on the processor");
        self.once(&cpu, input, work).await
    }
}
