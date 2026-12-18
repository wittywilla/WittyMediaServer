// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Why the tray app stops the server.
//!
//! The tray says it on the server's standard input, one line, just before it closes it: `stop tray-quit`. The
//! server writes the reason in its log and keeps it for the next start, so that a person reading the log can tell
//! "closed from the tray" from "crashed". A server that sees its input close with no line knows the tray app ended
//! without saying why (it was ended, or it crashed): that is `tray-gone`.

use std::io::{self, BufRead};

/// A reason the tray app may give. The server ignores any other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    /// Quit in the tray menu.
    TrayQuit,
    /// Stop server in the tray menu.
    TrayStop,
    /// Restart server in the tray menu.
    TrayRestart,
    /// The desktop closed the tray app, without a shutdown.
    TrayClosed,
    /// The computer is shutting down or restarting.
    Shutdown,
    /// The person signed out.
    Logoff,
    /// An installer asked the tray app to close.
    Installer,
}

impl StopReason {
    /// Every reason, for tests and for the server's own list.
    pub const ALL: [StopReason; 7] = [
        StopReason::TrayQuit,
        StopReason::TrayStop,
        StopReason::TrayRestart,
        StopReason::TrayClosed,
        StopReason::Shutdown,
        StopReason::Logoff,
        StopReason::Installer,
    ];

    /// The word written in the log.
    pub fn as_str(self) -> &'static str {
        match self {
            StopReason::TrayQuit => "tray-quit",
            StopReason::TrayStop => "tray-stop",
            StopReason::TrayRestart => "tray-restart",
            StopReason::TrayClosed => "tray-closed",
            StopReason::Shutdown => "os-shutdown",
            StopReason::Logoff => "os-logoff",
            StopReason::Installer => "installer",
        }
    }

    /// The reason a word stands for.
    pub fn parse(word: &str) -> Option<StopReason> {
        StopReason::ALL.into_iter().find(|r| r.as_str() == word)
    }
}

/// The line that goes to the server, with its line break.
pub fn stop_line(reason: StopReason) -> String {
    format!("stop {}\n", reason.as_str())
}

/// Reads one line the tray app sent: the reason it gives, or none when the line says nothing the server accepts.
pub fn parse_stop_line(line: &str) -> Option<StopReason> {
    StopReason::parse(line.trim().strip_prefix("stop ")?)
}

/// Reads what the tray app says until its end of the input closes. Returns the last reason given. A line too long
/// to be the tray's is skipped whole, and the server never holds more than a small buffer of it.
pub fn read_stop_reason<R: BufRead>(mut input: R) -> io::Result<Option<StopReason>> {
    const LONGEST: usize = 256;
    let mut reason = None;
    let mut line = Vec::new();
    let mut too_long = false;
    loop {
        let chunk = input.fill_buf()?;
        if chunk.is_empty() {
            break;
        }
        let end = chunk.iter().position(|b| *b == b'\n');
        let take = end.map_or(chunk.len(), |i| i + 1);
        if !too_long {
            line.extend_from_slice(&chunk[..take]);
            too_long = line.len() > LONGEST;
        }
        input.consume(take);
        if end.is_some() {
            if !too_long && let Some(r) = parse_stop_line(&String::from_utf8_lossy(&line)) {
                reason = Some(r);
            }
            line.clear();
            too_long = false;
        }
    }
    if !too_long
        && !line.is_empty()
        && let Some(r) = parse_stop_line(&String::from_utf8_lossy(&line))
    {
        reason = Some(r);
    }
    Ok(reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_reason_makes_a_line_the_server_reads_back() {
        for r in StopReason::ALL {
            assert_eq!(parse_stop_line(&stop_line(r)), Some(r));
        }
    }

    #[test]
    fn a_line_with_another_reason_or_none_says_nothing() {
        for line in ["", "stop", "stop ", "stop signal", "stop service-stop", "quit tray-quit", "stop tray-quit now"] {
            assert_eq!(parse_stop_line(line), None, "{line:?}");
        }
        assert_eq!(parse_stop_line("  stop tray-stop \r\n"), Some(StopReason::TrayStop));
    }

    #[test]
    fn the_last_reason_before_the_input_closes_counts() {
        let input = b"hello\nstop tray-restart\nstop tray-quit\n";
        assert_eq!(read_stop_reason(&input[..]).unwrap(), Some(StopReason::TrayQuit));
        assert_eq!(read_stop_reason(&b"stop installer"[..]).unwrap(), Some(StopReason::Installer));
        assert_eq!(read_stop_reason(&b""[..]).unwrap(), None);
    }

    #[test]
    fn a_line_too_long_to_be_the_trays_is_skipped_whole() {
        let mut input = vec![b'x'; 1000];
        input.extend_from_slice(b"stop tray-quit\n");
        input.extend_from_slice(b"stop tray-stop\n");
        assert_eq!(read_stop_reason(&input[..]).unwrap(), Some(StopReason::TrayStop));
        let mut only_long = vec![b'a'; 5000];
        only_long.push(b'\n');
        assert_eq!(read_stop_reason(&only_long[..]).unwrap(), None);
    }
}
