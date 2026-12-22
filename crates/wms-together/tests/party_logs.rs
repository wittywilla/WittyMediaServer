// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a watch party writes in the log. A program of its own, with this one test: `tracing` remembers for each log
//! line whether anyone wants it, and a test that reaches the line first with nobody listening would turn it off here.

#![allow(clippy::unwrap_used)]

use std::{
    io::Write,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use wms_together::{Engine, ManualClock, Options, PartyCommand as Command, PartyConfig, Report, User, party::cmd};

fn person(id: i64) -> User {
    User { id, name: format!("p{id}"), seat: "s".into() }
}

fn c(kind: &str) -> Command {
    Command::of(kind)
}

/// Room events are logged under the room's session, and a room code or member id never reaches a log.
#[test]
fn room_logs_carry_the_session_and_never_codes_or_member_ids() {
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
        let clock = Arc::new(ManualClock::new(1_800_000_000_000));
        let mut e = Engine::new(PartyConfig::default(), clock.clone(), Arc::new(|_: i64, _: i64| true));
        let n = AtomicU64::new(0);
        let n2 = AtomicU64::new(0);
        e.set_makers(
            move || format!("id{}", n.fetch_add(1, Ordering::SeqCst) + 1),
            move || format!("CDE{:03}", n2.fetch_add(1, Ordering::SeqCst) + 1),
        );
        let host = e.create(&person(1), Options { items: vec![10], ..Options::default() }).unwrap();
        let a = e.join(&person(2), &host.code).unwrap();
        let b = e.join(&person(3), &host.code).unwrap();
        for (v, user) in [(&host, 1), (&a, 2)] {
            let rev = e.view(&v.id, &v.you, user).unwrap().state.rev;
            e.report(&v.id, &v.you, user, Report::Ready, rev).unwrap();
        }
        e.command(&host.id, &host.you, 1, c(cmd::PLAY)).unwrap();
        clock.pass(Duration::from_secs(16));
        e.tick();
        let out = String::from_utf8(sink.0.lock().unwrap().clone()).unwrap();
        assert!(out.contains("watch party stopped waiting for members still loading"), "{out}");
        assert!(out.contains(&format!("session=party-{}", host.id)), "{out}");
        assert!(out.contains("p3"), "it names who it stopped waiting for: {out}");
        for secret in [host.code.as_str(), b.you.as_str(), a.you.as_str(), host.you.as_str()] {
            assert!(!out.contains(secret), "{secret} was logged: {out}");
        }
    });
}
