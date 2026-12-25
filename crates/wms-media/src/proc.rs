// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Running FFmpeg, ffprobe and helper programs as child processes (LIB2-082, LIB2-113, LIB2-114).
//!
//! Every child is killed when its handle is dropped, so cancelling a request (dropping its future) stops the
//! program. Background work runs at low priority. On Linux a child also ends when the server dies, however it
//! dies; see [`child_shim`]. Output is bounded: a program can't make the server hold more than it was allowed.

use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;

use crate::error::{MediaError, Result};
use crate::redact::redact_args;
use crate::tail::Tail;

/// Writes a program (a shell script) that is ready to run, for stand-ins in tests.
///
/// A child of this process writes it, so this process never holds the file open for writing. Otherwise a test in
/// another thread that forks at that moment carries the write handle into its child, and running the script fails
/// with "Text file busy" on Linux.
#[cfg(unix)]
pub fn write_program(path: &Path, script: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut child = std::process::Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()?;
    let written = child.stdin.take().map_or(Ok(()), |mut stdin| stdin.write_all(script.as_bytes()));
    let status = child.wait()?;
    written?;
    if status.success() { Ok(()) } else { Err(std::io::Error::other(format!("writing {} failed", path.display()))) }
}

/// The nice value for background jobs (Unix). The same as 0.9 gave a conversion.
pub const LOW_NICE: i32 = 15;
/// BELOW_NORMAL_PRIORITY_CLASS (Windows).
#[cfg(windows)]
const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
/// CREATE_NO_WINDOW (Windows): the server often runs from the tray with no console, so FFmpeg never opens one.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// How to run a job.
#[derive(Debug, Clone)]
pub struct RunOptions {
    /// Give other work the processor first (nobody is waiting for this job).
    pub low_priority: bool,
    /// The most standard output kept. A program that writes more is stopped.
    pub stdout_limit: usize,
    /// How much of the start of standard error is kept.
    pub stderr_head: usize,
    /// How much of the end of standard error is kept.
    pub stderr_end: usize,
    /// Stop the program after this long.
    pub timeout: Option<Duration>,
}

impl Default for RunOptions {
    fn default() -> Self {
        RunOptions {
            low_priority: false,
            stdout_limit: 64 << 20,
            stderr_head: 2 << 10,
            stderr_end: 8 << 10,
            timeout: None,
        }
    }
}

/// What a finished job gave.
#[derive(Debug)]
pub struct Output {
    /// Standard output.
    pub stdout: Vec<u8>,
    /// What the program said on standard error (the start and the end of it).
    pub stderr: String,
    /// How it ended.
    pub status: ExitStatus,
}

impl Output {
    /// Whether it ended well.
    pub fn success(&self) -> bool {
        self.status.success()
    }
}

/// How an exit reads in a message.
pub fn describe_status(status: &ExitStatus) -> String {
    if let Some(code) = status.code() {
        return format!("exit code {code}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            return format!("killed by signal {sig}");
        }
    }
    "ended abnormally".to_string()
}

fn program_name(program: &Path) -> String {
    let name = program.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    name.strip_suffix(".exe").map(str::to_owned).unwrap_or(name)
}

/// What is really started for `program`: itself, or what puts it in its box first. FFmpeg and ffprobe get the box
/// [`crate::boxed`] makes from their arguments, and the box is not left out when it can't be made: then nothing starts.
fn launched(program: &Path, args: &[OsString], low: bool, memory: u64) -> std::io::Result<(OsString, Vec<OsString>)> {
    if child_shim::enabled() {
        let policy = crate::boxed::policy(program, args).map(|mut p| {
            // A graphics driver reserves far more than it uses.
            if p.devices.is_empty() {
                p.memory = memory;
            }
            p
        });
        #[cfg(target_os = "linux")]
        {
            let policy = match &policy {
                Some(p) => serde_json::to_string(p).map_err(std::io::Error::other)?,
                None => child_shim::NO_BOX.to_owned(),
            };
            let exe = wms_sandbox::own_program()?;
            let nice = if low { LOW_NICE } else { 0 };
            let args = child_shim::shim_args(std::process::id(), nice, &policy, program, args);
            return Ok((exe.into_os_string(), args));
        }
        #[cfg(target_os = "macos")]
        if let Some(p) = policy {
            let mut line = wms_sandbox::seatbelt(&p, program);
            line.extend(args.iter().cloned());
            let first = line.remove(0);
            return Ok((first, line));
        }
        #[cfg(windows)]
        if let Some(p) = policy {
            let line = crate::boxed::windows::box_args(&p, program, args)?;
            return Ok((std::env::current_exe()?.into_os_string(), line));
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
        let _ = policy;
    }
    let _ = (low, memory);
    Ok((program.as_os_str().to_owned(), args.to_vec()))
}

/// The command for a caller that waits for a program without the server's runtime: the same box as every other start.
///
/// # Errors
/// The box can't be made.
pub fn std_command(program: &Path, args: &[OsString]) -> std::io::Result<std::process::Command> {
    let (program, args) = launched(program, args, false, crate::boxed::JOB_MEMORY)?;
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    Ok(cmd)
}

/// Builds the command: stdin closed unless the caller says otherwise, piped output, killed when dropped, never a window on Windows.
fn command(program: &Path, args: &[OsString], low: bool, memory: u64) -> std::io::Result<Command> {
    let (first, args) = launched(program, args, low, memory)?;
    let mut cmd = Command::new(first);
    cmd.args(args);
    Ok(finish(cmd, low))
}

fn finish(mut cmd: Command, low: bool) -> Command {
    cmd.kill_on_drop(true);
    #[cfg(windows)]
    {
        let mut flags = CREATE_NO_WINDOW;
        if low {
            flags |= BELOW_NORMAL_PRIORITY_CLASS;
        }
        cmd.creation_flags(flags);
    }
    #[cfg(not(windows))]
    let _ = low;
    cmd
}

/// Asks the system to give other work the processor first. A request about a process that has just started: a
/// failure changes nothing that matters.
#[cfg(unix)]
fn lower_priority(pid: Option<u32>) {
    if let Some(pid) = pid.and_then(|p| rustix::process::Pid::from_raw(p as i32)) {
        let _ = rustix::process::setpriority_process(Some(pid), LOW_NICE);
    }
}

#[cfg(not(unix))]
fn lower_priority(_pid: Option<u32>) {}

/// A program left running between jobs, for the caller to talk to and wait for.
pub struct Child {
    inner: tokio::process::Child,
}

impl Child {
    /// Starts a program with no window of its own, at low priority when `low` is set. The caller pipes what it wants
    /// through [`Child::inner_mut`]; the program is killed when this is dropped.
    pub fn spawn(program: &Path, args: &[OsString], low: bool, stdout: Stdio, stderr: Stdio) -> Result<Child> {
        Child::spawn_with_stdin(program, args, low, Stdio::null(), stdout, stderr)
    }

    /// As [`Child::spawn`], with the program's standard input given: a pipe that the caller writes through
    /// [`Child::inner_mut`] (`stdin.take()`), for bytes that must not be passed to the program as a path.
    pub fn spawn_with_stdin(
        program: &Path,
        args: &[OsString],
        low: bool,
        stdin: Stdio,
        stdout: Stdio,
        stderr: Stdio,
    ) -> Result<Child> {
        Child::spawn_limited(program, args, low, stdin, stdout, stderr, 0)
    }

    fn spawn_limited(
        program: &Path,
        args: &[OsString],
        low: bool,
        stdin: Stdio,
        stdout: Stdio,
        stderr: Stdio,
        memory: u64,
    ) -> Result<Child> {
        let failed = |source| MediaError::Io { program: program_name(program), source };
        let mut cmd = command(program, args, low, memory).map_err(failed)?;
        cmd.stdin(stdin).stdout(stdout).stderr(stderr);
        let inner = cmd.spawn().map_err(|source| MediaError::Io { program: program_name(program), source })?;
        if low {
            lower_priority(inner.id());
        }
        Ok(Child { inner })
    }

    /// As [`Child::spawn`] for a program that needs more than arguments: `setup` may set its environment and
    /// folder, and pipe its standard input, which is otherwise closed. Its standard output and error are piped
    /// unless `setup` says otherwise.
    pub fn spawn_with(program: &Path, args: &[OsString], low: bool, setup: impl FnOnce(&mut Command)) -> Result<Child> {
        let failed = |source| MediaError::Io { program: program_name(program), source };
        let mut cmd = command(program, args, low, 0).map_err(failed)?;
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        setup(&mut cmd);
        let inner = cmd.spawn().map_err(|source| MediaError::Io { program: program_name(program), source })?;
        if low {
            lower_priority(inner.id());
        }
        Ok(Child { inner })
    }

    /// The process id, until it has been waited for.
    pub fn id(&self) -> Option<u32> {
        self.inner.id()
    }

    /// The underlying process, for its pipes.
    pub fn inner_mut(&mut self) -> &mut tokio::process::Child {
        &mut self.inner
    }

    /// Waits for it to end.
    pub async fn wait(&mut self) -> std::io::Result<ExitStatus> {
        self.inner.wait().await
    }

    /// Ends it now.
    pub async fn kill(&mut self) -> std::io::Result<()> {
        self.inner.kill().await
    }

    /// Holds it still, so it gives up the processor at once and can carry on exactly where it was. False where the
    /// system can't (Windows).
    pub fn suspend(&self) -> bool {
        self.signal_stop_cont(true)
    }

    /// Lets a held program go on.
    pub fn resume(&self) -> bool {
        self.signal_stop_cont(false)
    }

    #[cfg(unix)]
    fn signal_stop_cont(&self, stop: bool) -> bool {
        let Some(pid) = self.id().and_then(|p| rustix::process::Pid::from_raw(p as i32)) else { return false };
        let sig = if stop { rustix::process::Signal::STOP } else { rustix::process::Signal::CONT };
        rustix::process::kill_process(pid, sig).is_ok()
    }

    #[cfg(not(unix))]
    fn signal_stop_cont(&self, _stop: bool) -> bool {
        // Windows would need NtSuspendProcess, which is not reachable without unsafe code.
        false
    }
}

async fn read_limited<R: AsyncRead + Unpin>(mut r: R, limit: usize) -> std::io::Result<(Vec<u8>, bool)> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; 16 << 10];
    loop {
        let n = r.read(&mut buf).await?;
        if n == 0 {
            return Ok((out, false));
        }
        if out.len() + n > limit {
            return Ok((out, true));
        }
        out.extend_from_slice(&buf[..n]);
    }
}

async fn read_tail<R: AsyncRead + Unpin>(mut r: R, mut tail: Tail) -> Tail {
    let mut buf = vec![0u8; 16 << 10];
    while let Ok(n) = r.read(&mut buf).await {
        if n == 0 {
            break;
        }
        tail.write(&buf[..n]);
    }
    tail
}

/// Runs a short job and waits for it, returning what it wrote. A job that fails to start is an error; one that runs
/// and fails is an `Output` with a status, so the caller can read what it said. Dropping the future stops the program.
/// A line at debug level records how it ended, with the command line as the log may hold it.
pub async fn run(program: &Path, args: &[OsString], opts: &RunOptions) -> Result<Output> {
    let name = program_name(program);
    let started = Instant::now();
    // A job that ends by itself is held to an amount of memory as well as to its time.
    let memory = match opts.timeout {
        Some(_) if name.starts_with("ffprobe") => crate::boxed::PROBE_MEMORY,
        Some(_) => crate::boxed::JOB_MEMORY,
        None => 0,
    };
    let mut child =
        Child::spawn_limited(program, args, opts.low_priority, Stdio::null(), Stdio::piped(), Stdio::piped(), memory)?;
    let stdout = child.inner.stdout.take();
    let stderr = child.inner.stderr.take();
    let limit = opts.stdout_limit;
    let tail = Tail::new(opts.stderr_head, opts.stderr_end);
    let work = async {
        let out = async {
            match stdout {
                Some(s) => read_limited(s, limit).await,
                None => Ok((Vec::new(), false)),
            }
        };
        let err = async {
            match stderr {
                Some(s) => read_tail(s, tail).await,
                None => Tail::default(),
            }
        };
        let (out, err) = tokio::join!(out, err);
        (out, err)
    };
    let waited = match opts.timeout {
        Some(t) => tokio::time::timeout(t, work).await.ok(),
        None => Some(work.await),
    };
    let Some((out, err)) = waited else {
        let _ = child.kill().await;
        return Err(MediaError::TimedOut { program: name, seconds: opts.timeout.map_or(0, |t| t.as_secs()) });
    };
    let (stdout, too_much) = out.map_err(|source| MediaError::Io { program: name.clone(), source })?;
    if too_much {
        let _ = child.kill().await;
        return Err(MediaError::TooMuchOutput { program: name, limit });
    }
    let status = child.wait().await.map_err(|source| MediaError::Io { program: name.clone(), source })?;
    tracing::debug!(
        target: "transcode",
        program = %name,
        args = %redact_args(args),
        elapsed_ms = started.elapsed().as_millis() as u64,
        status = %describe_status(&status),
        "process ended"
    );
    Ok(Output { stdout, stderr: err.text(), status })
}

/// As [`run`], and a program that ends badly is an error that carries what it said.
pub async fn run_checked(program: &Path, args: &[OsString], opts: &RunOptions) -> Result<Output> {
    let out = run(program, args, opts).await?;
    if out.success() {
        return Ok(out);
    }
    Err(MediaError::Failed {
        program: program_name(program),
        status: describe_status(&out.status),
        stderr: crate::formats::short_formats(out.stderr.trim()),
    })
}

/// Arguments from plain strings.
pub fn args<I, S>(items: I) -> Vec<OsString>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    items.into_iter().map(|s| s.as_ref().to_owned()).collect()
}

/// The Linux way for a child to end with the server (LIB2-114).
///
/// `PR_SET_PDEATHSIG` has to be set in the child, between fork and exec, and Rust's way to run code there
/// (`pre_exec`) is `unsafe`. So a program's start goes through the server's own executable: [`child_shim::run_if_asked`]
/// (called first thing in `main`) sets the signal, checks the server is still there, sets the priority, and replaces
/// itself with the real program. The signal survives the exec. Without that call in `main`, children are started
/// directly and are only killed when their handle is dropped, which a crash of the server doesn't do.
///
/// The signal goes when the thread that started the child ends, not the process; tokio's worker threads live as
/// long as the runtime, and that is where children are started.
pub mod child_shim {
    use std::ffi::OsString;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// The first argument that asks for the shim.
    pub const FLAG: &str = "--wms-exec-child";

    static ENABLED: AtomicBool = AtomicBool::new(false);

    /// Call first thing in `main`. If this process was started as the shim (Linux) it never returns. Otherwise it
    /// turns on, for children started from here, the shim on Linux and FFmpeg's box where there is one. On Windows the
    /// box and its bridge are this program too, started with their own arguments.
    pub fn run_if_asked() {
        #[cfg(target_os = "linux")]
        {
            let args: Vec<OsString> = std::env::args_os().collect();
            if args.get(1).is_some_and(|a| a == FLAG) {
                run_shim(&args[2..]);
            }
        }
        #[cfg(windows)]
        crate::boxed::windows::run_if_asked();
        ENABLED.store(true, Ordering::Relaxed);
    }

    /// Whether children are started through the shim.
    pub fn enabled() -> bool {
        ENABLED.load(Ordering::Relaxed)
    }

    /// In place of a box, for a program that gets none.
    pub const NO_BOX: &str = "-";

    /// The arguments the shim takes: the server's pid, the nice value (0 for none), the box (or [`NO_BOX`]), then the
    /// program and its arguments.
    pub fn shim_args(
        parent: u32,
        nice: i32,
        policy: &str,
        program: &std::path::Path,
        args: &[OsString],
    ) -> Vec<OsString> {
        let mut v = vec![
            FLAG.into(),
            parent.to_string().into(),
            nice.to_string().into(),
            policy.into(),
            program.as_os_str().to_owned(),
        ];
        v.extend(args.iter().cloned());
        v
    }

    #[cfg(target_os = "linux")]
    fn run_shim(rest: &[OsString]) -> ! {
        use std::os::unix::process::CommandExt;
        let bail = |why: &str| -> ! {
            eprintln!("wms child shim: {why}");
            std::process::exit(127)
        };
        let [parent, nice, policy, program, program_args @ ..] = rest else { bail("too few arguments") };
        let parent: u32 = parent.to_string_lossy().parse().unwrap_or_else(|_| bail("bad parent"));
        let nice: i32 = nice.to_string_lossy().parse().unwrap_or(0);
        if rustix::process::set_parent_process_death_signal(Some(rustix::process::Signal::KILL)).is_err() {
            bail("can't set the death signal");
        }
        // The server may have gone between the start and the signal being set.
        if rustix::process::getppid().map(|p| p.as_raw_nonzero().get() as u32) != Some(parent) {
            std::process::exit(1);
        }
        if nice != 0 {
            // An absolute value, not a step: the parent setting the same value on this pid then changes nothing.
            let _ = rustix::process::setpriority_process(None, nice);
        }
        if policy != NO_BOX {
            let why = wms_sandbox::become_boxed(&policy.to_string_lossy(), program, program_args.to_vec());
            bail(&why)
        }
        let err = std::process::Command::new(program).args(program_args).exec();
        bail(&format!("can't start {}: {err}", program.to_string_lossy()))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn the_shim_gets_what_it_needs_in_order() {
        let a = child_shim::shim_args(7, 15, "-", Path::new("/bin/ffmpeg"), &args(["-i", "a b"]));
        let a: Vec<String> = a.iter().map(|s| s.to_string_lossy().into_owned()).collect();
        assert_eq!(a, ["--wms-exec-child", "7", "15", "-", "/bin/ffmpeg", "-i", "a b"]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn run_gives_output_and_bounds_it() {
        let sh = PathBuf::from("/bin/sh");
        let out = run_checked(&sh, &args(["-c", "echo hi; echo oops >&2"]), &RunOptions::default()).await.unwrap();
        assert_eq!(out.stdout, b"hi\n");
        assert_eq!(out.stderr.trim(), "oops");
        let big = RunOptions { stdout_limit: 100, ..RunOptions::default() };
        let err = run(&sh, &args(["-c", "yes | head -c 100000"]), &big).await.unwrap_err();
        assert!(matches!(err, MediaError::TooMuchOutput { .. }), "{err}");
        let failed = run_checked(&sh, &args(["-c", "echo no >&2; exit 3"]), &RunOptions::default()).await.unwrap_err();
        assert!(failed.to_string().contains("exit code 3") && failed.to_string().contains("no"), "{failed}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_slow_job_is_stopped() {
        let opts = RunOptions { timeout: Some(Duration::from_millis(200)), ..RunOptions::default() };
        let started = Instant::now();
        let err = run(Path::new("/bin/sleep"), &args(["30"]), &opts).await.unwrap_err();
        assert!(matches!(err, MediaError::TimedOut { .. }), "{err}");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_background_job_runs_at_low_priority_and_can_be_held() {
        let mut c =
            Child::spawn(Path::new("/bin/sh"), &args(["-c", "sleep 30"]), true, Stdio::null(), Stdio::null()).unwrap();
        let pid = rustix::process::Pid::from_raw(c.id().unwrap() as i32).unwrap();
        // Give the setpriority request a moment to have been made (it is made before spawn returns).
        let nice = rustix::process::getpriority_process(Some(pid)).unwrap();
        // A test run that is itself at a lower priority stays there: only root may raise one.
        let own = rustix::process::getpriority_process(None).unwrap();
        assert_eq!(nice, LOW_NICE.max(own));
        assert!(c.suspend());
        assert!(c.resume());
        c.kill().await.unwrap();
    }

    #[tokio::test]
    async fn a_missing_program_is_an_error_not_a_panic() {
        let err = run(Path::new("wms-no-such-program"), &[], &RunOptions::default()).await.unwrap_err();
        assert!(matches!(err, MediaError::Io { .. }));
    }
}
