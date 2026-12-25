// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Automatic conversion of new files (LIB2-108, LIB2-109): the decisions only. The library's scan finishes, it asks
//! [`blocked`] whether the rule may act, lists the files found since the rule was turned on, and feeds them to a
//! [`Watch`] on every tick. The watch says which are ready (unchanged for the settle time) and which are still changing;
//! the library then starts a run for the ready ones through [`super::engine::Engine::run`] and writes down what came of
//! each with [`outcome_to_remember`].

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::engine::convertible_kind;
use super::policy::{Rule, Settings};
use super::state::{FileState, Memory};

/// Automatic runs give up on a file that never stops changing after this long (LIB2-109).
pub const GIVE_UP: Duration = Duration::from_secs(24 * 3600);

/// Why a library can't be converted right now, in a sentence for the page; None when it can (LIB2-108, LIB2-118).
/// `save_metadata` is the server's keep-metadata-beside-media setting; with it off, conversions need the rule's
/// `allow_writes`.
pub fn blocked(
    kind: &str,
    read_only: bool,
    settings: &Settings,
    rule: &Rule,
    save_metadata: bool,
) -> Option<&'static str> {
    if !convertible_kind(kind) {
        Some("This kind of library doesn't hold video files to convert.")
    } else if !settings.enabled {
        Some("Converting your library is off. Read the warning and turn it on first.")
    } else if read_only {
        Some("This library is set to read-only, so its files can't be changed.")
    } else if !save_metadata && !rule.allow_writes {
        Some(
            "This server is set to keep metadata out of media folders (Save next to media, in Metadata settings). To convert here anyway, allow it for this library on this page. Trying a file and checking the library still work.",
        )
    } else {
        None
    }
}

/// Whether automatic conversion may act on a library at all: a saved rule with it on, and nothing blocking.
pub fn may_act(kind: &str, read_only: bool, settings: &Settings, rule: &Rule, save_metadata: bool) -> bool {
    rule.auto && rule.saved && blocked(kind, read_only, settings, rule, save_metadata).is_none()
}

/// Why work is held at this hour, in words (LIB2-112); empty when it isn't.
pub fn hold_words(s: &Settings, hour: u32, streaming: bool) -> String {
    if !s.in_hours(hour) {
        format!("Waiting for the hours it's allowed to run ({:02}:00 to {:02}:00)", s.hours_from, s.hours_to)
    } else if s.pause_while_streaming && streaming {
        "Waiting: someone is streaming".into()
    } else {
        String::new()
    }
}

/// How often a watch looks: a quarter of the settle time, between 20 ms and 15 s.
pub fn tick(settle: Duration) -> Duration {
    (settle / 4).clamp(Duration::from_millis(20), Duration::from_secs(15))
}

/// A file's size and modification time, one per part of a stacked film.
pub type Signature = Vec<(u64, i128)>;

/// Reads a signature of a file or its parts; None if any part is gone.
pub fn signature(paths: &[PathBuf]) -> Option<Signature> {
    paths
        .iter()
        .map(|p| {
            let m = std::fs::metadata(p).ok()?;
            let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
            Some((m.len(), i128::try_from(t.as_nanos()).unwrap_or(0)))
        })
        .collect()
}

/// A new file the library has found: its id and the files it is (one, or the parts of a stacked film).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// The library's id for it.
    pub id: i64,
    /// Its files.
    pub paths: Vec<PathBuf>,
}

/// Which candidates a rule would still act on: those the memory has no answer for, whose first file can be read
/// (LIB2-109: failed, cancelled, undone and finished files are never taken up again until they change). `now_sig` gives a
/// file's size and mtime in seconds.
pub fn candidates(items: Vec<Candidate>, rule: &Rule, memory: &dyn Memory) -> Vec<Candidate> {
    items
        .into_iter()
        .filter(|c| {
            let Some(first) = c.paths.first() else { return false };
            let Ok(m) = std::fs::metadata(first) else { return false };
            let mtime = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
            memory.recall(first, &rule.policy, i64::try_from(m.len()).unwrap_or(i64::MAX), mtime).is_none()
        })
        .collect()
}

#[derive(Debug, Clone)]
struct Observed {
    sig: Signature,
    since: Duration,
    first: Duration,
}

/// What one look found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Look {
    /// Not changed for the settle time: start these.
    pub ready: Vec<i64>,
    /// Still being written, or only just seen.
    pub changing: Vec<i64>,
}

impl Look {
    /// Nothing is ready or changing: the watch can end.
    pub fn is_idle(&self) -> bool {
        self.ready.is_empty() && self.changing.is_empty()
    }
}

/// One library's watch over its new files (LIB2-109). Time is given in, so it can be tested without waiting.
#[derive(Debug, Default)]
pub struct Watch {
    seen: HashMap<i64, Observed>,
    tried: HashSet<i64>,
}

impl Watch {
    /// A watch that has seen nothing.
    pub fn new() -> Watch {
        Watch::default()
    }

    /// A nudge (a scan finished again): files given up on are looked at again.
    pub fn again(&mut self) {
        self.tried.clear();
    }

    /// Looks at the candidates at time `now` (any clock that only goes forward), waiting `settle` for a file to stop
    /// changing. A file seen for the first time, or whose size or time moved, starts counting again; one unchanged for the
    /// settle time is ready; one that has not settled in 24 hours is given up on for now.
    pub fn look(&mut self, items: &[(i64, Option<Signature>)], now: Duration, settle: Duration) -> Look {
        let mut out = Look::default();
        for (id, sig) in items {
            if self.tried.contains(id) {
                continue;
            }
            let Some(sig) = sig else {
                self.seen.remove(id);
                continue;
            };
            match self.seen.get_mut(id) {
                None => {
                    self.seen.insert(*id, Observed { sig: sig.clone(), since: now, first: now });
                    out.changing.push(*id);
                }
                Some(o)
                    if now.saturating_sub(o.first) >= GIVE_UP
                        && (o.sig != *sig || now.saturating_sub(o.since) < settle) =>
                {
                    // A day without settling: left alone until a nudge.
                    self.tried.insert(*id);
                    self.seen.remove(id);
                }
                Some(o) if o.sig != *sig => {
                    o.sig = sig.clone();
                    o.since = now;
                    out.changing.push(*id);
                }
                Some(o) if now.saturating_sub(o.since) >= settle => out.ready.push(*id),
                Some(_) => out.changing.push(*id),
            }
        }
        out
    }

    /// The library has started these: they won't be started again by this watch.
    pub fn started(&mut self, ids: &[i64]) {
        for id in ids {
            self.tried.insert(*id);
            self.seen.remove(id);
        }
    }

    /// Starting them failed for a reason that will be the same next time: they're not tried again until nudged.
    pub fn gave_up(&mut self, ids: &[i64]) {
        self.tried.extend(ids.iter().copied());
    }
}

/// What a file's states over a run come to for the memory (LIB2-109): `None` when it should be tried again next time
/// (anything still open, or a failure for lack of room), else the word to remember. A file whose run was cancelled counts
/// as an answer too: it isn't started again until it changes.
pub fn outcome_to_remember(states: &[(FileState, bool)], cancelled: bool) -> Option<&'static str> {
    let mut outcome = None;
    let mut open = false;
    for (state, no_room) in states {
        match state {
            FileState::Pending | FileState::Running | FileState::Postponed | FileState::Changed => open = true,
            FileState::Failed => {
                outcome = Some("failed");
                if *no_room {
                    open = true;
                }
            }
            FileState::Done => {
                if outcome != Some("failed") {
                    outcome = Some("done");
                }
            }
            other => {
                if outcome.is_none() {
                    outcome = Some(other.as_str());
                }
            }
        }
    }
    if open {
        return cancelled.then_some("cancelled");
    }
    outcome
}

/// Writes down what came of a file in the memory, when there is something to remember.
pub fn memo_auto(
    memory: &dyn Memory,
    path: &Path,
    rule: &Rule,
    size: i64,
    mtime: i64,
    states: &[(FileState, bool)],
    cancelled: bool,
) {
    if let Some(o) = outcome_to_remember(states, cancelled) {
        memory.remember(path, &rule.policy, size, mtime, o);
    }
}

/// The files of a rule that a person's undo must remember so automatic runs never redo them (LIB2-117's "undone is
/// remembered").
pub fn remember_undone(memory: &dyn Memory, path: &Path, rule: &Rule, size: i64, mtime: i64) {
    memory.remember(path, &rule.policy, size, mtime, "undone");
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::super::policy::{Output, PresetId, preset_policy};
    use super::super::state::MemoryMemo;
    use super::*;

    fn rule() -> Rule {
        let mut r = Rule::starting_point(1);
        r.policy = preset_policy(PresetId::Compatible).unwrap();
        r.output = Output::Keep;
        r.auto = true;
        r.saved = true;
        r
    }

    fn on() -> Settings {
        Settings { enabled: true, acknowledged: true, ..Settings::default() }
    }

    fn sig(n: u64) -> Option<Signature> {
        Some(vec![(n, 1)])
    }

    /// LIB2-108: a saved rule, switched on, a library that can be converted, and settings that allow it.
    #[test]
    fn what_blocks_a_library() {
        let r = rule();
        assert!(may_act("movies", false, &on(), &r, true));
        for k in ["music", "photos", "discs"] {
            assert!(!may_act(k, false, &on(), &r, true));
        }
        assert!(blocked("music", false, &on(), &r, true).unwrap().contains("doesn't hold video"));
        assert!(blocked("movies", false, &Settings::default(), &r, true).unwrap().contains("off"));
        assert!(blocked("movies", true, &on(), &r, true).unwrap().contains("read-only"));
        assert!(blocked("movies", false, &on(), &r, false).unwrap().contains("keep metadata out of media folders"));
        let mut allowed = rule();
        allowed.allow_writes = true;
        assert!(blocked("movies", false, &on(), &allowed, false).is_none());
        let mut unsaved = rule();
        unsaved.saved = false;
        assert!(!may_act("movies", false, &on(), &unsaved, true), "the starting point never acts by itself");
        let mut off = rule();
        off.auto = false;
        assert!(!may_act("movies", false, &on(), &off, true));
    }

    /// LIB2-108: off unless asked for, with a settle time of 120 seconds that may not be under 10.
    #[test]
    fn automatic_conversion_is_off_until_asked_for_and_settles_for_two_minutes() {
        let defaults = Settings::default();
        assert!(!defaults.enabled && defaults.settle_seconds == 120);
        assert!(blocked("movies", false, &defaults, &rule(), true).is_some_and(|w| w.contains("off")));
        assert!(!Rule::starting_point(1).auto, "a new rule never converts by itself");
        assert!(Settings { settle_seconds: 9, ..on() }.validate().is_err());
        assert!(Settings { settle_seconds: 10, ..on() }.validate().is_ok());
        assert_eq!(tick(Duration::from_secs(120)), Duration::from_secs(15));
    }

    #[test]
    fn holding_words_and_tick() {
        let mut s = on();
        assert_eq!(hold_words(&s, 12, true), "Waiting: someone is streaming");
        s.pause_while_streaming = false;
        assert_eq!(hold_words(&s, 12, true), "");
        (s.hours_on, s.hours_from, s.hours_to) = (true, 1, 7);
        assert_eq!(hold_words(&s, 12, false), "Waiting for the hours it's allowed to run (01:00 to 07:00)");
        assert_eq!(hold_words(&s, 3, false), "");
        assert_eq!(tick(Duration::from_secs(120)), Duration::from_secs(15));
        assert_eq!(tick(Duration::from_secs(40)), Duration::from_secs(10));
        assert_eq!(tick(Duration::from_millis(10)), Duration::from_millis(20));
    }

    /// LIB2-109: a new file settles before it starts, a growing one starts counting again, and one that never stops is
    /// given up on after a day.
    #[test]
    fn settling() {
        let mut w = Watch::new();
        let settle = Duration::from_secs(120);
        let s = |n| Duration::from_secs(n);
        let l = w.look(&[(1, sig(10))], s(0), settle);
        assert_eq!((l.ready.len(), l.changing), (0, vec![1]));
        assert!(w.look(&[(1, sig(10))], s(60), settle).ready.is_empty(), "not yet");
        assert_eq!(w.look(&[(1, sig(10))], s(120), settle).ready, [1]);
        // It grew: the count starts over.
        let l = w.look(&[(1, sig(20))], s(130), settle);
        assert_eq!(l.changing, [1]);
        assert!(w.look(&[(1, sig(20))], s(200), settle).ready.is_empty());
        assert_eq!(w.look(&[(1, sig(20))], s(250), settle).ready, [1]);
        // Once started, not again.
        w.started(&[1]);
        assert!(w.look(&[(1, sig(20))], s(300), settle).is_idle());
        // A file that is gone stops being watched.
        assert!(w.look(&[(2, None)], s(300), settle).is_idle());
        // One that keeps changing is given up on after 24 hours, then left alone.
        let mut w = Watch::new();
        let mut n = 1;
        let mut t = 0;
        while t <= 24 * 3600 {
            n += 1;
            w.look(&[(3, sig(n))], s(t), settle);
            t += 60;
        }
        // It changed at every look and never settled: given up on, not ready and not watched any more.
        assert!(w.look(&[(3, sig(n))], s(t + 1), settle).is_idle());
        assert!(w.look(&[(3, sig(n + 1))], s(t + 2), settle).is_idle(), "and stays given up on");
        let mut w = Watch::new();
        w.look(&[(4, sig(1))], s(0), Duration::from_secs(200_000));
        let l = w.look(&[(4, sig(1))], s(24 * 3600), Duration::from_secs(200_000));
        assert!(l.is_idle(), "given up: {l:?}");
        w.again();
        assert_eq!(
            w.look(&[(4, sig(2))], s(24 * 3600 + 1), Duration::from_secs(200_000)).changing.len(),
            1,
            "a nudge looks again"
        );
        w.gave_up(&[4]);
        assert!(w.look(&[(4, sig(2))], s(24 * 3600 + 5), settle).is_idle());
    }

    /// LIB2-109: never loops on failure; cancelled counts as an answer; undone is remembered; no room is not.
    #[test]
    fn what_is_remembered() {
        use FileState::*;
        assert_eq!(outcome_to_remember(&[(Done, false)], false), Some("done"));
        assert_eq!(outcome_to_remember(&[(Failed, false)], false), Some("failed"));
        assert_eq!(outcome_to_remember(&[(Done, false), (Failed, false)], false), Some("failed"), "a part failed");
        assert_eq!(outcome_to_remember(&[(Failed, true)], false), None, "no room: try again next time");
        assert_eq!(outcome_to_remember(&[(Pending, false)], false), None);
        assert_eq!(outcome_to_remember(&[(Postponed, false)], false), None, "played: later");
        assert_eq!(outcome_to_remember(&[(Running, false)], true), Some("cancelled"));
        assert_eq!(outcome_to_remember(&[(Changed, false)], false), None);
        assert_eq!(outcome_to_remember(&[(Skipped, false)], false), Some("skipped"));
        assert_eq!(outcome_to_remember(&[(NotWorth, false)], false), Some("notworth"));
        assert_eq!(outcome_to_remember(&[], false), None);
    }

    #[test]
    fn remembered_files_are_not_candidates() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.avi");
        let b = dir.path().join("b.avi");
        std::fs::write(&a, b"aaa").unwrap();
        std::fs::write(&b, b"bbbb").unwrap();
        let r = rule();
        let memory = MemoryMemo::default();
        let items = vec![
            Candidate { id: 1, paths: vec![a.clone()] },
            Candidate { id: 2, paths: vec![b.clone()] },
            Candidate { id: 3, paths: vec![dir.path().join("gone.avi")] },
        ];
        assert_eq!(
            candidates(items.clone(), &r, &memory).iter().map(|c| c.id).collect::<Vec<_>>(),
            [1, 2],
            "a vanished file waits for the next scan"
        );
        let m = std::fs::metadata(&a).unwrap();
        let mtime = m.modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        memo_auto(&memory, &a, &r, 3, mtime, &[(FileState::Failed, false)], false);
        assert_eq!(
            candidates(items.clone(), &r, &memory).iter().map(|c| c.id).collect::<Vec<_>>(),
            [2],
            "failed files aren't retried"
        );
        // Undone is remembered too; a changed file is a new file.
        remember_undone(
            &memory,
            &b,
            &r,
            4,
            i64::try_from(
                std::fs::metadata(&b)
                    .unwrap()
                    .modified()
                    .unwrap()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_secs(),
            )
            .unwrap(),
        );
        assert!(candidates(items.clone(), &r, &memory).is_empty());
        std::fs::write(&a, b"aaaa more").unwrap();
        assert_eq!(candidates(items, &r, &memory).iter().map(|c| c.id).collect::<Vec<_>>(), [1]);
        assert_eq!(signature(std::slice::from_ref(&a)).unwrap().len(), 1);
        assert!(signature(&[a, dir.path().join("gone")]).is_none());
    }
}
