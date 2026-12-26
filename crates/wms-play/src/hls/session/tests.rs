// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Tests of the session rules that need no FFmpeg (a fake run stands in), and a few with a real one on a tiny generated
//! clip (skipped where there is no FFmpeg). No sound is played: the clips are written to files and read back as bytes.

#![allow(clippy::unwrap_used)]

use std::sync::atomic::AtomicUsize;

use super::*;
use crate::hls::encoder::EncoderChoice;
use crate::hls::is_session_dir;
use crate::hls::spec::{AudioSpec, HdrRange, Input, Quality};

struct Rig {
    sessions: Sessions,
    _root: tempfile::TempDir,
    media: tempfile::TempDir,
}

impl Rig {
    fn with(max: usize, tweak: impl FnOnce(&mut Config)) -> Rig {
        let root = tempfile::tempdir().unwrap();
        let media = tempfile::tempdir().unwrap();
        let mut cfg = Config::new(PathBuf::from("/nonexistent/ffmpeg"), root.path().join("hls"));
        cfg.max_transcodes = max;
        tweak(&mut cfg);
        Rig { sessions: Sessions::new(cfg), _root: root, media }
    }

    fn new(max: usize) -> Rig {
        Rig::with(max, |_| {})
    }

    fn input(&self) -> Input {
        let p = self.media.path().join("in.mkv");
        if !p.exists() {
            std::fs::write(&p, b"not really a film").unwrap();
        }
        Input::file(wms_guard::check(&p, None).unwrap())
    }

    fn spec(&self, id: &str, duration: f64) -> Spec {
        let mut s = Spec::new(id, self.input(), duration);
        s.segment_sec = 4.0;
        s.audio = None;
        s
    }

    async fn ensure(&self, id: &str, duration: f64) -> Arc<Session> {
        self.sessions.ensure(self.spec(id, duration)).await.unwrap()
    }
}

fn started(s: &Session) -> bool {
    s.st().last_start.is_some()
}

async fn settle() {
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn sessions_are_bounded() {
    let rig = Rig::new(2);
    for i in 0..250 {
        rig.ensure(&format!("v-s{i}"), 10.0).await;
    }
    assert!(rig.sessions.len() <= MAX_SESSIONS, "{} sessions kept", rig.sessions.len());
    assert!(rig.sessions.get("v-s249").is_some(), "the newest is kept");
}

#[tokio::test]
async fn a_name_must_match_the_clean_up() {
    let rig = Rig::new(2);
    assert!(matches!(rig.sessions.ensure(rig.spec("../escape", 10.0)).await, Err(HlsError::BadName(_))));
    let s = rig.ensure("v-0123abcdef-a0-s-1-h0-c2-aac-abc123", 10.0).await;
    let base = s.dir().file_name().unwrap().to_str().unwrap().to_string();
    assert!(is_session_dir(&base) && s.dir().exists(), "clean_root would not recognise {base}");
}

/// A stopped stream's folder is deleted after its FFmpeg goes, which takes a while. By then the viewer may have opened the
/// same film again, under the same id: each gets a folder of its own.
#[tokio::test]
async fn a_stopped_stream_cant_delete_its_successors_files() {
    let rig = Rig::new(2);
    let old = rig.ensure("v-film-a0", 20.0).await;
    let old_dir = old.dir().to_path_buf();
    rig.sessions.inner.map.lock().unwrap().remove("v-film-a0");
    let next = rig.ensure("v-film-a0", 20.0).await;
    assert_ne!(next.dir(), old_dir.as_path());
    assert!(is_session_dir(next.dir().file_name().unwrap().to_str().unwrap()));
    let seg = next.seg_path(0);
    std::fs::write(&seg, b"a segment").unwrap();
    old.stop_and_clean(Duration::from_millis(10)).await;
    assert!(seg.exists(), "the new stream lost a segment");
    assert!(!old_dir.exists());
}

#[tokio::test(start_paused = true)]
async fn the_limit_on_running_transcodes() {
    let rig = Rig::new(1);
    let watching = rig.ensure("v-watching", 10.0).await;
    let waiting = rig.ensure("v-waiting", 10.0).await;
    watching.fake_run();
    let mgr = waiting.mgr().unwrap();
    assert!(matches!(mgr.make_room(&waiting), Err(HlsError::Busy)), "over the limit with everyone watching");
    assert!(watching.has_job(), "a stream in use was stopped");
    // The stream was left alone for a while (paused): it makes way.
    tokio::time::advance(2 * Timings::default().yield_after).await;
    mgr.make_room(&waiting).unwrap();
    assert!(!watching.has_job(), "the idle stream is still running");
    // Its own job doesn't count against a session.
    waiting.fake_run();
    mgr.make_room(&waiting).unwrap();
}

#[test]
fn the_limit_comes_from_the_setting_and_the_environment() {
    assert_eq!(max_transcodes(None, None), 4);
    assert_eq!(max_transcodes(Some(2), None), 2);
    assert_eq!(max_transcodes(Some(2), Some("6")), 6, "the environment overrides");
    assert_eq!(max_transcodes(Some(2), Some("0")), 2);
    assert_eq!(max_transcodes(Some(0), Some("x")), 4, "never less than 1, and a bad word is no word");
}

#[tokio::test]
async fn leave_keeps_a_stream_others_watch() {
    let rig = Rig::new(4);
    let s = rig.ensure("v-shared", 10.0).await;
    s.see("phone");
    s.see("tv");
    rig.sessions.leave("v-shared", "phone").await;
    assert!(rig.sessions.get("v-shared").is_some(), "one viewer leaving ended the stream for the other");
    rig.sessions.leave("v-shared", "tv").await;
    assert!(rig.sessions.get("v-shared").is_none(), "the last viewer left and the stream goes on");
    assert!(!s.dir().exists(), "its folder goes with it");
}

/// A film paused for a long time plays on: its segments are cleaned up, but the stream still exists for the viewer's next
/// request.
#[tokio::test(start_paused = true)]
async fn sweep_keeps_idle_sessions_playable() {
    let rig = Rig::new(4);
    let s = rig.ensure("v-paused", 10.0).await;
    let seg = s.seg_path(0);
    std::fs::write(&seg, b"x").unwrap();
    s.fake_run();
    let t = Timings::default();
    tokio::time::advance(t.pause_after + Duration::from_secs(1)).await;
    rig.sessions.sweep_once().await;
    assert!(!s.has_job(), "not paused");
    assert!(file_ready(&seg), "segments of a paused stream are gone");
    tokio::time::advance(t.clean_after).await;
    rig.sessions.sweep_once().await;
    assert!(!file_ready(&seg), "the segments of an idle stream stay on disk");
    assert!(rig.sessions.get("v-paused").is_some(), "the stream is gone");
    tokio::time::advance(t.forget_after).await;
    rig.sessions.sweep_once().await;
    assert!(rig.sessions.get("v-paused").is_none(), "never forgotten");
}

/// The timer does the sweeping, with nothing polling in between: the sweep sleeps to the next deadline.
#[tokio::test(start_paused = true)]
async fn the_sweep_sleeps_until_the_next_deadline() {
    let rig = Rig::new(4);
    settle().await;
    assert!(rig.sessions.inner.next_deadline().is_none(), "no sessions, nothing to wake for");
    let s = rig.ensure("v-timer", 10.0).await;
    s.fake_run();
    let t = Timings::default();
    let due = rig.sessions.inner.next_deadline().unwrap();
    let from = s.st().last_used;
    assert!(due >= from + t.pause_after && due < from + t.pause_after + Duration::from_secs(1), "first the pause");
    tokio::time::advance(t.pause_after + Duration::from_secs(5)).await;
    settle().await;
    assert!(!s.has_job(), "the sweep timer paused the idle stream by itself");
}

/// A page that is closed without a word: a stream still being made goes with its conversion, and one that is all made stays.
#[tokio::test(start_paused = true)]
async fn a_growing_stream_ends_soon_after_its_last_viewer() {
    let rig = Rig::new(4);
    let mut spec = rig.spec("v-left", 600.0);
    (spec.growing, spec.copy_video) = (true, true);
    let s = rig.sessions.ensure(spec).await.unwrap();
    s.fake_run();
    let t = Timings::default();
    tokio::time::advance(t.growing_after - Duration::from_secs(5)).await;
    settle().await;
    assert!(s.has_job(), "a hidden page may still come back");
    tokio::time::advance(Duration::from_secs(10)).await;
    settle().await;
    assert!(!s.has_job() && rig.sessions.get("v-left").is_none(), "nobody watches it any more");
}

/// Port of TestPruneKeepsWhatIsNear.
#[tokio::test]
async fn prune_keeps_what_is_near() {
    let rig = Rig::new(4);
    let s = rig.ensure("v-long", 4000.0).await;
    for n in [0, 10, 349, 350, 500] {
        std::fs::write(s.seg_path(n), b"x").unwrap();
    }
    s.prune(500);
    for (n, want) in [(0, false), (10, false), (349, false), (350, true), (500, true)] {
        assert_eq!(file_ready(&s.seg_path(n)), want, "segment {n}");
    }
}

#[tokio::test(start_paused = true)]
async fn growing_streams_cannot_pile_up() {
    let rig = Rig::new(4);
    let plain = rig.ensure("v-plain", 10.0).await;
    for i in 0..(MAX_GROWING + 3) {
        let mut sp = rig.spec(&format!("v-grow{}", char::from(b'a' + i as u8)), 60.0);
        sp.growing = true;
        sp.copy_video = true;
        rig.sessions.ensure(sp).await.unwrap(); // starting FFmpeg fails here, which is no matter
        tokio::time::advance(Duration::from_secs(60)).await;
    }
    let growing = rig.sessions.inner.map.lock().unwrap().values().filter(|s| s.spec.growing).count();
    assert_eq!(growing, MAX_GROWING, "{growing} growing streams");
    assert!(
        rig.sessions.get("v-plain").is_some_and(|p| Arc::ptr_eq(&p, &plain)),
        "ordinary transcodes aren't affected"
    );
    for c in ["a", "b", "c"] {
        assert!(rig.sessions.get(&format!("v-grow{c}")).is_none(), "{c}, among the longest unused, should have gone");
    }
}

/// Port of TestOneConversionPerViewerOfAFilm.
#[tokio::test]
async fn one_conversion_per_viewer_of_a_film() {
    let rig = Rig::new(8);
    let old1080 = rig.ensure("v-film-n1080", 600.0).await;
    let new720 = rig.ensure("v-film-n720", 600.0).await;
    let shared = rig.ensure("v-film-nshared", 600.0).await;
    let other = rig.ensure("v-other-n1080", 600.0).await;
    old1080.see("me");
    new720.see("me");
    shared.see("me");
    shared.see("you");
    other.see("me");
    rig.sessions.leave_others("me", "v-film-", "v-film-n720").await;
    assert!(rig.sessions.get("v-film-n1080").is_none(), "the stream stepped down from still converts");
    assert!(rig.sessions.get("v-film-n720").is_some(), "the new stream was stopped");
    assert!(rig.sessions.get("v-film-nshared").is_some(), "a stream someone else watches was stopped");
    assert!(rig.sessions.get("v-other-n1080").is_some(), "another film was stopped");
    // Closing the film: the player says so, and it stops at once.
    rig.sessions.leave("v-film-n720", "me").await;
    assert!(rig.sessions.get("v-film-n720").is_none(), "the film's stream converts on after its only viewer closed it");
    // Nothing for an unknown viewer or prefix.
    rig.sessions.leave_others("", "v-other-", "x").await;
    rig.sessions.leave_others("me", "", "x").await;
    assert!(rig.sessions.get("v-other-n1080").is_some(), "an empty viewer or prefix stopped a stream");
}

/// Port of TestLeaveSoonSparesTheNextPage.
#[tokio::test(start_paused = true)]
async fn leave_soon_spares_the_next_page() {
    let rig = Rig::new(8);
    let grace = Timings::default().gone_grace;
    let wait = || async {
        settle().await; // the sleeps start
        tokio::time::advance(4 * grace).await;
        settle().await;
    };
    let closed = rig.ensure("v-closed", 600.0).await;
    closed.see("me");
    rig.sessions.leave_soon("v-closed", "me");
    wait().await;
    assert!(rig.sessions.get("v-closed").is_none(), "a page that closed left its stream converting");

    let reloaded = rig.ensure("v-reloaded", 600.0).await;
    reloaded.see("me");
    rig.sessions.leave_soon("v-reloaded", "me");
    settle().await;
    tokio::time::advance(grace / 5).await;
    reloaded.see("me"); // the next page asks for it again
    wait().await;
    assert!(rig.sessions.get("v-reloaded").is_some(), "the stream a reloaded page asked for again was stopped");

    let waiting = rig.ensure("v-waiting", 600.0).await;
    waiting.see("me");
    rig.sessions.leave_soon("v-waiting", "me");
    waiting.asking.fetch_add(1, Ordering::Relaxed);
    wait().await;
    assert!(rig.sessions.get("v-waiting").is_some(), "a stream with a request waiting on it was stopped");

    // The same id opened anew (the old one stopped by something else) is another stream: left alone.
    let anew = rig.ensure("v-anew", 600.0).await;
    anew.see("me");
    rig.sessions.leave_soon("v-anew", "me");
    rig.sessions.stop("v-anew").await;
    settle().await;
    tokio::time::advance(grace / 5).await;
    rig.ensure("v-anew", 600.0).await.see("you");
    wait().await;
    assert!(
        rig.sessions.get("v-anew").is_some(),
        "a stream opened again under the same id was stopped by the old page's leave"
    );
}

fn rung(rig: &Rig, id: &str, group: &str) -> Spec {
    let mut s = rig.spec(id, 60.0);
    s.segment_sec = 2.0;
    s.group = Some(group.to_string());
    s
}

/// Port of TestLadderGroup: the rungs of a ladder.
#[tokio::test(start_paused = true)]
async fn rungs_of_a_ladder_rest_and_leave_together() {
    let rig = Rig::new(4);
    let hi = rig.sessions.ensure(rung(&rig, "v-a-r1-q720", "v-a-r1")).await.unwrap();
    let lo = rig.sessions.ensure(rung(&rig, "v-a-r1-q480", "v-a-r1")).await.unwrap();
    let other = rig.sessions.ensure(rung(&rig, "v-b-r1-q480", "v-b-r1")).await.unwrap();
    hi.fake_run();
    other.fake_run();
    tokio::time::advance(Duration::from_secs(30)).await;
    lo.rest_siblings(&lo.mgr().unwrap()); // the player moved down
    settle().await;
    tokio::time::advance(Timings::default().sibling_rest + Duration::from_secs(1)).await;
    settle().await;
    assert!(!hi.active(), "the rung the player left is still converting");
    assert!(other.active(), "another ladder's rung was stopped");
    // A rung someone still asks for keeps going.
    hi.fake_run();
    lo.rest_siblings(&lo.mgr().unwrap());
    settle().await;
    hi.touch();
    tokio::time::advance(Timings::default().sibling_rest + Duration::from_secs(1)).await;
    settle().await;
    assert!(hi.active(), "a rung asked for since was stopped");
    hi.see("tv");
    lo.see("tv");
    rig.sessions.leave("v-a-r1-q480", "tv").await;
    assert!(
        rig.sessions.get("v-a-r1-q720").is_none() && rig.sessions.get("v-a-r1-q480").is_none(),
        "leaving a ladder should end all its rungs"
    );
    assert!(rig.sessions.get("v-b-r1-q480").is_some(), "leaving one ladder ended another");
}

/// A stream made ahead of its viewer ends for one that is played, never the other way round, and by itself when nobody
/// asks for it.
#[tokio::test(start_paused = true)]
async fn a_stream_made_ahead_takes_nobodys_place() {
    let rig = Rig::new(1);
    let ahead = rig.ensure("v-ahead", 10.0).await;
    ahead.unasked.store(true, Ordering::Relaxed);
    ahead.fake_run();
    let played = rig.ensure("v-played", 10.0).await;
    let mgr = played.mgr().unwrap();
    mgr.make_room(&played).unwrap();
    assert!(rig.sessions.get("v-ahead").is_none() && *ahead.over().borrow(), "it ends");
    played.fake_run();
    // Even from one that sat idle for a while.
    tokio::time::advance(2 * Timings::default().yield_after).await;
    let refused = rig.sessions.ensure_ahead(rig.spec("v-next", 10.0)).await;
    assert!(matches!(refused, Err(HlsError::Busy)));
    assert!(rig.sessions.get("v-next").is_none() && played.has_job());

    let (left, asked) = (rig.ensure("v-left", 10.0).await, rig.ensure("v-asked", 10.0).await);
    for s in [&left, &asked] {
        s.unasked.store(true, Ordering::Relaxed);
    }
    asked.see("tv");
    tokio::time::advance(Timings::default().unasked_after + Duration::from_secs(1)).await;
    rig.sessions.sweep_once().await;
    assert!(rig.sessions.get("v-left").is_none() && rig.sessions.get("v-asked").is_some());
}

/// Port of TestLadderRungGivesWayAtTheLimit.
#[tokio::test(start_paused = true)]
async fn a_rung_gives_way_at_the_limit() {
    let rig = Rig::new(1);
    let hi = rig.sessions.ensure(rung(&rig, "v-a-r1-q720", "v-a-r1")).await.unwrap();
    let lo = rig.sessions.ensure(rung(&rig, "v-a-r1-q480", "v-a-r1")).await.unwrap();
    hi.fake_run();
    let mgr = lo.mgr().unwrap();
    mgr.make_room(&lo).unwrap();
    assert!(!hi.active(), "the rung the player left is still converting");
    // Someone else's stream, in use, still keeps its place.
    let other = rig.ensure("v-b-n1", 60.0).await;
    other.fake_run();
    assert!(matches!(mgr.make_room(&lo), Err(HlsError::Busy)), "another viewer's stream gave way");
}

/// Port of TestLeadGrowsWithTheRate and TestRateReachesTheLadder.
#[tokio::test]
async fn the_rate_reaches_the_ladder_and_the_lead() {
    let rig = Rig::new(4);
    let s = rig.ensure("v-lead", 3600.0).await;
    assert_eq!((s.rate(), s.wake_ahead(), s.rest_ahead()), (1.0, pace::WAKE_SEGS, pace::MAX_AHEAD_SEGS));
    s.set_rate(2.0);
    assert_eq!(s.wake_ahead(), 2 * pace::WAKE_SEGS);
    s.set_rate(0.5); // slower keeps what 1x keeps
    assert_eq!(s.wake_ahead(), pace::WAKE_SEGS);
    s.set_rate(0.0); // a paused player says nothing about its rate
    s.set_rate(-3.0);
    assert_eq!(s.rate(), 0.5);
    s.set_rate(400.0);
    assert_eq!(s.rate(), pace::MAX_RATE);
    // A new stream starts at the rate its player asked with.
    let mut sp = rig.spec("v-lead2", 60.0);
    sp.rate = 3.0;
    let s2 = rig.sessions.ensure(sp).await.unwrap();
    assert_eq!((s2.rate(), s2.wake_ahead()), (3.0, 3 * pace::WAKE_SEGS));
    let a = rig.sessions.ensure(rung(&rig, "v-r-720", "g-1")).await.unwrap();
    let b = rig.sessions.ensure(rung(&rig, "v-r-480", "g-1")).await.unwrap();
    let other = rig.ensure("v-x", 60.0).await;
    a.set_rate(1.5);
    assert_eq!((b.rate(), other.rate()), (1.5, 1.0));
}

/// Port of TestFallingBehindGoesFaster.
#[tokio::test(start_paused = true)]
async fn falling_behind_goes_faster() {
    let rig = Rig::new(4);
    let s = rig.ensure("v-slow", 600.0).await;
    s.set_rate(2.0);
    let t0 = Instant::now();
    let j = Job::new(0, s.choose(&s.mgr().unwrap(), None), "libx264".into());
    *lock(&j.meter) = Meter::new(t0);
    s.last_asked.store(10, Ordering::Relaxed);
    j.last_seg.store(11, Ordering::Relaxed);
    lock(&j.meter).note(t0 + pace::PACE_SETTLE, 11, 4.0);
    j.last_seg.store(14, Ordering::Relaxed); // 3 segments (12 s) in 20 s: 0.6x, at 2x
    let now = t0 + pace::PACE_SETTLE + pace::PACE_WINDOW;
    s.check_pace(&j, now);
    assert!(lock(&j.slow_since).is_some() && s.pace_step.load(Ordering::Relaxed) == 0, "the first look only notes it");
    s.check_pace(&j, now + pace::PACE_WINDOW / 2 + Duration::from_secs(1));
    assert_eq!(s.pace_step.load(Ordering::Relaxed), 1, "still behind half a window later: no faster setting");
    assert_eq!(s.preset().as_deref(), Some("ultrafast"), "veryfast two steps faster");
    let p = s.pace();
    assert!(p.fastest && p.rate == 2.0, "{p:?}");
    s.check_pace(&j, now + pace::PACE_WINDOW * 2);
    assert_eq!(s.pace_step.load(Ordering::Relaxed), 1, "only one faster setting");

    // Far ahead: however slow, nothing to do.
    let s2 = rig.ensure("v-ahead", 600.0).await;
    let j2 = Job::new(0, s2.choose(&s2.mgr().unwrap(), None), "libx264".into());
    *lock(&j2.meter) = Meter::new(t0);
    s2.last_asked.store(0, Ordering::Relaxed);
    j2.last_seg.store(40, Ordering::Relaxed);
    lock(&j2.meter).note(t0 + pace::PACE_SETTLE, 39, 4.0);
    s2.check_pace(&j2, now);
    s2.check_pace(&j2, now + pace::PACE_WINDOW);
    assert!(
        lock(&j2.slow_since).is_none() && s2.pace_step.load(Ordering::Relaxed) == 0,
        "a stream far ahead of its player is not behind"
    );
}

/// A source with many pictures a second loses some of them when a faster preset isn't enough, and the next one as big
/// starts that way.
#[tokio::test(start_paused = true)]
async fn a_picture_too_fast_to_convert_keeps_every_second_one() {
    let rig = Rig::new(4);
    let big = |id: &str, rate: u32| {
        let mut spec = rig.spec(id, 600.0);
        (spec.width, spec.height, spec.frame_rate) = (Some(3840), Some(2160), Some((rate, 1)));
        spec
    };
    let s = rig.sessions.ensure(big("v-a", 60)).await.unwrap();
    assert_eq!((s.last_step(), s.step(), s.spec_now().keep_rate), (2, 0, None));
    let mut now = Instant::now();
    for step in 1..=2 {
        let j = Job::new(0, s.choose(&s.mgr().unwrap(), None), "libx264".into());
        *lock(&j.meter) = Meter::new(now);
        s.last_asked.store(10, Ordering::Relaxed);
        lock(&j.meter).note(now + pace::PACE_SETTLE, 11, 4.0);
        j.last_seg.store(14, Ordering::Relaxed);
        now += pace::PACE_SETTLE + pace::PACE_WINDOW;
        s.check_pace(&j, now);
        s.check_pace(&j, now + pace::PACE_WINDOW / 2 + Duration::from_secs(1));
        assert_eq!(s.step(), step);
        assert_eq!(s.spec_now().keep_rate, (step == 2).then_some((60, 2)));
    }
    assert!(s.pace().fastest);
    let next = rig.sessions.ensure(big("v-b", 60)).await.unwrap();
    assert_eq!(next.spec_now().keep_rate, Some((60, 2)), "it is known by now");
    let film = rig.sessions.ensure(big("v-c", 24)).await.unwrap();
    assert_eq!((film.last_step(), film.spec_now().keep_rate), (1, None), "a film keeps all of its pictures");
}

/// Port of TestSmallMachineStartsFaster.
#[tokio::test]
async fn a_small_machine_starts_faster() {
    let small = Arc::new(AtomicBool::new(true));
    let flag = small.clone();
    let rig = Rig::with(4, move |c| c.small_machine = Arc::new(move || flag.load(Ordering::Relaxed)));
    let s = rig.ensure("v-a", 60.0).await;
    assert_eq!(s.preset().as_deref(), Some("ultrafast"));
    assert!(s.pace().fastest);
    s.set_rate(2.0);
    assert_eq!(s.preset().as_deref(), Some("ultrafast"), "2x on a small machine");
    let mut sp = rig.spec("v-x", 60.0);
    sp.quality = Quality { video_args: vec!["-c:v".into(), "libx264".into()], ..Quality::default() };
    let expert = rig.sessions.ensure(sp).await.unwrap();
    assert_eq!(expert.preset(), None, "the owner's own FFmpeg options are left as they are");
    small.store(false, Ordering::Relaxed);
    assert_eq!(s.preset(), None, "a roomy machine goes faster only when a stream falls behind");
}

/// Port of TestTooSlowSaysHowFarItGot.
#[test]
fn too_slow_says_how_far_it_got() {
    let hw = HwChoice::software(EncoderChoice::software("h264", &Quality::default(), None, false));
    let j = Job::new(4, hw.clone(), "libx264".into());
    j.stderr.lock().unwrap().write(b"Error opening input file\n");
    let e = j.too_slow(4).to_string();
    assert!(
        e.contains("none of them yet") && !e.contains("Error opening"),
        "what FFmpeg said is for the log, not for viewers: {e}"
    );
    assert_eq!(j.said(500), "Error opening input file");
    j.last_seg.store(6, Ordering::Relaxed);
    let e = j.too_slow(9).to_string();
    assert!(e.contains("segment 9") && e.contains("4 to 6"), "{e}");
    // Still running and making the ones before: the player is to ask again (503), not give up (500).
    assert!(matches!(j.too_slow(9), HlsError::StillMaking(_)), "a job still making segments");
    assert!(!matches!(j.too_slow(4), HlsError::StillMaking(_)), "one it has made already isn't coming");
    j.done.send_replace(true);
    assert!(!matches!(j.too_slow(9), HlsError::StillMaking(_)), "FFmpeg is gone");
    let j2 = Job::new(4, hw, "libx264".into());
    assert!(!matches!(j2.too_slow(4), HlsError::StillMaking(_)), "never got going");
}

/// The screen-time hook: each segment read asks, and a no stops the session.
#[tokio::test]
async fn each_segment_read_asks_whether_it_is_still_allowed() {
    let rig = Rig::new(4);
    let s = rig.ensure("v-screen", 600.0).await;
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    s.set_still_allowed(Box::new(move || c.fetch_add(1, Ordering::SeqCst) < 2));
    std::fs::write(s.seg_path(0), b"x").unwrap();
    assert!(s.segment(0).await.is_ok());
    assert!(s.segment(0).await.is_ok());
    assert!(matches!(s.segment(0).await, Err(HlsError::NotAllowed)));
    assert!(rig.sessions.get("v-screen").is_none(), "the session ended");
    assert!(!s.dir().exists());
    assert_eq!(calls.load(Ordering::SeqCst), 3);
}

/// Nothing starts FFmpeg in a session the manager let go of (the viewer's goodbye came while a request waited).
#[tokio::test]
async fn nothing_restarts_a_stream_its_viewer_left() {
    let rig = Rig::new(4);
    let s = rig.ensure("v-gone", 600.0).await;
    rig.sessions.stop("v-gone").await;
    assert!(matches!(s.start_for(10, 10).await, Err(HlsError::Ended)));
    assert!(matches!(s.seek(40.0).await, Err(HlsError::Ended)));
    assert!(!started(&s));
}

#[tokio::test]
async fn a_segment_out_of_range_is_refused() {
    let rig = Rig::new(4);
    let s = rig.ensure("v-short", 10.0).await;
    assert_eq!(s.segment_count(), 3);
    assert!(matches!(s.segment(3).await, Err(HlsError::OutOfRange)));
}

#[tokio::test]
async fn the_playlists_and_what_the_work_says() {
    let rig = Rig::new(4);
    let mut sp = rig.spec("v-pl", 10.0);
    sp.tone_map = Some(HdrRange::Pq);
    sp.audio = Some(AudioSpec::new(0));
    let s = rig.sessions.ensure(sp).await.unwrap();
    let p = s.playlist("init.mp4", |n| format!("s{n}.m4s"));
    assert!(p.contains("#EXT-X-PLAYLIST-TYPE:VOD") && p.contains("s2.m4s") && p.contains("#EXT-X-ENDLIST"));
    let w = s.work();
    assert_eq!((w.encoder.as_str(), w.gpu_encode, w.running), ("libx264", false, false));
    assert!(s.master_playlist("playlist.m3u8", |_| String::new()).contains("BANDWIDTH=8000000"));
    assert!(s.subtitle_playlist("0.vtt").contains("0.vtt"));
    assert_eq!(rig.sessions.plan_work(&rig.spec("v-new", 10.0)).encoder, "libx264");
    assert_eq!(rig.sessions.active_count(), 0);
}

// ---------------------------------------------------------------------------------------------------------------------
// With a real FFmpeg, on a tiny generated clip

fn real_ffmpeg() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(p) = std::env::var_os("WITTY_FFMPEG") {
        candidates.push(PathBuf::from(p));
    }
    candidates.extend(["/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg", "/usr/bin/ffmpeg"].map(PathBuf::from));
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|d| d.join("ffmpeg")));
    }
    candidates.into_iter().find(|c| c.is_file())
}

struct Real {
    sessions: Sessions,
    clip: Input,
    _dirs: (tempfile::TempDir, tempfile::TempDir),
}

/// A clip of test picture and silent sound, 5 frames a second, a keyframe each second.
async fn real(seconds: u32, tweak: impl FnOnce(&mut Config)) -> Option<Real> {
    let ffmpeg = real_ffmpeg()?;
    let media = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let clip = media.path().join("clip.mp4");
    let out = std::process::Command::new(&ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
        .arg(format!("testsrc=s=160x90:r=5:d={seconds}"))
        .args(["-f", "lavfi", "-i"])
        .arg(format!("anullsrc=r=22050:cl=stereo:d={seconds}"))
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-g", "5", "-c:a", "aac", "-shortest"])
        .arg(&clip)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let mut cfg = Config::new(ffmpeg, root.path().join("hls"));
    cfg.max_transcodes = 2;
    tweak(&mut cfg);
    let clip = Input::file(wms_guard::check(&clip, None).unwrap());
    Some(Real { sessions: Sessions::new(cfg), clip, _dirs: (media, root) })
}

fn spec_of(r: &Real, id: &str, duration: f64, seg: f64) -> Spec {
    let mut s = Spec::new(id, r.clip.clone(), duration);
    s.segment_sec = seg;
    s.preset = Some("ultrafast".into());
    s
}

/// An fMP4 segment starts with a `styp` or `moof` box.
fn is_fmp4_segment(b: &[u8]) -> bool {
    b.len() > 8 && (&b[4..8] == b"styp" || &b[4..8] == b"moof")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_real_conversion_gives_fmp4_segments_and_a_playlist() {
    let Some(r) = real(4, |_| {}).await else { return };
    let s = r.sessions.ensure(spec_of(&r, "v-real", 4.0, 2.0)).await.unwrap();
    let pl = s.playlist("init.mp4", |n| format!("seg{n}.m4s"));
    assert!(pl.contains("#EXT-X-MAP:URI=\"init.mp4\"") && pl.matches("#EXTINF:2.000").count() == 2, "{pl}");
    let seg0 = s.segment(0).await.unwrap();
    let seg1 = s.segment(1).await.unwrap();
    for p in [&seg0, &seg1] {
        assert!(p.extension().is_some_and(|e| e == "m4s"));
        assert!(is_fmp4_segment(&std::fs::read(p).unwrap()), "{}", p.display());
    }
    assert!(file_ready(&s.dir().join(INIT_NAME)), "the init segment is in the stream's folder");
    assert!(!Path::new(INIT_NAME).exists(), "FFmpeg wrote the init segment outside the stream's folder");
    assert_eq!(s.work().encoder, "libx264");
    r.sessions.stop("v-real").await;
    assert!(!s.dir().exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_real_seek_restarts_at_the_segment_asked_for() {
    let Some(r) = real(40, |c| c.timings.burst_settle = Duration::from_millis(10)).await else { return };
    let s = r.sessions.ensure(spec_of(&r, "v-seek", 40.0, 2.0)).await.unwrap();
    s.segment(0).await.unwrap();
    let first = s.st().job.clone().unwrap();
    // Seeking to 30 s is segment 15, keyframe-aligned: FFmpeg restarts there.
    let n = s.seek(30.0).await.unwrap();
    assert_eq!(n, 15);
    let seg = s.segment(15).await.unwrap();
    assert!(is_fmp4_segment(&std::fs::read(seg).unwrap()));
    let second = s.st().job.clone().unwrap();
    // On a fast machine the first run may already have reached segment 15 by itself; otherwise it was replaced by one
    // that started exactly there.
    if !Arc::ptr_eq(&first, &second) {
        assert!(first.finished(), "the first run is over");
        assert_eq!(second.start_seg, 15);
        assert!(s.dir().join("ffmpeg-15.m3u8").exists());
    }
    // A burst of seeks, each abandoned as the next one comes, ends with one run at the last place.
    for i in 1..=6u32 {
        let s2 = s.clone();
        let h = tokio::spawn(async move { s2.segment(i * 3).await });
        tokio::time::sleep(Duration::from_millis(20)).await;
        h.abort();
    }
    s.segment(18).await.unwrap();
    assert!(r.sessions.active_count() <= 1, "more than one FFmpeg after the burst");
    r.sessions.stop_all().await;
}

/// A newer seek takes the stream over: the older request is told to ask again, not that the stream failed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_older_request_gives_way_to_a_newer_seek() {
    let Some(r) = real(40, |c| c.timings.burst_settle = Duration::from_millis(10)).await else { return };
    let s = r.sessions.ensure(spec_of(&r, "v-newer", 40.0, 2.0)).await.unwrap();
    let s2 = s.clone();
    let older = tokio::spawn(async move { s2.segment(5).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    s.segment(15).await.unwrap();
    match older.await.unwrap() {
        Ok(_) | Err(HlsError::Superseded) => {}
        Err(e) => panic!("the older request failed as if the stream had: {e}"),
    }
    r.sessions.stop_all().await;
}

/// A remux in fMP4: FFmpeg's own growing playlist, rewritten, with the init segment and the first segments.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_real_remux_grows_a_playlist() {
    let Some(r) = real(8, |_| {}).await else { return };
    let mut sp = spec_of(&r, "v-remux", 8.0, 2.0);
    sp.copy_video = true;
    sp.growing = true;
    sp.audio = Some(AudioSpec { copy: true, ..AudioSpec::new(0) });
    let s = r.sessions.ensure(sp).await.unwrap();
    let pl = s.growing_playlist(|n| n.map_or("init".to_string(), |n| format!("seg/{n}"))).await.unwrap();
    assert!(
        pl.contains("#EXT-X-PLAYLIST-TYPE:EVENT")
            && pl.contains("#EXT-X-START:TIME-OFFSET=0,PRECISE=YES")
            && pl.contains("#EXT-X-MAP:URI=\"init\""),
        "{pl}"
    );
    assert!(pl.contains("seg/0\n"), "{pl}");
    let seg = s.segment(0).await.unwrap();
    assert!(is_fmp4_segment(&std::fs::read(seg).unwrap()));
    assert!(s.init_segment().await.is_ok());
    assert_eq!(s.work().encoder, "copy");
    r.sessions.stop_all().await;
}

/// Another bitrate holds from the segment after the next: what a player may be fetching stays, the rest is made again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bitrate_changes_while_a_stream_plays() {
    let Some(r) = real(40, |_| {}).await else { return };
    let s = r.sessions.ensure(spec_of(&r, "v-rate", 40.0, 2.0)).await.unwrap();
    s.segment(5).await.unwrap();
    let kept = std::fs::read(s.segment(0).await.unwrap()).unwrap();
    assert!(s.set_bitrate(150).await.unwrap());
    assert_eq!(s.spec_now().video_bitrate.as_deref(), Some("150k"));
    assert_eq!(std::fs::read(s.segment(0).await.unwrap()).unwrap(), kept, "what was seen isn't made again");
    assert!(is_fmp4_segment(&std::fs::read(s.segment(9).await.unwrap()).unwrap()));
    r.sessions.stop("v-rate").await;
    assert!(matches!(s.set_bitrate(300).await, Err(HlsError::Ended | HlsError::Superseded)));

    let mut copy = spec_of(&r, "v-copy", 40.0, 2.0);
    copy.copy_video = true;
    let s = r.sessions.ensure(copy).await.unwrap();
    assert!(!s.set_bitrate(150).await.unwrap(), "a copy has no bitrate of its own");
    r.sessions.stop_all().await;
}

/// A damaged file: the error says what happened to the segment, and what FFmpeg said is kept in the run, not the error.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_damaged_file_fails_the_segment() {
    let Some(r) = real(2, |_| {}).await else { return };
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("damaged.mkv");
    std::fs::write(&p, b"not a video ".repeat(4096)).unwrap();
    let input = Input::file(wms_guard::check(&p, None).unwrap());
    let mut sp = Spec::new("v-damaged", input, 60.0);
    sp.audio = None;
    let s = r.sessions.ensure(sp).await.unwrap();
    let e = s.segment(0).await.unwrap_err();
    assert!(matches!(e, HlsError::Failed { segment: 0, .. }), "{e}");
    assert_eq!(e.meaning(), crate::hls::Meaning::Failure);
    r.sessions.stop_all().await;
}

/// A file whose start is well and whose rest is junk: the first part with nothing in it is a failure, not an empty answer.
#[test]
fn a_segment_with_nothing_in_it_is_told_from_one_that_plays() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("seg1.m4s");
    std::fs::write(&p, b"\0\0\0\x18stypmsdh\0\0\0\0msdhmsix").unwrap();
    assert!(file_ready(&p) && holds_nothing(&p));
    std::fs::write(&p, b"\0\0\0\x18stypmsdh\0\0\0\0msdhmsix\0\0\0\x08moof\0\0\0\x08mdat").unwrap();
    assert!(!holds_nothing(&p));
}

/// The viewer said they were done while the page's last segment request still waited: the request ends, and nothing starts
/// FFmpeg again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_waiting_request_doesnt_restart_a_stream_its_viewer_left() {
    let Some(r) = real(40, |_| {}).await else { return };
    let s = r.sessions.ensure(spec_of(&r, "v-left", 40.0, 2.0)).await.unwrap();
    let s2 = s.clone();
    let waiting = tokio::spawn(async move { s2.segment(18).await });
    for _ in 0..200 {
        if s.active() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    r.sessions.stop("v-left").await;
    let got = waiting.await.unwrap();
    assert!(matches!(got, Err(HlsError::Ended)), "the waiting request got {got:?}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!s.active());
    assert!(matches!(s.start_for(10, 10).await, Err(HlsError::Ended)));
}

/// A selector that records what it is told, as the hardware worker's will count NVENC's sessions.
struct Recording {
    started: std::sync::Mutex<Vec<String>>,
    ended: std::sync::Mutex<Vec<String>>,
}

impl EncoderSelector for Recording {
    fn choose(&self, req: &ChoiceRequest<'_>) -> HwChoice {
        SoftwareSelector.choose(req)
    }
    fn started(&self, e: &str) {
        self.started.lock().unwrap().push(e.to_string());
    }
    fn ended(&self, e: &str) {
        self.ended.lock().unwrap().push(e.to_string());
    }
}

/// Port of TestChipBookkeepingDoesNotNeedTheManagersLock: a session picks its encoder with its own lock held, while the
/// manager holds its map lock and waits for each session's. So what a session asks of the selector must not need the map.
#[tokio::test]
async fn chip_bookkeeping_does_not_need_the_managers_lock() {
    let rec = Arc::new(Recording { started: Default::default(), ended: Default::default() });
    let sel = rec.clone();
    let rig = Rig::with(4, move |c| c.selector = sel);
    let s = rig.ensure("v-lock", 60.0).await;
    let mgr = s.mgr().unwrap();
    let _map = mgr.map.lock().unwrap(); // as make_room holds it while it looks at the sessions
    let (tx, rx) = std::sync::mpsc::channel();
    let (s2, m2) = (s.clone(), mgr.clone());
    std::thread::spawn(move || {
        let st = s2.st(); // as start_locked holds it
        let hc = s2.choose(&m2, None);
        m2.cfg.selector.started(&hc.encoder.codec);
        m2.cfg.selector.ended(&hc.encoder.codec);
        drop(st);
        tx.send(()).unwrap();
    });
    rx.recv_timeout(Duration::from_secs(10))
        .expect("a session waited for the manager's lock while the manager waited for the session");
    assert_eq!((rec.started.lock().unwrap().len(), rec.ended.lock().unwrap().len()), (1, 1));
}

/// Port of TestWhyNotTheGraphicsChip: a stream converted on the processor says why not on the chip, in words an owner can
/// act on, with the encoder tests' reasons.
#[tokio::test]
async fn why_not_the_graphics_chip() {
    use crate::hls::encoder::{EncoderStatus, HardwareReport, why_processor};
    let rig = Rig::new(4);
    let mut sp = rig.spec("v-why", 60.0);
    sp.quality.hw = vec!["h264_qsv".into(), "h264_vaapi".into()];
    let sw =
        HwChoice { level: Level::Gpu, ..HwChoice::software(EncoderChoice::software("h264", &sp.quality, None, false)) };
    let report = HardwareReport {
        done: true,
        encoders: vec![
            EncoderStatus {
                name: "h264_qsv".into(),
                label: "Intel Quick Sync".into(),
                compiled: true,
                reason: "No graphics device was passed to the container".into(),
                ..Default::default()
            },
            EncoderStatus {
                name: "h264_vaapi".into(),
                label: "VAAPI".into(),
                compiled: true,
                reason: "isn't in group 105, which owns /dev/dri/renderD128".into(),
                ..Default::default()
            },
        ],
    };
    let why = why_processor(&sp, &sw, Some(&report)).unwrap();
    assert!(
        why.contains("Intel Quick Sync: No graphics device") && why.contains("group 105"),
        "each encoder's reason: {why}"
    );
    let mut none = rig.spec("v-why2", 60.0);
    none.quality.hw.clear();
    assert!(why_processor(&none, &sw, None).unwrap().contains("Settings"), "none turned on");
    let mut copy = rig.spec("v-why3", 60.0);
    copy.copy_video = true;
    assert_eq!(why_processor(&copy, &sw, None), None, "a copy converts nothing");
    let stepped = HwChoice { level: Level::Software, ..sw.clone() };
    assert!(why_processor(&sp, &stepped, None).unwrap().contains("failed this stream earlier"));
    assert!(why_processor(&sp, &sw, None).unwrap().contains("still being tested"));
    let mut hw = sw.clone();
    hw.encoder.codec = "h264_qsv".into();
    assert_eq!(why_processor(&sp, &hw, Some(&report)), None, "Quick Sync works: nothing to say");
    let full = HardwareReport {
        done: true,
        encoders: vec![EncoderStatus {
            name: "h264_qsv".into(),
            label: "Intel Quick Sync".into(),
            compiled: true,
            working: true,
            at_cap: true,
            ..Default::default()
        }],
    };
    assert!(why_processor(&sp, &sw, Some(&full)).unwrap().contains("running as many streams as it can"));
    let none_here = HardwareReport { done: true, encoders: vec![] };
    assert_eq!(why_processor(&sp, &sw, Some(&none_here)).unwrap(), "no hardware encoder works here");
}

/// Port of the waits Go chose (LIB2-033, LIB2-048).
#[test]
fn the_waits_are_the_ones_of_the_go_server() {
    let t = Timings::default();
    assert_eq!((t.yield_after, t.pause_after), (Duration::from_secs(20), Duration::from_secs(45)));
    assert_eq!((t.burst_gap, t.burst_settle), (Duration::from_secs(1), Duration::from_millis(250)));
}

/// A viewer seen a moment ago keeps a stream when another leaves; one not seen for the pause time does not (LIB2-033).
#[tokio::test(start_paused = true)]
async fn only_a_recently_seen_viewer_keeps_a_stream() {
    let rig = Rig::new(4);
    let s = rig.ensure("v-two", 10.0).await;
    s.see("phone");
    s.see("tv");
    tokio::time::advance(Timings::default().pause_after / 2).await;
    rig.sessions.leave("v-two", "phone").await;
    assert!(rig.sessions.get("v-two").is_some(), "the other was seen a moment ago");
    let s = rig.ensure("v-three", 10.0).await;
    s.see("phone");
    s.see("tv");
    tokio::time::advance(Timings::default().pause_after + Duration::from_secs(1)).await;
    rig.sessions.leave("v-three", "phone").await;
    assert!(rig.sessions.get("v-three").is_none(), "the other was not seen for the pause time, so it is no viewer");
}

/// LIB2-032 and LIB2-045: how long an idle stream is kept, and how long a piece is waited for.
#[test]
fn idle_streams_are_cleaned_after_ten_minutes_and_forgotten_after_a_day() {
    let t = Timings::default();
    assert_eq!((t.clean_after, t.forget_after), (Duration::from_secs(10 * 60), Duration::from_secs(24 * 3600)));
    assert_eq!(t.segment_wait, Duration::from_secs(50));
    assert!(t.growing_after > Duration::from_secs(60), "a hidden page asks once a minute");
}

/// A conversion outside the sessions counts against the same limit, and its place comes free when it is dropped.
#[tokio::test]
async fn places_outside_the_sessions_share_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = Config::new("ffmpeg".into(), dir.path().into());
    cfg.max_transcodes = 2;
    let sessions = Sessions::new(cfg);
    let hd = Load { lines: 1080, ..Load::default() };
    let one = sessions.slot(hd).expect("room");
    let two = sessions.slot(hd).expect("room");
    assert!(sessions.slot(hd).is_none());
    drop(one);
    assert!(sessions.slot(hd).is_some());
    drop(two);
}

/// A place taken when a stream is accepted is kept from the next one, and comes back when nobody comes for it.
#[tokio::test]
async fn a_place_is_taken_at_once_and_given_back_when_nobody_comes() {
    let claim = Duration::from_millis(200);
    let rig = Rig::with(1, |c| c.timings.claim = claim);
    let hd = Load { lines: 1080, ..Load::default() };
    let first = rig.sessions.ensure(rig.spec("v-first", 60.0)).await.unwrap();
    let second = rig.sessions.ensure(rig.spec("v-second", 60.0)).await.unwrap();
    assert!(rig.sessions.hold(&first) && !rig.sessions.hold(&second));
    assert!(rig.sessions.slot(hd).is_none());
    tokio::time::sleep(claim * 2).await;
    assert!(rig.sessions.hold(&second));
}

/// A chip whose encoder is always offered until the stream is the processor's.
struct Chip;

impl EncoderSelector for Chip {
    fn choose(&self, req: &ChoiceRequest<'_>) -> HwChoice {
        let mut encoder = EncoderChoice::software("h264", req.quality, None, false);
        if req.level != Level::Software {
            encoder.codec = "h264_nvenc".to_string();
        }
        HwChoice { level: req.level, ..HwChoice::software(encoder) }
    }
}

/// An FFmpeg that never begins on the chip, and at once on the processor.
#[cfg(unix)]
fn stuck_chip(rig: &Rig, streams: &[&Session]) {
    use std::os::unix::fs::PermissionsExt;
    let make: String = streams.iter().map(|s| format!("echo piece > '{}'\n", s.seg_path(0).display())).collect();
    let script = format!("#!/bin/sh\ncase \"$*\" in *h264_nvenc*) exec sleep 30;; esac\n{make}exec sleep 30\n");
    let p = rig.media.path().join("ffmpeg");
    std::fs::write(&p, script).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn a_chip_that_never_begins_gives_way_to_a_processor_with_room() {
    let tools = tempfile::tempdir().unwrap();
    let ffmpeg = tools.path().join("link");
    let path = ffmpeg.clone();
    let rig = Rig::with(4, move |c| {
        c.selector = Arc::new(Chip);
        c.ffmpeg = path;
        c.cpus = 8;
    });
    std::os::unix::fs::symlink(rig.media.path().join("ffmpeg"), &ffmpeg).unwrap();
    let (a, b) = (rig.ensure("v-stuck-a", 60.0).await, rig.ensure("v-stuck-b", 60.0).await);
    stuck_chip(&rig, &[&a, &b]);
    let begun = std::time::Instant::now();
    let me = a.clone();
    let asked = tokio::spawn(async move { me.segment(0).await });
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(a.pace().preparing, "the player is told that it is being made");
    asked.await.unwrap().unwrap();
    assert!(begun.elapsed() < Duration::from_secs(10), "{:?}", begun.elapsed());
    assert_eq!(a.work().encoder, "libx264");
    assert!(!a.pace().preparing);
    // The next stream isn't kept waiting by the same chip.
    let begun = std::time::Instant::now();
    b.segment(0).await.unwrap();
    assert!(begun.elapsed() < Duration::from_secs(3), "{:?}", begun.elapsed());
}

#[cfg(unix)]
#[tokio::test]
async fn a_small_computer_goes_on_waiting_for_its_chip() {
    let rig = Rig::with(4, |c| c.small_machine = Arc::new(|| true));
    let s = rig.ensure("v-small", 60.0).await;
    let mut hw = HwChoice::software(EncoderChoice::software("h264", &Quality::default(), None, false));
    hw.encoder.codec = "h264_nvenc".to_string();
    let job = Job::new(0, hw, "h264_nvenc".to_string());
    assert!(!s.chip_is_stuck(&s.mgr().unwrap(), &job, Duration::from_secs(9)));
    assert_eq!(s.fallback.load(Ordering::Relaxed), 0);
}
