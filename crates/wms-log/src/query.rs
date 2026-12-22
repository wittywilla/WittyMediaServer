// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The log viewer's search: over what is in memory, and over the log files for history.

use std::{
    collections::VecDeque,
    fs::File,
    io::{BufRead, BufReader},
    path::Path,
};

use jiff::Timestamp;
use serde::Serialize;

use crate::{level::Level, record::Record, writer};

/// How many records a search returns when it isn't told.
pub const DEFAULT_LIMIT: usize = 200;
/// The most a search returns.
pub const MAX_LIMIT: usize = 5000;

/// One kind of work whose records share an id from start to end, so the viewer can follow one of them.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct SessionKind {
    /// The kind's name.
    pub id: &'static str,
    /// What the viewer calls it.
    pub label: &'static str,
    /// What its session ids start with (before a dash), if they have a prefix.
    pub prefix: &'static str,
    /// Areas whose records that carry a session belong to it.
    pub cats: &'static [&'static str],
}

/// What the viewer's "Follow" offers.
pub const SESSION_KINDS: &[SessionKind] = &[
    SessionKind { id: "game", label: "A game", prefix: "game", cats: &["games", "emulators"] },
    SessionKind { id: "party", label: "A watch party", prefix: "party", cats: &[] },
    SessionKind { id: "rc", label: "A remote-control command", prefix: "rc", cats: &[] },
    SessionKind { id: "p2p", label: "A private connection", prefix: "p2p", cats: &["p2p"] },
    SessionKind { id: "sep", label: "A karaoke separation", prefix: "sep", cats: &["extras"] },
    SessionKind { id: "audit", label: "Audit records", prefix: "", cats: &[] },
];

impl SessionKind {
    fn belongs(&self, r: &Record) -> bool {
        if self.id == "audit" {
            return r.audit;
        }
        let Some(session) = &r.session else { return false };
        (!self.prefix.is_empty() && session.starts_with(&format!("{}-", self.prefix)))
            || self.cats.contains(&r.cat.as_str())
    }
}

/// What to look for. Everything left empty matches.
#[derive(Debug, Clone, Default)]
pub struct Query {
    /// Records at least this serious.
    pub min_level: Option<Level>,
    /// Only these areas.
    pub cats: Vec<String>,
    /// Only this session.
    pub session: Option<String>,
    /// Only this module.
    pub module: Option<String>,
    /// Only this request.
    pub request: Option<String>,
    /// Only this kind of session (`game`, `party`, ..., or `audit`).
    pub kind: Option<String>,
    /// Text anywhere in the record, any case.
    pub text: Option<String>,
    /// Only records before this moment.
    pub before: Option<Timestamp>,
    /// Only records after this number (to follow the log live).
    pub after_seq: Option<u64>,
    /// How many to return, newest; 0 means [`DEFAULT_LIMIT`].
    pub limit: usize,
}

impl Query {
    /// Whether a record matches.
    pub fn matches(&self, r: &Record) -> bool {
        if self.min_level.is_some_and(|l| r.level < l) && !r.audit {
            return false;
        }
        if !self.cats.is_empty() && !self.cats.contains(&r.cat) {
            return false;
        }
        if self.session.as_ref().is_some_and(|s| r.session.as_ref() != Some(s)) {
            return false;
        }
        if self.request.as_ref().is_some_and(|q| r.request.as_ref() != Some(q)) {
            return false;
        }
        if self.module.as_ref().is_some_and(|m| !r.module.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(m))) {
            return false;
        }
        if let Some(kind) = &self.kind {
            match SESSION_KINDS.iter().find(|k| k.id == kind) {
                Some(k) if k.belongs(r) => {}
                _ => return false,
            }
        }
        if self.before.is_some_and(|b| r.time >= b) {
            return false;
        }
        if self.after_seq.is_some_and(|n| r.seq <= n) {
            return false;
        }
        if let Some(t) = &self.text {
            let t = t.to_lowercase();
            let hit = r.msg.to_lowercase().contains(&t)
                || r.cat.contains(&t)
                || r.session.as_deref().is_some_and(|s| s.to_lowercase().contains(&t))
                || r.module.as_deref().is_some_and(|s| s.to_lowercase().contains(&t))
                || r.request.as_deref().is_some_and(|s| s.to_lowercase().contains(&t))
                || r.attrs.iter().any(|(k, v)| k.to_lowercase().contains(&t) || v.to_lowercase().contains(&t));
            if !hit {
                return false;
            }
        }
        true
    }

    fn limit(&self) -> usize {
        if self.limit == 0 { DEFAULT_LIMIT } else { self.limit.min(MAX_LIMIT) }
    }

    /// Searches records already in hand (the memory ring), returning the newest matches, oldest first.
    pub fn run(&self, records: &[Record]) -> Vec<Record> {
        let mut out: Vec<Record> =
            records.iter().rev().filter(|r| self.matches(r)).take(self.limit()).cloned().collect();
        out.reverse();
        out
    }

    /// Searches the log files in `dir`, newest file first, one line at a time (nothing is loaded whole), and returns
    /// the newest matches, oldest first.
    pub fn run_files(&self, dir: &Path) -> Vec<Record> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| writer::is_log_file(n))
            .collect();
        names.sort_by_key(|n| std::cmp::Reverse(crate::limits::day_and_part(n)));
        let limit = self.limit();
        let mut found: VecDeque<Record> = VecDeque::new();
        let mut per_file: Vec<Record> = Vec::new();
        for name in names {
            let Ok(f) = File::open(dir.join(name)) else { continue };
            per_file.clear();
            let mut keep: VecDeque<Record> = VecDeque::new();
            for line in BufReader::new(f).lines().map_while(Result::ok) {
                if let Some(r) = Record::parse(&line).filter(|r| self.matches(r)) {
                    if keep.len() == limit {
                        keep.pop_front();
                    }
                    keep.push_back(r);
                }
            }
            for r in keep.into_iter().rev() {
                found.push_front(r);
            }
            if found.len() >= limit {
                break;
            }
        }
        while found.len() > limit {
            found.pop_front();
        }
        found.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(level: Level, cat: &str, msg: &str) -> Record {
        Record::new(level, cat, msg)
    }

    #[test]
    fn filters_combine() {
        let mut a = rec(Level::Info, "games", "started");
        a.session = Some("game-7".into());
        let mut b = rec(Level::Error, "tv", "Tuner lost");
        b.module = Some("Tuner".into());
        let mut c = rec(Level::Debug, "auth", "x");
        c.audit = true;
        let all = [a, b, c];
        let q = |f: fn(&mut Query)| {
            let mut q = Query::default();
            f(&mut q);
            q.run(&all).len()
        };
        assert_eq!(q(|_| {}), 3);
        assert_eq!(q(|q| q.min_level = Some(Level::Error)), 2); // the audit record stays
        assert_eq!(q(|q| q.cats = vec!["tv".into()]), 1);
        assert_eq!(q(|q| q.session = Some("game-7".into())), 1);
        assert_eq!(q(|q| q.module = Some("tuner".into())), 1);
        assert_eq!(q(|q| q.kind = Some("game".into())), 1);
        assert_eq!(q(|q| q.kind = Some("audit".into())), 1);
        assert_eq!(q(|q| q.text = Some("TUNER".into())), 1);
        assert_eq!(q(|q| q.limit = 2), 2);
        assert_eq!(q(|q| q.before = Some(Timestamp::UNIX_EPOCH)), 0);
    }

    #[test]
    fn following_asks_for_what_came_after() {
        let mut rs: Vec<Record> = (1..=5).map(|i| rec(Level::Info, "server", &format!("m{i}"))).collect();
        for (i, r) in rs.iter_mut().enumerate() {
            r.seq = i as u64 + 1;
        }
        let q = Query { after_seq: Some(3), ..Query::default() };
        let got: Vec<_> = q.run(&rs).into_iter().map(|r| r.msg).collect();
        assert_eq!(got, ["m4", "m5"]);
    }

    #[test]
    fn history_reads_the_files() {
        let dir = tempfile::tempdir().expect("dir");
        for (day, n) in [("2026-01-01", 3), ("2026-01-02", 3)] {
            let text: String =
                (0..n).map(|i| rec(Level::Info, "server", &format!("{day} #{i}")).to_line() + "\n").collect();
            std::fs::write(dir.path().join(format!("server-{day}.log")), text).expect("write");
        }
        let q = Query { limit: 4, ..Query::default() };
        let got: Vec<_> = q.run_files(dir.path()).into_iter().map(|r| r.msg).collect();
        assert_eq!(got, ["2026-01-01 #2", "2026-01-02 #0", "2026-01-02 #1", "2026-01-02 #2"]);
        let q = Query { text: Some("01-01".into()), ..Query::default() };
        assert_eq!(q.run_files(dir.path()).len(), 3);
    }
}
