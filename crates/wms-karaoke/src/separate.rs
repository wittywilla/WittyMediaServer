// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Separating one song: the installed Demucs through the worker, any other separator as a program
//! for this song. A song that fails on a graphics card (its memory, its driver) is done again on the
//! processor, which always works.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::error::{Error, Result};
use crate::find::Found;
use crate::run::{self, Env, Percent, Run};
use crate::worker::{self, Worker, WorkerCommand, WorkerError};

/// What separating a song needs, besides the song.
pub struct Separation<'a> {
    /// The kept-running worker, for the installed Demucs.
    pub worker: &'a Worker,
    /// FFmpeg's folder, put first on the separator's `PATH`.
    pub ffmpeg_dir: Option<&'a Path>,
    /// Gets how far it is, 0 to 100.
    pub progress: &'a (dyn Fn(u8) + Send + Sync),
    /// The longest one program may take for one song.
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

/// The processor's way of doing what `found` does on a card.
fn processor(found: &Found) -> Option<Found> {
    let command = found.command.on_processor()?;
    let mut out = Found { command, ..found.clone() };
    out.worker = found.worker.as_deref().map(|a| worker::on_processor(a).unwrap_or_else(|| a.to_vec()));
    out.accel = found.accel.map(|_| crate::Accel::Cpu);
    Some(out)
}

impl Separation<'_> {
    fn path_first(&self) -> Vec<PathBuf> {
        self.ffmpeg_dir.map(Path::to_path_buf).into_iter().collect()
    }

    /// One try, with `found` as it is. Says whether the failure was the program going away.
    async fn once(&self, found: &Found, input: &Path, work: &Path) -> std::result::Result<(), (bool, Error)> {
        fresh(work).await.map_err(|e| (false, e.into()))?;
        // The installed Demucs stays running. A name that isn't text can't be told to it.
        if let (Some(args), Some(i), Some(o)) = (&found.worker, input.to_str(), work.to_str()) {
            let program = found.command.program().to_path_buf();
            let command = WorkerCommand {
                program,
                args: args.clone(),
                env: found.env.clone(),
                path_first: self.path_first(),
                cwd: work.parent().unwrap_or(work).to_path_buf(),
                // On the processor it gives way to everything else; on a card it takes nothing a film
                // would miss, and at low priority a busy machine can keep it from even starting.
                low_priority: !found.command.on_graphics(),
            };
            return self.worker.separate(&command, i, o, self.progress).await.map_err(|e| match e {
                WorkerError::Song(why) => (false, Error::Song(why)),
                WorkerError::Gone(why) => (true, Error::Separator(why)),
            });
        }
        let args = found.command.args(input, work);
        let env = Env { set: found.env.clone(), remove: Vec::new(), path_first: self.path_first() };
        let mut percent = Percent::default();
        let progress = self.progress;
        let job = Run {
            program: found.command.program(),
            args: &args,
            env: &env,
            cwd: work,
            low: true,
            timeout: self.timeout,
        };
        run::run(job, &mut |bytes| percent.read(bytes, &mut |p| progress(p))).await.map_err(|e| (false, e))
    }

    /// Separates `input`; the parts are left somewhere under `work`, which is emptied first.
    pub async fn song(&self, found: &Found, input: &Path, work: &Path) -> Result<()> {
        let (gone, error) = match self.once(found, input, work).await {
            Ok(()) => return Ok(()),
            Err(e) => e,
        };
        if let Some(cpu) = processor(found) {
            tracing::warn!(cat = "extras", error = %error, "separating on the graphics card failed; doing it again on the processor");
            return self.once(&cpu, input, work).await.map_err(|(_, e)| e);
        }
        if gone {
            tracing::warn!(cat = "extras", error = %error, "the separator stopped; starting it again");
            return self.once(found, input, work).await.map_err(|(_, e)| e);
        }
        Err(error)
    }
}
