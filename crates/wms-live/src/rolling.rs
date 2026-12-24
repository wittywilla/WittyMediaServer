// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The playlist of a live stream: the segments of one run of FFmpeg after another, the oldest let go of.

use std::{
    collections::VecDeque,
    fmt::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use jiff::Timestamp;

/// How long a segment that has left the playlist can still be fetched.
const GRACE: Duration = Duration::from_secs(60);
/// The most a window holds on disk, bytes, however long it is: six hours of a high bitrate would be many times this.
const MOST_BYTES: u64 = 16 << 30;
/// The least that is kept, seconds: a player holds back three segments from the end.
const LEAST: f64 = 30.0;

/// A segment.
#[derive(Debug, Clone, PartialEq)]
struct Segment {
    run: u32,
    n: u32,
    length: f64,
    /// When it is on, as the stream's clock has it.
    at: Timestamp,
    /// Where its own time stamps begin, seconds.
    pts: f64,
    /// The first of its run.
    first: bool,
    /// Its file's size.
    size: u64,
}

/// The segments that can be played, and those on their way out.
#[derive(Debug)]
pub(crate) struct Rolling {
    dir: PathBuf,
    /// What the names of its files begin with: the picture's none, a sound track's its own.
    prefix: String,
    window: f64,
    held: VecDeque<Segment>,
    length: f64,
    /// What the segments held take on disk, and the most they may.
    size: u64,
    most: u64,
    /// Segments and runs that have left the front.
    sequence: u64,
    breaks: u64,
    target: u32,
    gone: VecDeque<(Instant, PathBuf)>,
    /// No more will come.
    over: bool,
}

/// A segment in the playlist FFmpeg writes: its number and length.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Written {
    pub n: u32,
    pub length: f64,
}

/// Reads FFmpeg's own playlist.
pub(crate) fn written(list: &str) -> Vec<Written> {
    let mut length = None;
    let mut out = Vec::new();
    for l in list.lines() {
        if let Some(v) = l.strip_prefix("#EXTINF:") {
            length = v.split(',').next().and_then(|v| v.trim().parse::<f64>().ok());
        } else if !l.starts_with('#')
            && let Some(n) = l.rsplit(['/', '\\']).next().and_then(|n| n.strip_prefix("seg")?.strip_suffix(".m4s"))
            && let (Ok(n), Some(length)) = (n.parse(), length.take())
        {
            out.push(Written { n, length });
        }
    }
    out
}

/// The folder of a run.
pub(crate) fn run_dir(dir: &Path, run: u32) -> PathBuf {
    dir.join(format!("r{run}"))
}

/// The file of a segment in its run's folder, as FFmpeg names it.
pub(crate) fn segment_file(n: u32) -> String {
    format!("seg{n:05}.m4s")
}

impl Rolling {
    pub(crate) fn new(dir: PathBuf, window: f64, target: u32) -> Rolling {
        Rolling {
            dir,
            prefix: String::new(),
            window: window.max(LEAST),
            held: VecDeque::new(),
            length: 0.0,
            size: 0,
            most: MOST_BYTES,
            sequence: 0,
            breaks: 0,
            target,
            gone: VecDeque::new(),
            over: false,
        }
    }

    /// One whose names in the playlist begin with `prefix`.
    pub(crate) fn named(dir: PathBuf, prefix: String, window: f64, target: u32) -> Rolling {
        Rolling { prefix, ..Rolling::new(dir, window, target) }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// How many seconds can be played.
    pub(crate) fn length(&self) -> f64 {
        self.length
    }

    /// Segments up to this long are coming: the length a playlist names for them may not change later.
    pub(crate) fn expect(&mut self, longest: f64) {
        self.target = self.target.max(longest.ceil() as u32);
    }

    pub(crate) fn over(&mut self) {
        self.over = true;
    }

    /// Takes a finished segment, and lets go of what is older than the window.
    pub(crate) fn push(&mut self, run: u32, w: Written, at: Timestamp, pts: f64) {
        let first = self.held.back().is_none_or(|s| s.run != run);
        self.target = self.target.max(w.length.round() as u32);
        self.length += w.length;
        let size = std::fs::metadata(run_dir(&self.dir, run).join(segment_file(w.n))).map_or(0, |m| m.len());
        self.size += size;
        self.held.push_back(Segment { run, n: w.n, length: w.length, at, pts, first, size });
        // Past the window, or past what it may take on disk; the latter still leaves what a player holds back.
        while let Some(f) = self.held.front()
            && (self.length - f.length >= self.window || self.size > self.most && self.length - f.length >= LEAST)
        {
            let Some(old) = self.held.pop_front() else { break };
            self.length -= old.length;
            self.size -= old.size;
            self.sequence += 1;
            let folder = run_dir(&self.dir, old.run);
            if self.held.front().is_some_and(|n| n.run != old.run) {
                // The run's last: its folder goes whole. The break in front of the next one has gone by.
                self.breaks += 1;
                self.gone.push_back((Instant::now(), folder));
            } else {
                self.gone.push_back((Instant::now(), folder.join(segment_file(old.n))));
                if let Some(next) = self.held.front_mut() {
                    next.first = true;
                }
            }
        }
        while self.gone.front().is_some_and(|(at, _)| at.elapsed() > GRACE) {
            let Some((_, p)) = self.gone.pop_front() else { break };
            let _ = if p.extension().is_some() { std::fs::remove_file(&p) } else { std::fs::remove_dir_all(&p) };
        }
    }

    /// The playlist. The first segment held says which init segment it needs, as does the first of every run.
    pub(crate) fn text(&self) -> String {
        self.list(&self.prefix, "m4s", true)
    }

    /// The playlist of a subtitle that goes with the picture's: a file of words for each of its segments.
    pub(crate) fn words(&self, prefix: &str) -> String {
        self.list(prefix, "vtt", false)
    }

    /// The times of the segment a name such as `3-7.vtt` means: its run, and from when to when it is on.
    pub(crate) fn span(&self, name: &str) -> Option<(u32, f64, f64)> {
        let (run, n) = name.strip_suffix(".vtt")?.split_once('-')?;
        let (run, n): (u32, u32) = (run.parse().ok()?, n.parse().ok()?);
        self.held.iter().find(|g| g.run == run && g.n == n).map(|g| (run, g.pts, g.pts + g.length))
    }

    fn list(&self, prefix: &str, ending: &str, init: bool) -> String {
        let mut s = String::with_capacity(200 + self.held.len() * 90);
        let _ = write!(
            s,
            "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:{}\n#EXT-X-MEDIA-SEQUENCE:{}\n#EXT-X-DISCONTINUITY-SEQUENCE:{}\n#EXT-X-SERVER-CONTROL:HOLD-BACK={}\n#EXT-X-INDEPENDENT-SEGMENTS\n",
            self.target,
            self.sequence,
            self.breaks,
            self.target * 3
        );
        for (i, g) in self.held.iter().enumerate() {
            if g.first {
                if i > 0 {
                    s.push_str("#EXT-X-DISCONTINUITY\n");
                }
                if init {
                    let _ = writeln!(s, "#EXT-X-MAP:URI=\"{prefix}r{}.mp4\"", g.run);
                }
                let _ = writeln!(s, "#EXT-X-PROGRAM-DATE-TIME:{:.3}", g.at);
            }
            let _ = write!(s, "#EXTINF:{:.5},\n{prefix}r{}-{}.{ending}\n", g.length, g.run, g.n);
        }
        if self.over {
            s.push_str("#EXT-X-ENDLIST\n");
        }
        s
    }

    /// The file a name in the playlist means.
    pub(crate) fn file(&self, name: &str) -> Option<PathBuf> {
        let number = |s: &str| s.bytes().all(|b| b.is_ascii_digit()).then(|| s.parse::<u32>().ok())?;
        let rest = name.strip_prefix(self.prefix.as_str())?.strip_prefix('r')?;
        let path = if let Some(run) = rest.strip_suffix(".mp4") {
            run_dir(&self.dir, number(run)?).join("init.mp4")
        } else {
            let (run, n) = rest.strip_suffix(".m4s")?.split_once('-')?;
            run_dir(&self.dir, number(run)?).join(segment_file(number(n)?))
        };
        path.is_file().then_some(path)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn at(s: i64) -> Timestamp {
        Timestamp::from_second(1_700_000_000 + s).unwrap()
    }

    #[test]
    fn ffmpegs_list_is_read() {
        let l = "#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:4.004000,\nseg00007.m4s\n#EXTINF:1.5,\n/t/r1/seg00008.m4s\n#EXTINF:2,\nother.ts\n#EXT-X-ENDLIST\n";
        assert_eq!(written(l), [Written { n: 7, length: 4.004 }, Written { n: 8, length: 1.5 }]);
        assert!(written("").is_empty());
    }

    #[test]
    fn a_window_holds_only_so_many_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let mut r = Rolling::new(dir.path().into(), 3600.0, 4);
        r.most = 250;
        std::fs::create_dir_all(run_dir(dir.path(), 0)).unwrap();
        for n in 0..20 {
            std::fs::write(run_dir(dir.path(), 0).join(segment_file(n)), [0; 100]).unwrap();
            r.push(0, Written { n, length: 10.0 }, at(i64::from(n) * 10), f64::from(n) * 10.0);
        }
        // Over the size, but never less than a player holds back.
        assert_eq!((r.held.len(), r.size), (3, 300));
        assert!(r.text().contains("#EXT-X-MEDIA-SEQUENCE:17\n"));
    }

    #[test]
    fn runs_are_joined_and_the_oldest_let_go() {
        let dir = tempfile::tempdir().unwrap();
        let mut r = Rolling::new(dir.path().into(), 30.0, 4);
        for run in 0..2 {
            std::fs::create_dir_all(run_dir(dir.path(), run)).unwrap();
        }
        std::fs::write(run_dir(dir.path(), 0).join("init.mp4"), "i").unwrap();
        std::fs::write(run_dir(dir.path(), 0).join(segment_file(0)), "s").unwrap();
        for n in 0..3 {
            r.push(0, Written { n, length: 4.0 }, at(i64::from(n) * 4), 0.0);
        }
        r.push(1, Written { n: 0, length: 4.0 }, at(12), 12.0);
        let t = r.text();
        assert!(t.contains("#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-DISCONTINUITY-SEQUENCE:0\n"), "{t}");
        assert_eq!(t.matches("#EXT-X-DISCONTINUITY\n").count(), 1);
        assert!(
            t.contains("#EXT-X-DISCONTINUITY\n#EXT-X-MAP:URI=\"r1.mp4\"\n#EXT-X-PROGRAM-DATE-TIME:2023-11-14T22:13:32"),
            "{t}"
        );
        assert!(!t.contains("ENDLIST"));
        assert!(r.file("r0.mp4").is_some() && r.file("r0-0.m4s").is_some());
        for bad in ["r0-9.m4s", "r9.mp4", "r../x.mp4", "r0-+0.m4s", "index.m3u8", "r-.m4s", ""] {
            assert!(r.file(bad).is_none(), "{bad}");
        }
        // Past the window: the first run goes whole, and is counted.
        for n in 1..8 {
            r.push(1, Written { n, length: 4.0 }, at(12 + i64::from(n) * 4), 0.0);
        }
        let t = r.text();
        assert!(t.contains("#EXT-X-MEDIA-SEQUENCE:3\n#EXT-X-DISCONTINUITY-SEQUENCE:1\n"), "{t}");
        assert!(!t.contains("#EXT-X-DISCONTINUITY\n") && t.contains("URI=\"r1.mp4\"") && !t.contains("r0"), "{t}");
        // Then the front of a run that goes on still names its init segment.
        r.push(1, Written { n: 8, length: 5.4 }, at(44), 44.0);
        let t = r.text();
        assert!(
            t.contains("TARGETDURATION:5")
                && t.contains("HOLD-BACK=15\n")
                && t.contains("SEQUENCE:4\n")
                && t.contains("DATE-TIME:2023-11-14T22:13:36"),
            "{t}"
        );
        r.over();
        assert!(r.text().ends_with("#EXT-X-ENDLIST\n"));
    }
}
