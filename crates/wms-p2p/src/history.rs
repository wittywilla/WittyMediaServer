// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Each device's tries at reaching this server from away, newest first, with the step where each failed, so the owner can
//! see that a device tried and why it was refused. Kept in memory only, and never sent anywhere.

use std::collections::HashMap;

use crate::control::Attempt;

/// How many tries are kept for one device.
pub const PER_DEVICE: usize = 12;
/// How many devices are remembered.
pub const DEVICES: usize = 100;
/// The same result again within this long is one line, counted.
const REPEAT_SECS: i64 = 60;
/// The longest reason kept.
const REASON: usize = 300;

/// The history. The caller keeps it behind a lock and tells it the time, which keeps it easy to test.
#[derive(Debug, Default)]
pub struct History {
    by: HashMap<String, Vec<Attempt>>,
    last: HashMap<String, i64>,
}

impl History {
    /// Keeps a try. The same result again within a minute adds to the count of the one before, so a device retrying in
    /// a loop is one line, not twelve.
    pub fn note(&mut self, mut attempt: Attempt, now: i64) {
        if attempt.device.is_empty() {
            return;
        }
        attempt.at = now;
        attempt.count = 1;
        if attempt.reason.len() > REASON {
            let mut end = REASON;
            while !attempt.reason.is_char_boundary(end) {
                end -= 1;
            }
            attempt.reason.truncate(end);
        }
        if let Some(list) = self.by.get_mut(&attempt.device) {
            if let Some(previous) = list.last_mut() {
                let same = previous.kind == attempt.kind
                    && previous.ok == attempt.ok
                    && previous.code == attempt.code
                    && now - previous.at < REPEAT_SECS;
                if same {
                    previous.at = now;
                    previous.count += 1;
                    if !attempt.name.is_empty() {
                        previous.name = attempt.name;
                    }
                    self.last.insert(attempt.device, now);
                    return;
                }
                if attempt.name.is_empty() {
                    attempt.name.clone_from(&previous.name);
                }
            }
        } else if self.by.len() >= DEVICES {
            // Forget the quietest device.
            if let Some(quietest) = self.last.iter().min_by_key(|(_, at)| **at).map(|(d, _)| d.clone()) {
                self.by.remove(&quietest);
                self.last.remove(&quietest);
            }
        }
        let list = self.by.entry(attempt.device.clone()).or_default();
        self.last.insert(attempt.device.clone(), now);
        list.push(attempt);
        if list.len() > PER_DEVICE {
            list.remove(0);
        }
    }

    /// One device's tries, or every device's when `device` is empty, newest first.
    pub fn list(&self, device: &str) -> Vec<Attempt> {
        let mut out: Vec<Attempt> = self
            .by
            .iter()
            .filter(|(d, _)| device.is_empty() || d.as_str() == device)
            .flat_map(|(_, l)| l.clone())
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.at));
        out
    }

    /// Forgets a device, as removing it does.
    pub fn forget(&mut self, device: &str) {
        self.by.remove(device);
        self.last.remove(device);
    }
}

/// The steps a device goes through to reach the server, in order, as the device shows them, so that a failed step can
/// be named in words.
pub const STEPS: [(&str, &str); 5] = [
    ("find", "Finding the server"),
    ("connect", "Connecting"),
    ("allowed", "Being on the list"),
    ("sign-in", "Signing in"),
    ("request", "Making a request"),
];

/// A step's words, or the id when it isn't one the server knows.
pub fn step_title(id: &str) -> &str {
    STEPS.iter().find(|(s, _)| *s == id).map_or(id, |(_, t)| t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attempt(device: &str, kind: &str, ok: bool, code: &str) -> Attempt {
        Attempt { device: device.into(), kind: kind.into(), ok, code: code.into(), ..Attempt::default() }
    }

    #[test]
    fn a_device_retrying_is_one_line_with_a_count() {
        let mut h = History::default();
        for t in 0..5 {
            h.note(attempt("d", "connect", false, "not-listed"), 100 + t * 10);
        }
        let list = h.list("d");
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].count, list[0].at), (5, 140));
        h.note(attempt("d", "connect", false, "not-listed"), 140 + 61);
        assert_eq!(h.list("d").len(), 2, "after a minute it is a new line");
        h.note(attempt("d", "connect", true, ""), 202);
        assert!(h.list("d")[0].ok, "newest first");
    }

    #[test]
    fn each_devices_tries_are_kept_apart_and_a_name_carries_over() {
        let mut h = History::default();
        h.note(Attempt { name: "Phone".into(), ..attempt("a", "invite", true, "") }, 1);
        h.note(attempt("a", "connect", true, ""), 500);
        h.note(attempt("b", "connect", false, "x"), 600);
        assert_eq!(h.list("a").iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Phone", "Phone"]);
        assert_eq!(h.list("").len(), 3);
        assert_eq!(h.list("").first().map(|t| t.device.as_str()), Some("b"));
        assert!(h.list("nobody").is_empty());
        h.forget("a");
        assert!(h.list("a").is_empty() && h.list("").len() == 1);
    }

    #[test]
    fn only_so_many_tries_and_devices_are_kept() {
        let mut h = History::default();
        for t in 0..30 {
            h.note(attempt("d", "connect", t % 2 == 0, ""), t * 100);
        }
        assert_eq!(h.list("d").len(), PER_DEVICE);
        for n in 0..DEVICES + 20 {
            h.note(attempt(&format!("x{n}"), "connect", true, ""), 10_000 + n as i64);
        }
        assert!(h.by.len() <= DEVICES);
        assert!(h.list("d").is_empty(), "the quietest was forgotten");
        h.note(attempt("", "connect", true, ""), 1);
        assert!(h.list("").iter().all(|t| !t.device.is_empty()), "nobody's try isn't kept");
    }

    #[test]
    fn a_long_reason_is_cut_between_characters() {
        let mut h = History::default();
        h.note(Attempt { reason: "é".repeat(400), ..attempt("d", "invite", false, "wrong") }, 1);
        let reason = &h.list("d")[0].reason;
        assert!(reason.len() <= REASON && reason.chars().all(|c| c == 'é'));
    }

    #[test]
    fn a_step_has_words() {
        assert_eq!(step_title("connect"), "Connecting");
        assert_eq!(step_title("strange"), "strange");
    }
}
