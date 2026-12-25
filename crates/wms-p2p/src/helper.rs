// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The connection helper, as the server sees it.
//!
//! The libp2p node is not in the server. A separate program, `wittymediaserver-connect`, holds it, and the server starts
//! that program only while the owner has peer to peer turned on. This is what the server needs from it, so the real
//! program (started by a later piece of work) and a test double are interchangeable.
//!
//! What the helper does for each device stream: it forwards it to the server's loopback HTTP port and adds the device's
//! verified key in the `x-witty-device` header, with the per-start secret in `x-witty-secret`. The secret is made fresh
//! at each start, kept only in memory, and given to the helper only through its standard input: never on a command
//! line, never in a file.

use std::sync::{Arc, Mutex, PoisonError};

use crate::{
    Error,
    control::{Command, Event},
};

/// The header that carries a device's verified key.
pub const DEVICE_HEADER: &str = "x-witty-device";
/// The header that carries the helper's per-start secret.
pub const SECRET_HEADER: &str = "x-witty-secret";
/// The header that carries the way the device is connected: `local`, `direct` or `relayed`.
pub const PATH_HEADER: &str = "x-witty-path";
/// There when the device is a web page.
pub const WEB_HEADER: &str = "x-witty-web";

/// Starts the helper.
pub trait Helper: Send + Sync + 'static {
    /// Starts one run of the helper. `secret` is given to it first thing, on its standard input, and nowhere else.
    fn start(&self, secret: &str) -> Result<Box<dyn Run>, Error>;

    /// Whether `port` is free for both UDP and TCP, for choosing the port the first time. A helper that can't tell
    /// says yes, and the port is changed when the helper reports it is in use.
    fn port_free(&self, _port: u16) -> bool {
        true
    }
}

/// One run of the helper.
pub trait Run: Send {
    /// Sends a command: one JSON line on its standard input.
    fn send(&mut self, command: &Command) -> Result<(), Error>;

    /// Ends the run: asks it to quit, and makes sure it has when it hasn't a moment later.
    fn stop(&mut self);
}

/// A helper that does nothing: peer to peer can be turned on, and nothing connects. For a server whose helper isn't
/// installed, and for tests that don't care.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoHelper;

impl Helper for NoHelper {
    fn start(&self, _: &str) -> Result<Box<dyn Run>, Error> {
        Err(Error::Helper("The connection helper isn't installed on this server.".into()))
    }
}

/// What a [`FakeHelper`] was asked, for a test to read.
#[derive(Debug, Clone, PartialEq)]
pub enum Seen {
    /// A run started, with the secret it was given.
    Started(String),
    /// A command came.
    Command(Command),
    /// The run ended.
    Stopped,
}

/// A helper made for tests: it starts, records everything it is told, and does nothing else. Events are fed to the
/// service by the test, as the real helper's output would be.
#[derive(Debug, Clone, Default)]
pub struct FakeHelper {
    seen: Arc<Mutex<Vec<Seen>>>,
    fail: Arc<Mutex<Option<String>>>,
}

impl FakeHelper {
    /// A helper that starts.
    pub fn new() -> FakeHelper {
        FakeHelper::default()
    }

    /// Makes the next starts fail with these words, or work again with `None`.
    pub fn fail_with(&self, words: Option<&str>) {
        *self.fail.lock().unwrap_or_else(PoisonError::into_inner) = words.map(str::to_owned);
    }

    /// Everything it was told so far.
    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The secrets it was started with, oldest first.
    pub fn secrets(&self) -> Vec<String> {
        self.seen()
            .into_iter()
            .filter_map(|s| if let Seen::Started(secret) = s { Some(secret) } else { None })
            .collect()
    }

    /// The commands it was sent.
    pub fn commands(&self) -> Vec<Command> {
        self.seen().into_iter().filter_map(|s| if let Seen::Command(c) = s { Some(c) } else { None }).collect()
    }

    /// The newest settings it was sent.
    pub fn last_settings(&self) -> Option<crate::control::HelperSettings> {
        self.commands().into_iter().rev().find_map(|c| if let Command::Settings(s) = c { Some(*s) } else { None })
    }

    /// How many times it was started.
    pub fn starts(&self) -> usize {
        self.secrets().len()
    }

    /// Whether a run is going now.
    pub fn running(&self) -> bool {
        matches!(
            self.seen().iter().rev().find(|s| matches!(s, Seen::Started(_) | Seen::Stopped)),
            Some(Seen::Started(_))
        )
    }

    /// The answers it was sent to devices that showed an invite or a code.
    pub fn answers(&self) -> Vec<crate::control::EnrolAnswer> {
        self.commands().into_iter().filter_map(|c| if let Command::Enrol(a) = c { Some(a) } else { None }).collect()
    }
}

struct FakeRun(Arc<Mutex<Vec<Seen>>>);

impl Helper for FakeHelper {
    fn start(&self, secret: &str) -> Result<Box<dyn Run>, Error> {
        if let Some(words) = self.fail.lock().unwrap_or_else(PoisonError::into_inner).clone() {
            return Err(Error::Helper(words));
        }
        self.seen.lock().unwrap_or_else(PoisonError::into_inner).push(Seen::Started(secret.to_owned()));
        Ok(Box::new(FakeRun(Arc::clone(&self.seen))))
    }
}

impl Run for FakeRun {
    fn send(&mut self, command: &Command) -> Result<(), Error> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push(Seen::Command(command.clone()));
        Ok(())
    }

    fn stop(&mut self) {
        let mut seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        seen.push(Seen::Command(Command::Quit));
        seen.push(Seen::Stopped);
    }
}

/// What a line the helper wrote means for the service, for the program that reads the helper's output.
pub fn parse_line(line: &str) -> Option<Event> {
    match crate::control::read_event(line) {
        Ok(event) => Some(event),
        Err(error) => {
            tracing::warn!(target: "p2p", %error, "the connection helper wrote a line that isn't a message");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fake_records_what_it_is_told() {
        let helper = FakeHelper::new();
        assert!(!helper.running());
        let mut run = helper.start("s3cret").expect("starts");
        assert!(helper.running());
        run.send(&Command::Addrs).expect("sends");
        run.stop();
        assert!(!helper.running());
        assert_eq!(helper.secrets(), ["s3cret"]);
        assert_eq!(helper.commands(), [Command::Addrs, Command::Quit]);
        helper.fail_with(Some("no port"));
        assert!(matches!(helper.start("x"), Err(Error::Helper(m)) if m == "no port"));
        assert_eq!(helper.starts(), 1);
    }

    #[test]
    fn no_helper_says_so() {
        assert!(matches!(NoHelper.start("x"), Err(Error::Helper(_))));
    }

    #[test]
    fn a_line_that_is_not_a_message_is_dropped() {
        assert_eq!(parse_line("garbage"), None);
        assert!(parse_line(r#"{"type":"addrs","addrs":[]}"#).is_some());
    }
}
