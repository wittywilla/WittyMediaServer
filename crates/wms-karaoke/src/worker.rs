// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A separator kept running between songs. Starting Python, importing PyTorch and loading the model
//! costs far more than separating a song does, so the program is started once and given one song
//! after another; after an idle time it is stopped, and its memory comes back.
//!
//! The program says `READY` once, then for each line of JSON it is given (`input`, `output`) says
//! `DONE` or `FAIL <why>`. What it prints on standard error holds its progress.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::ChildStdin;
use tokio::sync::{Mutex, mpsc};
use tokio::task::AbortHandle;
use wms_media::Tail;
use wms_media::proc::Child;

use crate::run::{Env, Percent};

/// How long the worker stays with nothing to do.
pub const IDLE: Duration = Duration::from_secs(600);
/// How long on a machine without much memory to lend.
pub const IDLE_SMALL: Duration = Duration::from_secs(120);

/// What the worker is started with. A different one means a different worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerCommand {
    /// The program.
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<OsString>,
    /// Added to its environment.
    pub env: Vec<(OsString, OsString)>,
    /// Folders put first on its `PATH` (FFmpeg's, which Demucs reads songs with).
    pub path_first: Vec<PathBuf>,
    /// The folder it runs in.
    pub cwd: PathBuf,
    /// Whether it gives way to other work.
    pub low_priority: bool,
}

/// Why a song wasn't separated.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WorkerError {
    /// The song failed; the worker is still there for the next.
    #[error("the separator couldn't do this song: {0}")]
    Song(String),
    /// The worker is gone: it couldn't be started, died or took too long.
    #[error("the separator stopped: {0}")]
    Gone(String),
}

type Listener = Arc<StdMutex<Option<mpsc::UnboundedSender<u8>>>>;

struct Proc {
    // Killed when dropped.
    _child: Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
    listener: Listener,
    said: Arc<StdMutex<Tail>>,
    command: WorkerCommand,
}

impl Proc {
    fn last_words(&self) -> String {
        self.said.lock().map(|t| t.text().trim().to_owned()).unwrap_or_default()
    }
}

#[derive(Default)]
struct Held {
    proc: Option<Proc>,
    timer: Option<AbortHandle>,
}

/// The one long-running separator. One song at a time.
pub struct Worker {
    held: Arc<Mutex<Held>>,
    idle: Duration,
    ready_timeout: Duration,
    song_timeout: Duration,
    starts: AtomicU64,
}

/// The longest line of the worker's that is read.
const MAX_LINE: usize = 8 << 10;

async fn lines(mut r: impl AsyncRead + Unpin, tx: mpsc::Sender<String>) {
    let mut line = Vec::new();
    let mut buf = [0u8; 1024];
    while let Ok(n) = r.read(&mut buf).await {
        if n == 0 {
            break;
        }
        for &b in &buf[..n] {
            if b == b'\n' {
                let text = String::from_utf8_lossy(&line).trim().to_owned();
                line.clear();
                if tx.send(text).await.is_err() {
                    return;
                }
            } else if line.len() < MAX_LINE {
                line.push(b);
            }
        }
    }
}

async fn chatter(mut r: impl AsyncRead + Unpin, said: Arc<StdMutex<Tail>>, listener: Listener) {
    let mut percent = Percent::default();
    let mut buf = [0u8; 4096];
    while let Ok(n) = r.read(&mut buf).await {
        if n == 0 {
            break;
        }
        if let Ok(mut t) = said.lock() {
            t.write(&buf[..n]);
        }
        percent.read(&buf[..n], &mut |p| {
            if let Ok(l) = listener.lock()
                && let Some(tx) = l.as_ref()
            {
                let _ = tx.send(p);
            }
        });
    }
}

impl Worker {
    /// A worker that leaves after `idle`.
    pub fn new(idle: Duration) -> Worker {
        Worker {
            held: Arc::default(),
            idle,
            ready_timeout: Duration::from_secs(600),
            song_timeout: Duration::from_secs(45 * 60),
            starts: AtomicU64::new(0),
        }
    }

    /// Changes how long it may take to get ready, and to do one song.
    pub fn with_timeouts(mut self, ready: Duration, song: Duration) -> Worker {
        (self.ready_timeout, self.song_timeout) = (ready, song);
        self
    }

    /// How many times the program has been started.
    pub fn starts(&self) -> u64 {
        self.starts.load(Ordering::Relaxed)
    }

    /// Whether the program is there now.
    pub async fn running(&self) -> bool {
        match self.held.try_lock() {
            Ok(mut h) => h.proc.as_mut().is_some_and(|p| matches!(p._child.inner_mut().try_wait(), Ok(None))),
            Err(_) => true, // a song is in hand
        }
    }

    /// Stops the program, after the song in hand.
    pub async fn stop(&self) {
        let mut held = self.held.lock().await;
        if let Some(t) = held.timer.take() {
            t.abort();
        }
        if let Some(mut p) = held.proc.take() {
            let _ = p._child.kill().await;
        }
    }

    async fn start(&self, command: &WorkerCommand) -> Result<Proc, WorkerError> {
        let env = Env { set: command.env.clone(), remove: Vec::new(), path_first: command.path_first.clone() };
        let mut child = Child::spawn_with(&command.program, &command.args, command.low_priority, |c| {
            env.apply(c);
            c.current_dir(&command.cwd).stdin(Stdio::piped());
        })
        .map_err(|e| WorkerError::Gone(e.to_string()))?;
        self.starts.fetch_add(1, Ordering::Relaxed);
        let inner = child.inner_mut();
        let (Some(stdin), Some(out), Some(err)) = (inner.stdin.take(), inner.stdout.take(), inner.stderr.take()) else {
            return Err(WorkerError::Gone("it has no pipes".into()));
        };
        let (tx, rx) = mpsc::channel(8);
        let said = Arc::new(StdMutex::new(Tail::new(1 << 10, 4 << 10)));
        let listener = Listener::default();
        tokio::spawn(lines(out, tx));
        let talking = tokio::spawn(chatter(err, said.clone(), listener.clone()));
        let mut p = Proc { _child: child, stdin, lines: rx, listener, said, command: command.clone() };
        let ready = tokio::time::timeout(self.ready_timeout, async {
            while let Some(line) = p.lines.recv().await {
                if line == "READY" {
                    return true;
                }
            }
            false
        })
        .await;
        match ready {
            Ok(true) => Ok(p),
            Ok(false) => {
                let _ = tokio::time::timeout(Duration::from_secs(1), talking).await;
                Err(WorkerError::Gone(format!("it ended as it started: {}", p.last_words())))
            }
            Err(_) => Err(WorkerError::Gone(format!("it wasn't ready after {} s", self.ready_timeout.as_secs()))),
        }
    }

    /// Has the worker separate one song into the empty folder `output`, starting it when it isn't
    /// running (or was started differently). Dropping the future stops the program, since a song
    /// can't be given up half way.
    pub async fn separate(
        &self,
        command: &WorkerCommand,
        input: &str,
        output: &str,
        progress: &(dyn Fn(u8) + Send + Sync),
    ) -> Result<(), WorkerError> {
        let mut held = self.held.lock().await;
        if let Some(t) = held.timer.take() {
            t.abort();
        }
        // Taken out while a song is in hand: a future dropped half way takes the program with it.
        let kept = held.proc.take().and_then(|mut p| {
            let alive = matches!(p._child.inner_mut().try_wait(), Ok(None));
            (alive && p.command == *command).then_some(p)
        });
        let mut p = match kept {
            Some(p) => p,
            None => self.start(command).await?,
        };
        let (tx, mut percents) = mpsc::unbounded_channel();
        if let Ok(mut l) = p.listener.lock() {
            *l = Some(tx);
        }
        let mut job = serde_json::json!({"input": input, "output": output}).to_string();
        job.push('\n');
        if p.stdin.write_all(job.as_bytes()).await.is_err() || p.stdin.flush().await.is_err() {
            return Err(WorkerError::Gone(format!("it had left: {}", p.last_words())));
        }
        let answer = tokio::time::timeout(self.song_timeout, async {
            loop {
                tokio::select! {
                    biased;
                    Some(n) = percents.recv() => progress(n),
                    line = p.lines.recv() => match line {
                        Some(l) if l == "DONE" || l.starts_with("DONE ") => return Ok(Ok(())),
                        Some(l) if l == "FAIL" || l.starts_with("FAIL ") => {
                            return Ok(Err(WorkerError::Song(l[4..].trim().to_owned())));
                        }
                        Some(_) => {}
                        None => return Err(()),
                    },
                }
            }
        })
        .await;
        if let Ok(mut l) = p.listener.lock() {
            *l = None;
        }
        let result = match answer {
            Ok(Ok(result)) => result,
            Ok(Err(())) => {
                tokio::time::sleep(Duration::from_millis(50)).await; // its last words
                return Err(WorkerError::Gone(format!("it ended before the song was done: {}", p.last_words())));
            }
            Err(_) => return Err(WorkerError::Gone(format!("a song took over {} s", self.song_timeout.as_secs()))),
        };
        held.proc = Some(p);
        let (shared, idle) = (self.held.clone(), self.idle);
        held.timer = Some(
            tokio::spawn(async move {
                tokio::time::sleep(idle).await;
                // Closing its input and dropping it ends the program.
                drop(shared.lock().await.proc.take());
            })
            .abort_handle(),
        );
        result
    }
}

/// `args` with the graphics card swapped for the processor, or None when they name no card.
pub(crate) fn on_processor(args: &[OsString]) -> Option<Vec<OsString>> {
    let mut out = args.to_vec();
    let mut changed = false;
    for i in 0..out.len().saturating_sub(1) {
        if matches!(out[i].to_str(), Some("-d" | "--device" | "--provider")) && out[i + 1] != "cpu" {
            out[i + 1] = "cpu".into();
            changed = true;
        }
    }
    changed.then_some(out)
}

/// The script the installed Demucs runs as the worker.
pub(crate) const WORKER_SCRIPT: &str = include_str!("../python/demucs_worker.py");
/// Runs the model through ONNX Runtime, for DirectML.
pub(crate) const ONNX_SCRIPT: &str = include_str!("../python/demucs_onnx.py");
/// Their names in the separator's folder.
pub(crate) const WORKER_SCRIPT_FILE: &str = "demucs_worker.py";
pub(crate) const ONNX_SCRIPT_FILE: &str = "demucs_onnx.py";

/// Puts a script in the folder, if what's there isn't this version's.
pub(crate) fn write_script(dir: &Path, name: &str, text: &str) -> std::io::Result<()> {
    let path = dir.join(name);
    if std::fs::read(&path).is_ok_and(|old| old == text.as_bytes()) {
        return Ok(());
    }
    std::fs::write(path, text)
}
