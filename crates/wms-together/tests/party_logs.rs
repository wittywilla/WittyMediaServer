// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a watch party writes to the log. Alone in its own test program on purpose: tracing remembers, for the whole
//! process, which log lines nobody listens to, so a test running beside it with no subscriber could hide a line here.

#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};

use wms_together::party::cmd;

mod support;

use support::*;

/// Room events are logged under the room's session, and a room code or member id never reaches a log.
#[test]
fn room_logs_carry_the_session_and_never_codes_or_member_ids() {
    use std::io::Write;
    #[derive(Clone, Default)]
    struct Sink(Arc<Mutex<Vec<u8>>>);
    impl Write for Sink {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Sink {
        type Writer = Sink;
        fn make_writer(&'a self) -> Sink {
            self.clone()
        }
    }
    let sink = Sink::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(sink.clone())
        .with_ansi(false)
        .with_max_level(tracing::Level::DEBUG)
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        let mut w = world(|_| {});
        let host = w.create(&person(1), &[10]);
        let a = w.join(&person(2), &host.code);
        let b = w.join(&person(3), &host.code);
        w.ready(&host, 1);
        w.ready(&a, 2);
        w.run(&host, 1, c(cmd::PLAY));
        w.pass(secs(16));
        w.e.tick();
        let out = String::from_utf8(sink.0.lock().unwrap().clone()).unwrap();
        assert!(out.contains("watch party stopped waiting for members still loading"), "{out}");
        assert!(out.contains(&format!("session=party-{}", host.id)), "{out}");
        assert!(out.contains("p3"), "it names who it stopped waiting for: {out}");
        for secret in [host.code.as_str(), b.you.as_str(), a.you.as_str(), host.you.as_str()] {
            assert!(!out.contains(secret), "{secret} was logged: {out}");
        }
    });
}
