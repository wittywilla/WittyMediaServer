// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Music video matching (LIB-099): songs tied to their music videos by name, with a sync offset in milliseconds
//! (capped at 10 minutes). A shared ISRC or MusicBrainz recording is sure, and so is the same artist and title when
//! exactly one song fits and neither is another take (live, acoustic, a remix). Everything less certain is only a
//! suggestion for an administrator to look at: nothing fuzzy is ever sure. Pure functions; the database is the
//! library's.

use std::collections::{HashMap, HashSet};

/// The farthest a song's start may be from the video's, either way, in milliseconds.
pub const MAX_SYNC_MS: i64 = 10 * 60 * 1000;
/// The same take, give or take how a file was cut.
const LINE_UP_SECONDS: f64 = 2.0;
/// A video this long is a concert or a set, not one song.
const CONCERT_SECONDS: f64 = 20.0 * 60.0;
/// How alike two titles or artists must be to be suggested at all.
const CLOSE_ENOUGH: f64 = 0.8;
/// At most this many suggestions for one video.
const MAX_SUGGESTIONS: usize = 3;

/// A sync offset within the cap, or None.
pub fn valid_sync_ms(ms: i64) -> Option<i64> {
    (-MAX_SYNC_MS..=MAX_SYNC_MS).contains(&ms).then_some(ms)
}

/// A song or a music video as matching sees it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Recording {
    /// The library's id.
    pub id: i64,
    /// Title.
    pub title: String,
    /// A song's artist and album artist; a video's artist.
    pub artists: Vec<String>,
    /// ISRC, cleaned ("" for none).
    pub isrc: String,
    /// MusicBrainz recording id, cleaned ("" for none).
    pub mbid: String,
    /// Length (0 when unknown).
    pub seconds: f64,
}

/// How a pair was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// The same ISRC.
    Isrc,
    /// The same MusicBrainz recording.
    Recording,
    /// The same artist and title.
    Name,
    /// A nearly-the-same title or artist.
    Close,
}

/// A song and a video that belong together. Sure pairs are tied; the rest are suggestions.
#[derive(Debug, Clone, PartialEq)]
pub struct Pair {
    /// The song.
    pub song_id: i64,
    /// The video.
    pub video_id: i64,
    /// How they were found.
    pub how: How,
    /// Whether to tie them without asking.
    pub sure: bool,
    /// Where the song's start is in the video, when the two line up (0).
    pub sync_ms: Option<i64>,
}

// ---- name folding

/// A letter with its accent taken off.
fn unaccent(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
        'ď' | 'đ' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
        'ķ' => "k",
        'ĺ' | 'ļ' | 'ľ' | 'ł' => "l",
        'ñ' | 'ń' | 'ņ' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => "o",
        'ŕ' | 'ŗ' | 'ř' => "r",
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => "s",
        'ţ' | 'ť' | 'ț' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
        'ŵ' => "w",
        'ý' | 'ÿ' | 'ŷ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        'ß' => "ss",
        'æ' => "ae",
        'œ' => "oe",
        _ => return None,
    })
}

/// Folds a name for comparing: accents and case gone, "&" read as "and", anything that is not a letter or a digit
/// made a single space.
pub fn key(s: &str) -> String {
    let mut b = String::new();
    let mut space = false;
    for c in s.chars().flat_map(char::to_lowercase) {
        if (0x300..0x370).contains(&(c as u32)) {
            continue; // the accent of a letter already written
        }
        if c == '&' || c == '+' {
            if !b.is_empty() && !space {
                b.push(' ');
            }
            b.push_str("and ");
            space = true;
        } else if let Some(plain) = unaccent(c) {
            b.push_str(plain);
            space = false;
        } else if c.is_alphanumeric() {
            b.push(c);
            space = false;
        } else if !b.is_empty() && !space {
            b.push(' ');
            space = true;
        }
    }
    b.trim().to_owned()
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn words_of(s: &str) -> Vec<String> {
    s.split(|c: char| !is_word(c)).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

const DROP_WORDS: [&str; 18] = [
    "official", "video", "videoclip", "clip", "lyric", "lyrics", "audio", "visualizer", "visualiser", "hd", "hq", "4k", "1080p", "720p",
    "remaster", "remastered", "explicit", "clean",
];

fn bracket_has_drop_word(inner: &str) -> bool {
    let l = inner.to_lowercase();
    words_of(&l).iter().any(|w| DROP_WORDS.contains(&w.as_str()) || w == "mv") || l.contains("m/v")
}

/// Takes out every bracket for which `drop(inside)` says so, replacing it with a space.
fn remove_brackets(s: &str, drop: impl Fn(&str) -> bool) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(open) = rest.find(['(', '[', '{']) {
        let after = &rest[open + 1..];
        match after.find([')', ']', '}']) {
            Some(close) if drop(&after[..close]) => {
                out.push_str(&rest[..open]);
                out.push(' ');
                rest = &after[close + 1..];
            }
            _ => {
                let step = open + 1;
                out.push_str(&rest[..step]);
                rest = &rest[step..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn drop_tail(s: &str, keywords: &[&str]) -> String {
    for (i, c) in s.char_indices() {
        if !matches!(c, '-' | '|' | '–' | '—') || !s[..i].ends_with(char::is_whitespace) {
            continue;
        }
        let after = &s[i + c.len_utf8()..];
        if !after.starts_with(char::is_whitespace) {
            continue;
        }
        let a = after.trim_start().to_lowercase();
        let hit = keywords.is_empty()
            || keywords.iter().any(|k| a.starts_with(k) && a[k.len()..].chars().next().is_none_or(|n| !is_word(n)));
        if hit {
            return s[..i].trim_end().to_owned();
        }
    }
    s.to_owned()
}

/// Takes out "feat. X", "ft X", "featuring X" (with its bracket) from a title or an artist.
fn remove_featuring(s: &str) -> String {
    let lower = s.to_lowercase();
    if lower.len() != s.len() {
        return s.to_owned(); // case folding changed lengths: leave it be
    }
    let b = lower.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let boundary = i == 0 || !is_word(lower[..i].chars().next_back().unwrap_or(' '));
        if boundary {
            for w in ["featuring", "feat", "ft"] {
                if lower[i..].starts_with(w) {
                    let mut j = i + w.len();
                    if w != "featuring" && b.get(j) == Some(&b'.') {
                        j += 1;
                    }
                    if lower[j..].starts_with(char::is_whitespace) {
                        // The match starts at an optional bracket and white space before the word.
                        let mut start = i;
                        while start > 0 && b[start - 1].is_ascii_whitespace() {
                            start -= 1;
                        }
                        if start > 0 && matches!(b[start - 1], b'(' | b'[') {
                            start -= 1;
                        } else {
                            start = i.min(start);
                            start = if start < i && b[start..i].iter().all(u8::is_ascii_whitespace) { start } else { i };
                        }
                        let tail = &s[j..];
                        let end = tail.find([')', ']']).map_or(s.len(), |p| j + p + 1);
                        return format!("{} {}", &s[..start], &s[end..]);
                    }
                }
            }
        }
        i += lower[i..].chars().next().map_or(1, char::len_utf8);
    }
    s.to_owned()
}

/// A song or video title for comparing, with what a video adds taken off: "Lights (Official Music Video) [HD]" is
/// "lights".
pub fn title_key(title: &str) -> String {
    let t = remove_brackets(title, bracket_has_drop_word);
    let t = drop_tail(&t, &["official", "lyric", "music video", "video", "audio", "visualizer", "visualiser"]);
    key(&remove_featuring(&t))
}

/// A title with every bracket and tail gone, so "Autumn (Live)" and "Autumn - Acoustic" are both "autumn".
fn base_key(title: &str) -> String {
    let t = remove_featuring(title);
    let t = remove_brackets(&t, |_| true);
    key(&drop_tail(&t, &[]))
}

/// The main artist for comparing: "A feat. B" and "A ft B" are "a"; a leading "The" does not count.
pub fn artist_key(artist: &str) -> String {
    let k = key(&remove_featuring(artist));
    k.strip_prefix("the ").map_or(k.clone(), str::to_owned)
}

const TAKE_WORDS: [&str; 12] = ["live", "acoustic", "unplugged", "demo", "remix", "mix", "edit", "version", "instrumental", "karaoke", "cover", "session"];

/// Whether a title names another take of a song: live, acoustic, a remix.
pub fn is_take(title: &str) -> bool {
    let t = remove_brackets(title, bracket_has_drop_word);
    words_of(&t).iter().any(|w| TAKE_WORDS.contains(&w.as_str()) || w == "rehearsal")
}

/// How alike two keys are, from 0 to 1, by edit distance.
pub fn similar(a: &str, b: &str) -> f64 {
    if a == b {
        return 1.0;
    }
    let (ra, rb): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if ra.is_empty() || rb.is_empty() || ra.len() > 200 || rb.len() > 200 {
        return 0.0;
    }
    let mut prev: Vec<usize> = (0..=rb.len()).collect();
    let mut cur = vec![0; rb.len() + 1];
    for i in 1..=ra.len() {
        cur[0] = i;
        for j in 1..=rb.len() {
            let cost = usize::from(ra[i - 1] != rb[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    1.0 - prev[rb.len()] as f64 / ra.len().max(rb.len()) as f64
}

// ---- matching

fn pair_of(s: &Recording, v: &Recording, how: How, sure: bool) -> Pair {
    let lines_up = s.seconds > 0.0 && v.seconds > 0.0 && (s.seconds - v.seconds).abs() <= LINE_UP_SECONDS;
    Pair { song_id: s.id, video_id: v.id, how, sure, sync_ms: lines_up.then_some(0) }
}

/// Up to `n` songs, nearest the video's length first (the lower id first when they tie), each song once.
fn best<'a>(list: &[&'a Recording], v: &Recording, n: usize) -> Vec<&'a Recording> {
    let mut seen = HashSet::new();
    let mut uniq: Vec<&Recording> = list.iter().copied().filter(|s| seen.insert(s.id)).collect();
    uniq.sort_by(|a, b| {
        let (da, db) = ((a.seconds - v.seconds).abs(), (b.seconds - v.seconds).abs());
        da.total_cmp(&db).then(a.id.cmp(&b.id))
    });
    uniq.truncate(n);
    uniq
}

fn keep_unskipped<'a>(list: Option<&Vec<&'a Recording>>, v: &Recording, skip: &dyn Fn(i64, i64) -> bool) -> Vec<&'a Recording> {
    let mut seen = HashSet::new();
    list.map(|l| l.iter().copied().filter(|s| !skip(s.id, v.id) && seen.insert(s.id)).collect()).unwrap_or_default()
}

/// Pairs videos with songs. `skip(song, video)` leaves out pairs someone has untied.
pub fn match_videos<'a>(songs: &'a [Recording], videos: &[Recording], skip: impl Fn(i64, i64) -> bool) -> Vec<Pair> {
    let mut by_isrc: HashMap<&str, Vec<&'a Recording>> = HashMap::new();
    let mut by_mbid: HashMap<&str, Vec<&Recording>> = HashMap::new();
    let mut by_name: HashMap<(String, String), Vec<&Recording>> = HashMap::new();
    let mut by_title: HashMap<String, Vec<&Recording>> = HashMap::new();
    let mut by_artist: HashMap<String, Vec<&Recording>> = HashMap::new();
    let mut title_keys: HashMap<i64, String> = HashMap::new();
    for s in songs {
        if !s.isrc.is_empty() {
            by_isrc.entry(&s.isrc).or_default().push(s);
        }
        if !s.mbid.is_empty() {
            by_mbid.entry(&s.mbid).or_default().push(s);
        }
        let t = title_key(&s.title);
        if t.is_empty() {
            continue;
        }
        title_keys.insert(s.id, t.clone());
        by_title.entry(t.clone()).or_default().push(s);
        let mut seen = HashSet::new();
        for a in &s.artists {
            let k = artist_key(a);
            if k.is_empty() || !seen.insert(k.clone()) {
                continue;
            }
            by_name.entry((t.clone(), k.clone())).or_default().push(s);
            by_artist.entry(k).or_default().push(s);
        }
    }
    let mut out = Vec::new();
    for v in videos {
        if v.seconds >= CONCERT_SECONDS {
            continue;
        }
        let keep = |list: Option<&Vec<&'a Recording>>| keep_unskipped(list, v, &skip);
        // The same recording, by its codes: as sure as it gets. Several files of one recording (an album and a
        // best-of) are one song, so the closest length wins.
        if !v.isrc.is_empty()
            && let Some(s) = best(&keep(by_isrc.get(v.isrc.as_str())), v, 1).first()
        {
            out.push(pair_of(s, v, How::Isrc, true));
            continue;
        }
        if !v.mbid.is_empty()
            && let Some(s) = best(&keep(by_mbid.get(v.mbid.as_str())), v, 1).first()
        {
            out.push(pair_of(s, v, How::Recording, true));
            continue;
        }
        let t = title_key(&v.title);
        let a = v.artists.first().map(|a| artist_key(a)).unwrap_or_default();
        if t.is_empty() {
            continue;
        }
        let v_take = is_take(&v.title);
        let named = keep(by_name.get(&(t.clone(), a.clone())));
        if !a.is_empty() && !named.is_empty() {
            let same: Vec<&Recording> = named.iter().copied().filter(|s| is_take(&s.title) == v_take).collect();
            if same.len() == 1 {
                out.push(pair_of(same[0], v, How::Name, true));
                continue;
            }
            for s in best(&named, v, MAX_SUGGESTIONS) {
                out.push(pair_of(s, v, How::Name, false));
            }
            continue;
        }
        // Close: the same title by an artist whose name is nearly the same, or a title nearly the same by the same
        // artist. Only ever suggested.
        let mut close: Vec<&Recording> = Vec::new();
        for s in keep(by_title.get(&t)) {
            if !a.is_empty() && s.artists.iter().any(|sa| similar(&artist_key(sa), &a) >= CLOSE_ENOUGH) {
                close.push(s);
            }
        }
        if !a.is_empty() {
            for s in keep(by_artist.get(&a)) {
                let st = title_keys.get(&s.id).map_or("", String::as_str);
                if st != t && (similar(st, &t) >= CLOSE_ENOUGH || base_key(&s.title) == base_key(&v.title)) {
                    close.push(s);
                }
            }
        }
        for s in best(&close, v, MAX_SUGGESTIONS) {
            out.push(pair_of(s, v, How::Close, false));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: i64, title: &str, artist: &str, seconds: f64) -> Recording {
        Recording { id, title: title.into(), artists: vec![artist.into()], seconds, ..Recording::default() }
    }

    #[test]
    fn keys() {
        for (i, want) in [
            ("Lights (Official Music Video)", "lights"), ("Zburătorul [HD]", "zburatorul"), ("Eat The Sun - Official Video", "eat the sun"),
            ("Rock & Roll (feat. Someone Else)", "rock and roll"), ("The Beatles", "the beatles"), ("Song ft. A, B", "song"),
            ("Les voyages de l'âme", "les voyages de l ame"), ("Autumn (Live)", "autumn live"), ("Tune (M/V)", "tune"),
        ] {
            assert_eq!(title_key(i), want, "{i}");
        }
        for (i, want) in [("The Beatles", "beatles"), ("Tora feat. Someone", "tora"), ("Doc & Lena", "doc and lena"), ("MYA Symphony Orchestra", "mya symphony orchestra")] {
            assert_eq!(artist_key(i), want, "{i}");
        }
        assert!(is_take("Autumn (Live at the Hall)") && is_take("Lights - Acoustic") && !is_take("Lights (Official Video)"));
        assert_eq!(base_key("Autumn (Live)"), base_key("Autumn - Acoustic"));
    }

    fn find(ps: &[Pair], s: i64, v: i64) -> Option<&Pair> {
        ps.iter().find(|p| p.song_id == s && p.video_id == v)
    }

    #[test]
    fn matching() {
        let mut songs = vec![
            rec(1, "Lights", "Cinnamon Chasers", 300.0), rec(2, "Autumn", "Tes Elations", 200.0), rec(3, "Autumn", "Tes Elations", 260.0),
            rec(4, "Eat the Sun", "Tora", 240.0), rec(5, "Revolution (Live)", "Fontano", 250.0), rec(6, "Mocassin", "Razrfish", 180.0),
            rec(7, "About Life", "Someofw", 0.0), rec(8, "Tu", "All In", 0.0),
        ];
        songs[3].isrc = "AUABC1600001".into();
        songs[6].mbid = "1a2b3c4d-1111-2222-3333-444455556666".into();
        let mut videos = vec![
            rec(101, "Lights (Official Video)", "Cinnamon Chasers", 301.0), rec(102, "Autumn", "Tes Elations", 259.0), rec(103, "A different title", "Someone", 250.0),
            rec(104, "Revolution", "FONTANO", 250.0), rec(105, "Mocassins", "Razrfish", 0.0), rec(106, "About life", "Somebody", 0.0),
            rec(107, "Tu", "All In", 3600.0), rec(108, "Lights", "Cinnamon Chaser", 0.0),
        ];
        videos[2].isrc = "AUABC1600001".into();
        videos[5].mbid = "1a2b3c4d-1111-2222-3333-444455556666".into();
        let ps = match_videos(&songs, &videos, |_, _| false);
        let p = find(&ps, 1, 101).expect("tied");
        assert!(p.sure && p.how == How::Name && p.sync_ms == Some(0), "{p:?}");
        for s in [2, 3] {
            assert!(find(&ps, s, 102).is_some_and(|p| !p.sure), "two songs that fit are only suggestions");
        }
        let p = find(&ps, 4, 103).expect("isrc");
        assert!(p.sure && p.how == How::Isrc && p.sync_ms.is_none());
        assert!(find(&ps, 5, 104).is_some_and(|p| !p.sure), "a live take is only a suggestion");
        assert!(find(&ps, 6, 105).is_some_and(|p| !p.sure && p.how == How::Close));
        assert!(find(&ps, 7, 106).is_some_and(|p| p.sure && p.how == How::Recording));
        assert!(find(&ps, 8, 107).is_none(), "a concert is no song's video");
        assert!(find(&ps, 1, 108).is_some_and(|p| !p.sure));
        assert!(ps.iter().all(|p| !(p.sure && p.how == How::Close)));
        let ps = match_videos(&songs, &videos, |s, v| s == 1 && v == 101);
        assert!(find(&ps, 1, 101).is_none(), "an untied pair stays untied");
    }

    #[test]
    fn sync_is_capped_at_ten_minutes() {
        assert_eq!(valid_sync_ms(600_000), Some(600_000));
        assert_eq!(valid_sync_ms(-600_001), None);
    }

    #[test]
    fn similar_is_edit_distance() {
        assert!(similar("mocassin", "mocassins") >= CLOSE_ENOUGH && similar("abc", "xyz") < 0.1 && similar("", "a") == 0.0);
    }
}
