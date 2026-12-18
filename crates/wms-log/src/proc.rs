// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How child programs (FFmpeg, helpers) ended: the last of what they said, kept in a bounded space, and a reason in
//! words from the exit code or the signal.

use std::process::ExitStatus;

const HEAD: usize = 2 << 10;
const END: usize = 14 << 10;

/// Keeps a bounded part of what a child printed: the start (what it was doing) and the end (why it stopped). It never
/// fails, so a child is never held up or killed by its log.
#[derive(Debug, Default)]
pub struct Tail {
    head: Vec<u8>,
    end: Vec<u8>,
    total: u64,
}

impl Tail {
    /// Keeps what it can of `bytes`.
    pub fn push(&mut self, mut bytes: &[u8]) {
        self.total += bytes.len() as u64;
        let room = HEAD.saturating_sub(self.head.len()).min(bytes.len());
        self.head.extend_from_slice(&bytes[..room]);
        bytes = &bytes[room..];
        if bytes.len() >= END {
            self.end = bytes[bytes.len() - END..].to_vec();
            return;
        }
        self.end.extend_from_slice(bytes);
        if self.end.len() > 2 * END {
            self.end.drain(..self.end.len() - END);
        }
    }

    /// Whether nothing was written.
    pub fn is_empty(&self) -> bool {
        self.total == 0
    }

    /// What was kept, with a note of what wasn't.
    pub fn text(&self) -> String {
        let end = &self.end[self.end.len().saturating_sub(END)..];
        let kept = (self.head.len() + end.len()) as u64;
        let mut s = String::from_utf8_lossy(&self.head).into_owned();
        if self.total > kept {
            s.push_str(&format!("\n...[{} bytes cut]...\n", self.total - kept));
        }
        s.push_str(&String::from_utf8_lossy(end));
        s.trim().to_string()
    }

    /// Up to the last `n` bytes.
    pub fn last(&self, n: usize) -> String {
        let src = if self.end.is_empty() { &self.head } else { &self.end };
        String::from_utf8_lossy(&src[src.len().saturating_sub(n)..]).trim().to_string()
    }
}

/// Windows' ways for a program to die, as exit codes.
const WINDOWS_EXITS: &[(u32, &str)] = &[
    (0xC000_0005, "crashed: it read or wrote memory it doesn't own (access violation)"),
    (0xC000_001D, "crashed: this processor doesn't have an instruction it uses"),
    (0xC000_0017, "ran out of memory"),
    (0xC000_00FD, "crashed: stack overflow"),
    (0xC000_0135, "could not start: a DLL it needs is missing"),
    (0xC000_0139, "could not start: a DLL it needs is the wrong version"),
    (0xC000_0142, "could not start: a DLL failed to load"),
    (0xC000_007B, "could not start: a 32-bit and 64-bit mismatch"),
    (0xC000_0409, "crashed: it detected its own memory being damaged"),
    (0xC000_013A, "stopped by Ctrl+C or a window closing"),
    (0xC000_0374, "crashed: heap corruption"),
    (0xE06D_7363, "crashed: an uncaught C++ exception"),
];

/// Says in words why an exit code ended a program.
pub fn exit_code_reason(code: i32) -> String {
    let c = code as u32;
    if let Some((_, why)) = WINDOWS_EXITS.iter().find(|(k, _)| *k == c) {
        return format!("{why} (exit code 0x{c:X})");
    }
    if c > 0x7FFF_FFFF {
        return format!("crashed (exit code 0x{c:X})");
    }
    format!("exit code {code}")
}

/// A signal's name and what it usually means.
pub fn signal_reason(signal: i32) -> String {
    let (name, why) = match signal {
        1 => ("SIGHUP", "its terminal closed"),
        2 => ("SIGINT", "interrupted"),
        3 => ("SIGQUIT", "quit"),
        4 => ("SIGILL", "crashed: this processor doesn't have an instruction it uses"),
        6 => ("SIGABRT", "crashed: it gave up (aborted)"),
        7 | 10 => ("SIGBUS", "crashed: a bad memory access (bus error)"),
        8 => ("SIGFPE", "crashed: a arithmetic error"),
        9 => ("SIGKILL", "was killed; if nobody did it, the system ran out of memory"),
        11 => ("SIGSEGV", "crashed: it read or wrote memory it doesn't own"),
        13 => ("SIGPIPE", "what it was writing to went away"),
        15 => ("SIGTERM", "was asked to stop"),
        _ => ("a signal", "was stopped by the system"),
    };
    format!("{name} (signal {signal}): {why}")
}

/// Says in words why a child stopped: its exit code or the signal that ended it.
pub fn exit_reason(status: &ExitStatus) -> String {
    if status.success() {
        return "finished normally".into();
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(s) = status.signal() {
            return signal_reason(s);
        }
    }
    status.code().map_or_else(|| status.to_string(), exit_code_reason)
}

/// Says in words why a child couldn't start.
pub fn start_reason(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::NotFound => "the program was not found".into(),
        std::io::ErrorKind::PermissionDenied => "the program may not be run (permission denied)".into(),
        _ => error.to_string(),
    }
}

/// Logs how a child ended, with what it said and how long it ran. `intended` means the server stopped it on purpose,
/// which is worth only a debug line.
pub fn log_exit(what: &str, status: &ExitStatus, intended: bool, tail: &Tail, ran: std::time::Duration) {
    let reason = exit_reason(status);
    let said = (!tail.is_empty()).then(|| tail.text());
    if intended {
        tracing::debug!(target: "transcode", process = what, reason = %reason, ran = ?ran, "process ended");
    } else if !status.success() {
        tracing::warn!(target: "transcode", process = what, reason = %reason, ran = ?ran, stderr = said.as_deref().unwrap_or(""), "process ended");
    } else if let Some(said) = said {
        tracing::info!(target: "transcode", process = what, reason = %reason, ran = ?ran, stderr = %said, "process ended");
    } else {
        tracing::debug!(target: "transcode", process = what, reason = %reason, ran = ?ran, "process ended");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tail_is_bounded_and_says_what_it_cut() {
        let mut t = Tail::default();
        assert!(t.is_empty());
        t.push(b"start of it\n");
        t.push(&vec![b'x'; 100_000]);
        t.push(b"\nthe end");
        let text = t.text();
        assert!(text.starts_with("start of it") && text.ends_with("the end"));
        assert!(text.contains("bytes cut"));
        assert!(text.len() < 20_000);
        assert!(t.last(7).ends_with("the end"));
    }

    #[test]
    fn exit_codes_are_explained() {
        assert!(exit_code_reason(0xC000_0005_u32 as i32).contains("access violation"));
        assert!(exit_code_reason(0xC123_4567_u32 as i32).starts_with("crashed (exit code 0xC1234567"));
        assert_eq!(exit_code_reason(3), "exit code 3");
        assert!(start_reason(&std::io::Error::from(std::io::ErrorKind::NotFound)).contains("not found"));
    }

    #[cfg(unix)]
    #[test]
    fn a_signal_and_a_failure_are_explained() {
        use std::os::unix::process::ExitStatusExt;
        assert!(exit_reason(&ExitStatus::from_raw(9)).contains("SIGKILL"));
        assert_eq!(exit_reason(&ExitStatus::from_raw(0)), "finished normally");
        assert_eq!(exit_reason(&ExitStatus::from_raw(2 << 8)), "exit code 2");
    }
}
