// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Finding the part episodes of a season share (LIB-124): the title sequence at the front, the credits music at the back.
//! Nothing marks it in the files, so it is found by ear: each episode's sound is turned into a fingerprint, the
//! fingerprints of neighbouring episodes are slid over each other, and the longest stretch where they agree is the shared
//! part.
//!
//! The fingerprint is the one Haitsma and Kalker described ("A Highly Robust Audio Fingerprinting System", 2002), cut
//! down: sound at 5512 Hz, mono, a frame ten times a second, the energy in 17 bands from 300 Hz to 2 kHz, and 16 bits per
//! frame that say whether the difference between neighbouring bands rose or fell since the frame before. Two recordings of
//! the same music agree on most bits whatever their loudness or encoding; two different sounds agree on about half.
//!
//! It is sized for a small machine: ten minutes of an episode is 6.6 MB of sound and 6000 fingerprints, and comparing two
//! episodes is 36 million 16-bit comparisons. The sound comes from ffmpeg through a runner closure ([`PcmRunner`]), so
//! the matching is tested on made-up fingerprints and needs no program.

use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::path::Path;

use super::{Kind, Marker, Source};

/// What the sound is resampled to, in Hz. Title music is recognisable well below 2 kHz, and less sound is less work.
pub const SAMPLE_RATE: usize = 5512;
/// How many fingerprints a second of sound makes.
pub const FRAMES_PER_SEC: usize = 10;
const FRAME_LEN: usize = 2048;
const HOP: usize = SAMPLE_RATE / FRAMES_PER_SEC;
const BANDS: usize = 17;
/// Marks a frame too quiet to say anything: two silences are alike, and that mustn't count as a match.
pub const SILENT: u32 = 1 << 31;

/// How much of the front of an episode is listened to for the intro, in seconds.
pub const HEAD_SEC: u32 = 600;
/// How much of the back is listened to for the credits, in seconds.
pub const TAIL_SEC: u32 = 420;
/// The shortest believable intro; a shorter shared stretch is something else (a sting).
pub const MIN_INTRO_SEC: usize = 15;
/// The longest believable intro; a longer one is two copies of the same episode.
pub const MAX_INTRO_SEC: usize = 180;
/// The shortest believable credits.
pub const MIN_CREDITS_SEC: usize = 15;
/// The longest believable credits.
pub const MAX_CREDITS_SEC: usize = 400;
/// The most episodes compared in one go.
pub const MAX_EPISODES: usize = 60;

/// One value per frame: 16 bits, or [`SILENT`].
pub type Fingerprint = Vec<u32>;

struct Tables {
    edges: [usize; BANDS + 1],
    window: Vec<f64>,
}

fn tables() -> &'static Tables {
    static T: std::sync::OnceLock<Tables> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        // The FFT bins where each band starts, spaced evenly in pitch from 300 Hz to 2 kHz.
        let mut edges = [0usize; BANDS + 1];
        for (i, e) in edges.iter_mut().enumerate() {
            let hz = 300.0 * (2000.0f64 / 300.0).powf(i as f64 / BANDS as f64);
            *e = (hz * FRAME_LEN as f64 / SAMPLE_RATE as f64).round() as usize;
        }
        let window = (0..FRAME_LEN).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f64 / (FRAME_LEN - 1) as f64).cos()).collect();
        Tables { edges, window }
    })
}

/// An in-place radix-2 transform; the length is a power of two.
fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut size = 2;
    while size <= n {
        let ang = -2.0 * PI / size as f64;
        let (wr, wi) = (ang.cos(), ang.sin());
        let mut start = 0;
        while start < n {
            let (mut cr, mut ci) = (1.0f64, 0.0f64);
            for k in 0..size / 2 {
                let (a, b) = (start + k, start + k + size / 2);
                let (tr, ti) = (re[b] * cr - im[b] * ci, re[b] * ci + im[b] * cr);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let next = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = next;
            }
            start += size;
        }
        size <<= 1;
    }
}

/// Fingerprints mono 16-bit little-endian sound at [`SAMPLE_RATE`]. Less than one frame of sound gives nothing.
pub fn from_pcm(pcm: &[u8]) -> Fingerprint {
    let n = pcm.len() / 2;
    if n < FRAME_LEN {
        return Vec::new();
    }
    let t = tables();
    let frames = (n - FRAME_LEN) / HOP + 1;
    let mut out = Vec::with_capacity(frames);
    let (mut re, mut im) = (vec![0.0f64; FRAME_LEN], vec![0.0f64; FRAME_LEN]);
    let mut prev = [0.0f64; BANDS];
    for f in 0..frames {
        let off = f * HOP * 2;
        let mut loud = 0.0f64;
        for i in 0..FRAME_LEN {
            let s = f64::from(i16::from_le_bytes([pcm[off + 2 * i], pcm[off + 2 * i + 1]]));
            loud += s * s;
            re[i] = s * t.window[i];
            im[i] = 0.0;
        }
        fft(&mut re, &mut im);
        let mut e = [0.0f64; BANDS];
        for (b, eb) in e.iter_mut().enumerate() {
            for k in t.edges[b]..t.edges[b + 1] {
                *eb += re[k] * re[k] + im[k] * im[k];
            }
        }
        let mut v = 0u32;
        for b in 0..BANDS - 1 {
            if (e[b] - e[b + 1]) - (prev[b] - prev[b + 1]) > 0.0 {
                v |= 1 << b;
            }
        }
        prev = e;
        // Quieter than about -60 dB of full scale: nothing to recognise.
        if (loud / FRAME_LEN as f64).sqrt() < 33.0 {
            v = SILENT;
        }
        out.push(v);
    }
    out
}

/// A stretch two fingerprints share, in frames: `[start_a, start_a + len)` of the first is the same sound as
/// `[start_b, start_b + len)` of the second.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Match {
    /// Where it starts in the first.
    pub start_a: usize,
    /// Where it starts in the second.
    pub start_b: usize,
    /// How many frames.
    pub len: usize,
    /// The share of bits that agree over the stretch: 0.5 for chance and 1 for the same recording.
    pub score: f64,
}

impl Match {
    /// The match as times in each recording: start and end in the first, then in the second, in seconds.
    pub fn seconds(&self) -> (f64, f64, f64, f64) {
        let f = FRAMES_PER_SEC as f64;
        (
            self.start_a as f64 / f,
            (self.start_a + self.len) as f64 / f,
            self.start_b as f64 / f,
            (self.start_b + self.len) as f64 / f,
        )
    }
}

/// How many of a frame's 16 bits may differ and the frames still count as the same sound. Chance gives 8; at most 4
/// happens by chance for 1 frame in 26.
const MAX_BIT_ERRORS: u32 = 4;
/// How many frames in a row may disagree inside a match: a second and a half of an episode's own sound over the titles
/// (a voice, a door).
const MAX_GAP: usize = 15;
/// At least this share of a match's frames agree.
const MIN_DENSITY: f64 = 0.6;
/// The window, in frames, a match's ends are held to: two seconds.
const EDGE: usize = 20;

fn agrees(x: u32, y: u32) -> Option<u32> {
    if x & SILENT == 0 && y & SILENT == 0 {
        let e = (x ^ y).count_ones();
        (e <= MAX_BIT_ERRORS).then_some(e)
    } else {
        None
    }
}

/// Finds the longest stretch `a` and `b` share that is at least `min_frames` long, trying every way of sliding one over
/// the other. It is deterministic: of two equally long stretches the earlier in `a` wins.
pub fn longest(a: &[u32], b: &[u32], min_frames: usize) -> Option<Match> {
    if a.is_empty() || b.is_empty() {
        return None;
    }
    let mut best = Match::default();
    let mut found = false;
    let (la, lb) = (a.len() as i64, b.len() as i64);
    for d in -(la - 1)..lb {
        // a[i] against b[i + d]
        let i0 = (-d).max(0);
        let n = (la - i0).min(lb - (i0 + d));
        if n < 0 || (n as usize) < min_frames || n as usize <= best.len {
            continue;
        }
        let (i0, n) = (i0 as usize, n as usize);
        let (mut start, mut hits, mut agree, mut gap, mut last_hit) = (None::<usize>, 0usize, 0u32, 0usize, 0usize);
        let flush = |start: &mut Option<usize>,
                     hits: &mut usize,
                     agree: &mut u32,
                     gap: &mut usize,
                     last_hit: usize,
                     best: &mut Match,
                     found: &mut bool| {
            if let Some(s) = *start {
                let length = last_hit - s + 1;
                if length >= min_frames && length > best.len && *hits as f64 >= MIN_DENSITY * length as f64 {
                    *best = Match {
                        start_a: s,
                        start_b: (s as i64 + d) as usize,
                        len: length,
                        score: f64::from(*agree) / (16.0 * *hits as f64),
                    };
                    *found = true;
                }
            }
            *start = None;
            *hits = 0;
            *agree = 0;
            *gap = 0;
        };
        for i in i0..i0 + n {
            let (x, y) = (a[i], b[(i as i64 + d) as usize]);
            if let Some(e) = agrees(x, y) {
                if start.is_none() {
                    start = Some(i);
                }
                hits += 1;
                agree += 16 - e;
                gap = 0;
                last_hit = i;
                continue;
            }
            if start.is_some() {
                gap += 1;
                if gap > MAX_GAP {
                    flush(&mut start, &mut hits, &mut agree, &mut gap, last_hit, &mut best, &mut found);
                }
            }
        }
        flush(&mut start, &mut hits, &mut agree, &mut gap, last_hit, &mut best, &mut found);
    }
    if !found {
        return None;
    }
    let best = trim(a, b, best);
    (best.len >= min_frames).then_some(best)
}

/// Pulls a match's ends in to where the agreement is solid. A stray frame that happens to agree a second before the music
/// starts would otherwise be taken for its start.
fn trim(a: &[u32], b: &[u32], mut m: Match) -> Match {
    let d = m.start_b as i64 - m.start_a as i64;
    let hit = |i: usize| agrees(a[i], b[(i as i64 + d) as usize]).is_some();
    let solid = |from: usize| ((from..from + EDGE).filter(|&i| hit(i)).count() as f64) >= MIN_DENSITY * EDGE as f64;
    let (mut start, mut end) = (m.start_a, m.start_a + m.len);
    while end - start >= EDGE && !(hit(start) && solid(start)) {
        start += 1;
    }
    while end - start >= EDGE && !(hit(end - 1) && solid(end - EDGE)) {
        end -= 1;
    }
    if end - start < EDGE {
        return Match::default();
    }
    m.start_a = start;
    m.start_b = (start as i64 + d) as usize;
    m.len = end - start;
    m
}

/// A stretch of one episode, in seconds from its start.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    /// Where it starts.
    pub start: f64,
    /// Where it ends.
    pub end: f64,
}

/// What was worked out for one episode. A none was not found.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Found {
    /// The shared titles.
    pub intro: Option<Range>,
    /// The shared credits.
    pub credits: Option<Range>,
}

impl Found {
    /// What was found, as markers with source [`Source::Detected`].
    pub fn markers(&self) -> Vec<Marker> {
        let ms = |r: Range| ((r.start * 1000.0).round() as i64, (r.end * 1000.0).round() as i64);
        let mut out = Vec::new();
        if let Some(r) = self.intro {
            let (s, e) = ms(r);
            out.push(Marker::new(Kind::Intro, s, e, Source::Detected));
        }
        if let Some(r) = self.credits {
            let (s, e) = ms(r);
            out.push(Marker::new(Kind::Credits, s, e, Source::Detected));
        }
        out
    }
}

/// One episode to compare: `head` is the fingerprint of its first [`HEAD_SEC`] seconds, `tail` of its last [`TAIL_SEC`],
/// and `tail_start` where the tail begins in the episode. Either may be empty, and then that end isn't looked at.
#[derive(Debug, Clone, Default)]
pub struct Episode {
    /// Its number.
    pub id: i64,
    /// Its front.
    pub head: Fingerprint,
    /// Its back.
    pub tail: Fingerprint,
    /// Where the tail begins, in seconds.
    pub tail_start: f64,
}

/// Compares each episode with the next (and with the one after that, if the next shares nothing: a clip show, a
/// special), and gives each the range it shares with a neighbour. When an episode shares a range with both its
/// neighbours, the longer is kept. Episodes are compared in the order given. `between` is called between comparisons,
/// so the caller can give way to other work or stop: an error from it ends the run with what was found so far, and is
/// returned with it.
pub fn season<E>(eps: &[Episode], between: &mut dyn FnMut() -> Result<(), E>) -> (BTreeMap<i64, Found>, Option<E>) {
    let eps = &eps[..eps.len().min(MAX_EPISODES)];
    let mut out: BTreeMap<i64, Found> = BTreeMap::new();
    fn keep(out: &mut BTreeMap<i64, Found>, id: i64, intro: bool, r: Range) {
        let f = out.entry(id).or_default();
        let slot = if intro { &mut f.intro } else { &mut f.credits };
        if slot.is_none_or(|s| r.end - r.start > s.end - s.start) {
            *slot = Some(r);
        }
    }
    let mut compare = |a: &Episode, b: &Episode, out: &mut BTreeMap<i64, Found>| -> Result<bool, E> {
        between()?;
        let mut hit = false;
        if let Some(m) = longest(&a.head, &b.head, MIN_INTRO_SEC * FRAMES_PER_SEC)
            && m.len <= MAX_INTRO_SEC * FRAMES_PER_SEC
        {
            let (sa, ea, sb, eb) = m.seconds();
            keep(out, a.id, true, Range { start: sa, end: ea });
            keep(out, b.id, true, Range { start: sb, end: eb });
            hit = true;
        }
        if let Some(m) = longest(&a.tail, &b.tail, MIN_CREDITS_SEC * FRAMES_PER_SEC)
            && m.len <= MAX_CREDITS_SEC * FRAMES_PER_SEC
        {
            let (sa, ea, sb, eb) = m.seconds();
            keep(out, a.id, false, Range { start: a.tail_start + sa, end: a.tail_start + ea });
            keep(out, b.id, false, Range { start: b.tail_start + sb, end: b.tail_start + eb });
        }
        Ok(hit)
    };
    for i in 0..eps.len().saturating_sub(1) {
        match compare(&eps[i], &eps[i + 1], &mut out) {
            Err(e) => return (out, Some(e)),
            Ok(false) if i + 2 < eps.len() => {
                if let Err(e) = compare(&eps[i], &eps[i + 2], &mut out) {
                    return (out, Some(e));
                }
            }
            Ok(_) => {}
        }
    }
    (out, None)
}

// ---------------------------------------------------------------- the sound

/// Runs ffmpeg with these arguments and gives what it wrote to its standard output. The caller owns the program, its
/// limits and its time, as with the pictures crate's runner.
pub type PcmRunner<'a> = &'a dyn Fn(&[String]) -> Result<Vec<u8>, String>;

/// The most sound taken from one end of an episode, in bytes: [`HEAD_SEC`] seconds and a little over.
pub const MAX_PCM_BYTES: usize = 2 * SAMPLE_RATE * (HEAD_SEC as usize + 5);

/// The arguments that make mono 16-bit sound at [`SAMPLE_RATE`] from the front or back of a file: `-sseof` for the back
/// seeks from the end, so a long file isn't read through.
pub fn pcm_args(input: &Path, tail: bool) -> Vec<String> {
    let mut a: Vec<String> = ["-v", "error", "-nostdin", "-threads", "1"].iter().map(|s| (*s).to_owned()).collect();
    if tail {
        a.extend(["-sseof".to_owned(), format!("-{TAIL_SEC}")]);
    } else {
        a.extend(["-t".to_owned(), HEAD_SEC.to_string()]);
    }
    a.extend(["-i".to_owned(), input.to_string_lossy().into_owned()]);
    a.extend(["-map", "0:a:0", "-vn", "-sn", "-dn", "-ac", "1", "-ar"].iter().map(|s| (*s).to_owned()));
    a.push(SAMPLE_RATE.to_string());
    a.extend(["-f", "s16le", "-"].iter().map(|s| (*s).to_owned()));
    a
}

/// Listens to the front and back of one episode. `duration_ms` is its length when known: the tail starts that far from
/// the end, or at the start of a short episode. A failing run for one end leaves that end out.
pub fn episode_of(run: PcmRunner<'_>, id: i64, input: &Path, duration_ms: Option<i64>) -> Episode {
    let sound = |tail: bool| -> Fingerprint {
        match run(&pcm_args(input, tail)) {
            Ok(mut b) => {
                b.truncate(MAX_PCM_BYTES);
                from_pcm(&b)
            }
            Err(_) => Vec::new(),
        }
    };
    let head = sound(false);
    let tail = sound(true);
    let tail_start = duration_ms.map_or(0.0, |d| (d as f64 / 1000.0 - f64::from(TAIL_SEC)).max(0.0));
    Episode { id, head, tail, tail_start }
}

/// Runs a program with these arguments and keeps at most `cap` bytes of what it writes to standard output, then stops it.
/// A convenient runner for [`episode_of`] where the caller has a path to ffmpeg.
pub fn run_program(program: &Path, args: &[String], cap: usize) -> Result<Vec<u8>, String> {
    use std::io::Read;
    use std::process::Stdio;
    let args: Vec<std::ffi::OsString> = args.iter().map(Into::into).collect();
    let mut child = wms_media::proc::std_command(program, &args)
        .map_err(|e| e.to_string())?
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    if let Some(so) = child.stdout.take() {
        so.take(cap as u64).read_to_end(&mut out).map_err(|e| e.to_string())?;
    }
    // Reading stopped at the cap or the end: either way it's done with.
    let _ = child.kill();
    let status = child.wait().map_err(|e| e.to_string())?;
    if out.is_empty() && !status.success() {
        return Err("the program failed".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small deterministic generator, so the made-up sound is the same every run.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
    }
    fn rng(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// Sec seconds of made-up "music": a few notes at a time that change twice a second, from a seed.
    fn music(seed: u64, sec: f64) -> Vec<f64> {
        let mut r = rng(seed);
        let n = (sec * SAMPLE_RATE as f64) as usize;
        let mut out = vec![0.0; n];
        let mut freqs = [0.0f64; 4];
        for (i, o) in out.iter_mut().enumerate() {
            if i % (SAMPLE_RATE / 2) == 0 {
                for f in &mut freqs {
                    *f = 300.0 * 2f64.powf(r.next() * 2.7); // 300 Hz to about 2 kHz
                }
            }
            let t = i as f64 / SAMPLE_RATE as f64;
            for (k, f) in freqs.iter().enumerate() {
                *o += (2.0 * PI * f * t).sin() / (k + 1) as f64;
            }
        }
        out
    }

    /// Sec seconds of noise shaped like talk: different every time.
    fn speech(seed: u64, sec: f64) -> Vec<f64> {
        let mut r = rng(seed);
        let n = (sec * SAMPLE_RATE as f64) as usize;
        let mut low = 0.0;
        (0..n)
            .map(|i| {
                low = 0.9 * low + 0.1 * (r.next() * 2.0 - 1.0);
                let env = 0.5 + 0.5 * (2.0 * PI * 3.0 * i as f64 / SAMPLE_RATE as f64).sin();
                low * env * 4.0
            })
            .collect()
    }

    /// Mixes the parts end to end into 16-bit sound at the given loudness, with a little noise over everything, as a
    /// different encode would have.
    fn pcm(seed: u64, gain: f64, parts: &[&[f64]]) -> Vec<u8> {
        let mut r = rng(seed);
        let mut out = Vec::new();
        for p in parts {
            for s in *p {
                let v = ((s * gain + (r.next() * 2.0 - 1.0) * 0.02) * 6000.0).round().clamp(-32768.0, 32767.0) as i16;
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        out
    }

    fn silence(sec: f64) -> Vec<f64> {
        vec![0.0; (sec * SAMPLE_RATE as f64) as usize]
    }
    fn near(got: f64, want: f64, tol: f64) -> bool {
        (got - want).abs() <= tol
    }
    const MIN_INTRO: usize = MIN_INTRO_SEC * FRAMES_PER_SEC;

    #[test]
    fn finds_the_shared_intro() {
        let theme = music(1, 30.0);
        // Episode A: 20 s of talk, the theme, more talk. Episode B: 65 s of talk first, the theme quieter, then other talk.
        let a = from_pcm(&pcm(10, 1.0, &[&speech(100, 20.0), &theme, &speech(101, 40.0)]));
        let b = from_pcm(&pcm(11, 0.5, &[&speech(200, 65.0), &theme, &speech(201, 25.0)]));
        let m = longest(&a, &b, MIN_INTRO).expect("the shared theme wasn't found");
        let (sa, ea, sb, eb) = m.seconds();
        assert!(
            near(sa, 20.0, 1.5) && near(ea, 50.0, 1.5) && near(sb, 65.0, 1.5) && near(eb, 95.0, 1.5),
            "found {sa:.1}-{ea:.1} and {sb:.1}-{eb:.1}"
        );
        assert!(m.score >= 0.85, "score {:.2} for the same recording", m.score);
    }

    #[test]
    fn refuses_what_is_not_shared() {
        let cases: Vec<(&str, Vec<u8>, Vec<u8>)> = vec![
            (
                "two different episodes",
                pcm(1, 1.0, &[&speech(1, 60.0), &music(5, 30.0)]),
                pcm(2, 1.0, &[&speech(2, 60.0), &music(6, 30.0)]),
            ),
            ("silence in both", pcm(1, 0.0, &[&silence(60.0)]), pcm(2, 0.0, &[&silence(60.0)])),
            (
                "a five-second sting",
                pcm(1, 1.0, &[&speech(3, 30.0), &music(7, 5.0), &speech(4, 30.0)]),
                pcm(2, 1.0, &[&speech(5, 40.0), &music(7, 5.0), &speech(6, 20.0)]),
            ),
            (
                "silence then talk",
                pcm(1, 1.0, &[&silence(30.0), &speech(7, 30.0)]),
                pcm(2, 1.0, &[&silence(30.0), &speech(8, 30.0)]),
            ),
        ];
        for (name, x, y) in cases {
            if let Some(m) = longest(&from_pcm(&x), &from_pcm(&y), MIN_INTRO) {
                panic!("{name}: matched {m:?}");
            }
        }
        assert!(
            longest(&[], &from_pcm(&pcm(1, 1.0, &[&music(1, 30.0)])), 10).is_none(),
            "matched nothing against something"
        );
        assert!(from_pcm(&[0u8; 100]).is_empty(), "a fingerprint from less than one frame of sound");
    }

    #[test]
    fn survives_talk_over_the_titles() {
        let theme = music(3, 40.0);
        let mut spoiled = theme.clone();
        // One second of an episode's own sound over the middle of the titles.
        for (i, s) in speech(9, 1.0).iter().enumerate() {
            spoiled[15 * SAMPLE_RATE + i] += s * 6.0;
        }
        let a = from_pcm(&pcm(1, 1.0, &[&speech(1, 10.0), &theme, &speech(2, 10.0)]));
        let b = from_pcm(&pcm(2, 1.0, &[&speech(3, 10.0), &spoiled, &speech(4, 10.0)]));
        let m = longest(&a, &b, MIN_INTRO).expect("a second of talk split the intro");
        assert!(m.len >= 37 * FRAMES_PER_SEC, "{m:?}");
    }

    #[test]
    fn a_season_gives_each_episode_its_own_times() {
        let (theme, credits) = (music(1, 25.0), music(2, 20.0));
        let head = |seed: u64, before: f64| {
            from_pcm(&pcm(seed, 1.0, &[&speech(seed * 10, before), &theme, &speech(seed * 10 + 1, 30.0)]))
        };
        let tail = |seed: u64| from_pcm(&pcm(seed, 1.0, &[&speech(seed * 10 + 2, 20.0), &credits]));
        let eps = vec![
            Episode { id: 1, head: head(1, 5.0), tail: tail(1), tail_start: 1300.0 },
            Episode { id: 2, head: head(2, 40.0), tail: tail(2), tail_start: 1250.0 },
            // A special with titles and credits of its own.
            Episode {
                id: 3,
                head: from_pcm(&pcm(3, 1.0, &[&speech(30, 30.0), &music(50, 25.0)])),
                tail: from_pcm(&pcm(3, 1.0, &[&speech(31, 40.0)])),
                tail_start: 0.0,
            },
            Episode { id: 4, head: head(4, 12.0), tail: tail(4), tail_start: 1280.0 },
        ];
        let mut calls = 0;
        let (got, err) = season::<()>(&eps, &mut || {
            calls += 1;
            Ok(())
        });
        assert!(err.is_none());
        assert!(calls > 0, "the run never gave way between comparisons");
        for (id, before) in [(1, 5.0), (2, 40.0), (4, 12.0)] {
            let i = got[&id].intro.unwrap_or_else(|| panic!("episode {id} has no intro"));
            assert!(
                near(i.start, before, 1.5) && near(i.end, before + 25.0, 1.5),
                "episode {id} intro: {i:?}, want {before}-{}",
                before + 25.0
            );
        }
        let s = got.get(&3).copied().unwrap_or_default();
        assert!(s.intro.is_none() && s.credits.is_none(), "the special shares nothing, but got {s:?}");
        let c = got[&1].credits.expect("episode 1 credits");
        assert!(near(c.start, 1320.0, 1.5) && near(c.end, 1340.0, 1.5), "{c:?}");
        let ms = got[&1].markers();
        assert_eq!((ms[0].kind, ms[0].source), (Kind::Intro, Source::Detected));
        assert_eq!(ms[1].kind, Kind::Credits);
        // Stopping part-way keeps what was found and says why it stopped.
        let mut n = 0;
        let (part, err) = season(&eps, &mut || {
            n += 1;
            if n > 1 { Err("stopped") } else { Ok(()) }
        });
        assert_eq!(err, Some("stopped"));
        assert!(part[&1].intro.is_some());
        // Two copies of one episode share everything: that isn't an intro.
        let same = vec![
            Episode { id: 1, head: from_pcm(&pcm(1, 1.0, &[&music(8, 300.0)])), ..Episode::default() },
            Episode { id: 2, head: from_pcm(&pcm(2, 1.0, &[&music(8, 300.0)])), ..Episode::default() },
        ];
        let (dup, _) = season::<()>(&same, &mut || Ok(()));
        assert!(
            dup.get(&1).is_none_or(|f| f.intro.is_none()),
            "five shared minutes were taken for an intro: {:?}",
            dup.get(&1)
        );
    }

    #[test]
    fn an_episode_is_listened_to_through_the_runner() {
        let args = pcm_args(Path::new("/a/b.mkv"), true);
        assert!(
            args.windows(2).any(|w| w == ["-sseof", "-420"])
                && args.contains(&"s16le".to_owned())
                && args.windows(2).any(|w| w == ["-ar", "5512"])
        );
        let head = pcm_args(Path::new("/a/b.mkv"), false);
        assert!(head.windows(2).any(|w| w == ["-t", "600"]) && head.windows(2).any(|w| w == ["-i", "/a/b.mkv"]));
        let sound = pcm(1, 1.0, &[&music(1, 30.0)]);
        let calls = std::cell::RefCell::new(Vec::new());
        let run = |a: &[String]| -> Result<Vec<u8>, String> {
            calls.borrow_mut().push(a.contains(&"-sseof".to_owned()));
            if a.contains(&"-sseof".to_owned()) { Err("no tail".into()) } else { Ok(sound.clone()) }
        };
        let e = episode_of(&run, 7, Path::new("/a/b.mkv"), Some(1_500_000));
        assert_eq!((e.id, e.head.is_empty(), e.tail.is_empty()), (7, false, true));
        assert!(near(e.tail_start, 1080.0, 0.001));
        assert_eq!(*calls.borrow(), vec![false, true]);
        assert_eq!(episode_of(&run, 1, Path::new("x"), Some(100_000)).tail_start, 0.0);
        assert_eq!(episode_of(&run, 1, Path::new("x"), None).tail_start, 0.0);
    }

    fn ffmpeg() -> Option<std::path::PathBuf> {
        ["/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg", "/usr/bin/ffmpeg"]
            .iter()
            .map(std::path::PathBuf::from)
            .find(|p| p.exists())
    }

    /// Two clips made by ffmpeg that share a stretch of made-up music, listened to through ffmpeg. The sound goes into
    /// files and through the fingerprint; nothing is played.
    #[test]
    fn two_generated_clips_share_a_section() {
        let Some(bin) = ffmpeg() else {
            eprintln!("ffmpeg isn't here, so the real-ffmpeg test is skipped");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let note =
            |k: u32| format!("sin(2*PI*t*(300+1700*abs(mod(sin(floor(t*2)*12.9898+{k}*78.233)*43758.5453,1))))/{k}");
        let melody = format!("aevalsrc='{}+{}+{}+{}':d=20:s=44100", note(1), note(2), note(3), note(4));
        let make = |name: &str, before: u32, after: u32, seed: u32| -> std::path::PathBuf {
            let out = dir.path().join(name);
            let graph = "[0:a][1:a][2:a]concat=n=3:v=0:a=1,aformat=sample_fmts=s16:channel_layouts=mono[a]".to_string();
            let status = std::process::Command::new(&bin)
                .args(["-v", "error", "-nostdin", "-y", "-f", "lavfi", "-i"])
                .arg(format!("anoisesrc=d={before}:r=44100:c=pink:a=0.3:seed={seed}"))
                .args(["-f", "lavfi", "-i"])
                .arg(&melody)
                .args(["-f", "lavfi", "-i"])
                .arg(format!("anoisesrc=d={after}:r=44100:c=brown:a=0.3:seed={}", seed + 1))
                .args(["-filter_complex", &graph, "-map", "[a]", "-c:a", "pcm_s16le"])
                .arg(&out)
                .status()
                .unwrap();
            assert!(status.success(), "ffmpeg couldn't make {name}");
            out
        };
        let a = make("a.wav", 5, 8, 11);
        let b = make("b.wav", 12, 6, 21);
        let c = make("c.wav", 7, 7, 31); // a clip with no melody at all would be another test: this one shares it too
        let run = |args: &[String]| run_program(&bin, args, MAX_PCM_BYTES);
        let ea = episode_of(&run, 1, &a, Some(33_000));
        let eb = episode_of(&run, 2, &b, Some(38_000));
        assert!(ea.head.len() > 300 && eb.head.len() > 300, "{} {}", ea.head.len(), eb.head.len());
        let m = longest(&ea.head, &eb.head, MIN_INTRO).expect("the shared section wasn't found");
        let (sa, ea_end, sb, eb_end) = m.seconds();
        assert!(
            near(sa, 5.0, 2.0) && near(ea_end, 25.0, 2.0) && near(sb, 12.0, 2.0) && near(eb_end, 32.0, 2.0),
            "found {sa:.1}-{ea_end:.1} and {sb:.1}-{eb_end:.1}"
        );
        let ec = episode_of(&run, 3, &c, Some(34_000));
        let (found, err) = season::<()>(&[ea, eb, ec], &mut || Ok(()));
        assert!(err.is_none());
        let i = found[&2].intro.expect("episode 2's intro");
        assert!(near(i.start, 12.0, 2.0) && near(i.end, 32.0, 2.0), "{i:?}");
        // A program that isn't there gives an error and no sound, not a panic.
        assert!(run_program(Path::new("/nonexistent/ffmpeg"), &[], 10).is_err());
    }
}
