// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Running a small command-line tool with a time limit, for the checks that ask the system's own tools.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// What a finished tool said.
#[derive(Debug, Clone, Default)]
pub struct Output {
    /// True when the tool ended with a success status.
    pub success: bool,
    /// What it wrote to its normal output.
    pub stdout: String,
    /// What it wrote to its error output.
    pub stderr: String,
}

/// Why a tool could not be run to the end.
#[derive(Debug, thiserror::Error)]
pub enum ExecError {
    /// The tool could not be started, usually because it is not installed.
    #[error("{0} could not be started: {1}")]
    Start(String, std::io::Error),
    /// The tool did not finish in time and was stopped.
    #[error("{0} did not finish in {1} seconds and was stopped")]
    TooSlow(String, u64),
}

/// Most of a tool's output that is kept, so a chatty tool cannot fill memory.
const KEEP: u64 = 1 << 20;

/// Runs `program` with `args`, waiting at most `limit`. The tool gets no input and, on Windows, no window.
pub fn run(program: &str, args: &[&str], limit: Duration) -> Result<Output, ExecError> {
    run_command(Command::new(program).args(args), program, limit)
}

/// Runs a prepared command the same way as [`run`]; `name` is what messages call it.
pub fn run_command(cmd: &mut Command, name: &str, limit: Duration) -> Result<Output, ExecError> {
    run_with_input(cmd, name, None, limit)
}

/// Like [`run_command`], giving the tool `input` on its standard input (it gets none when `None`).
pub fn run_with_input(
    cmd: &mut Command,
    name: &str,
    input: Option<&str>,
    limit: Duration,
) -> Result<Output, ExecError> {
    cmd.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().map_err(|e| ExecError::Start(name.to_string(), e))?;
    if let (Some(text), Some(mut pipe)) = (input, child.stdin.take()) {
        let text = text.to_string();
        std::thread::spawn(move || {
            use std::io::Write;
            let _ = pipe.write_all(text.as_bytes());
        });
    }
    let take = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut text = Vec::new();
            if let Some(p) = pipe {
                let _ = p.take(KEEP).read_to_end(&mut text);
            }
            String::from_utf8_lossy(&text).into_owned()
        })
    };
    let out = take(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = take(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let start = Instant::now();
    let mut nap = Duration::from_millis(2);
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if start.elapsed() >= limit => break None,
            Ok(None) => {
                std::thread::sleep(nap);
                nap = (nap * 2).min(Duration::from_millis(100));
            }
            Err(e) => return Err(ExecError::Start(name.to_string(), e)),
        }
    };
    let Some(status) = status else {
        let _ = child.kill();
        let _ = child.wait();
        let _ = out.join();
        let _ = err.join();
        return Err(ExecError::TooSlow(name.to_string(), limit.as_secs()));
    };
    Ok(Output {
        success: status.success(),
        stdout: out.join().unwrap_or_default(),
        stderr: err.join().unwrap_or_default(),
    })
}

/// True when a program of this name is found on the search path.
pub fn on_path(program: &str) -> bool {
    find_on_path(program).is_some()
}

/// The full path of a program on the search path, if there is one.
pub fn find_on_path(program: &str) -> Option<std::path::PathBuf> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let plain = dir.join(program);
        if plain.is_file() {
            return Some(plain);
        }
        if cfg!(windows) {
            let exe = dir.join(format!("{program}.exe"));
            if exe.is_file() {
                return Some(exe);
            }
        }
    }
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::unwrap_in_result)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_tool_is_said_plainly() {
        let e = run("wms-no-such-tool-here", &[], Duration::from_secs(1)).unwrap_err();
        assert!(e.to_string().contains("could not be started"));
    }

    #[cfg(unix)]
    #[test]
    fn output_is_kept_and_slow_tools_are_stopped() {
        let o = run("echo", &["hello"], Duration::from_secs(5)).unwrap();
        assert!(o.success && o.stdout.trim() == "hello");
        let e = run("sleep", &["5"], Duration::from_millis(100)).unwrap_err();
        assert!(matches!(e, ExecError::TooSlow(..)));
    }
}
