// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Checking a manifest: every field this version uses has the right kind of value within its limits, and every name it
//! gives is a member of the archive. Fields it doesn't know are left alone.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use crate::info::{Error, Info, Problem};
use crate::{MAX_FILTERS, MAX_PICTURES, MAX_SCENES, MAX_SEGMENTS, ROLES, SEGMENT_TYPES, lang, time, valid_member_name};

const SHORT: usize = 200;
const LONG: usize = 20_000;
const MAX_TIME: f64 = 7.0 * 24.0 * 3600.0;

type Obj = Map<String, Value>;

struct Checker<'a> {
    files: &'a BTreeMap<String, Vec<u8>>,
    problems: Vec<Problem>,
}

/// A field's value; null is the same as left out.
fn get<'v>(o: &'v Obj, key: &str) -> Option<&'v Value> {
    o.get(key).filter(|v| !v.is_null())
}

fn join(at: &str, key: &str) -> String {
    if at.is_empty() { key.to_owned() } else { format!("{at}.{key}") }
}

fn id_ok(s: &str) -> bool {
    (1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
}

fn digits(s: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

fn aspect_ok(s: &str) -> bool {
    let side = |p: &str| match p.split_once('.') {
        Some((a, b)) => digits(a, 1, 2) && digits(b, 1, 3),
        None => digits(p, 1, 2),
    };
    s.split_once(':').is_some_and(|(a, b)| side(a) && side(b))
}

fn date_ok(s: &str) -> bool {
    s.len() == 10 && s.parse::<jiff::civil::Date>().is_ok()
}

fn date_time_ok(s: &str) -> bool {
    s.as_bytes().get(10) == Some(&b'T') && s.parse::<jiff::Timestamp>().is_ok()
}

fn isrc_ok(s: &str) -> bool {
    // CC-XXX-YY-NNNNN, the dashes optional.
    let b = s.as_bytes();
    let mut at = 0;
    for (len, class) in [(2, 0), (3, 1), (2, 2), (5, 2)] {
        if at > 0 && b.get(at) == Some(&b'-') {
            at += 1;
        }
        let Some(part) = b.get(at..at + len) else { return false };
        let fits = |c: &u8| match class {
            0 => c.is_ascii_uppercase(),
            1 => c.is_ascii_uppercase() || c.is_ascii_digit(),
            _ => c.is_ascii_digit(),
        };
        if !part.iter().all(fits) {
            return false;
        }
        at += len;
    }
    at == b.len()
}

fn key_ok(s: &str) -> bool {
    let mut c = s.chars();
    if !matches!(c.next(), Some('A'..='G' | 'a'..='g')) {
        return false;
    }
    let mut rest = c.as_str();
    rest = rest.strip_prefix(['#', 'b', '♯', '♭']).unwrap_or(rest);
    rest = rest.strip_prefix([' ', '\t']).unwrap_or(rest);
    matches!(rest, "" | "m" | "min" | "minor" | "maj" | "major")
}

impl Checker<'_> {
    fn bad(&mut self, at: impl Into<String>, what: impl Into<String>) {
        if self.problems.len() < 100 {
            self.problems.push(Problem { place: at.into(), what: what.into() });
        }
    }

    fn check_text(&mut self, at: &str, s: &str, max: usize) {
        if s.chars().nth(max).is_some() {
            self.bad(at, format!("longer than {max} characters"));
        }
        if s.chars().any(|c| (c < ' ' && c != '\n' && c != '\t') || c == '\u{7f}') {
            self.bad(at, "holds control characters");
        }
    }

    fn text<'v>(&mut self, at: &str, o: &'v Obj, key: &str, max: usize) -> Option<&'v str> {
        let v = get(o, key)?;
        let at = join(at, key);
        let Some(s) = v.as_str() else {
            self.bad(at, "has to be text");
            return None;
        };
        self.check_text(&at, s, max);
        Some(s)
    }

    fn number(&mut self, at: &str, o: &Obj, key: &str, min: f64, max: f64) -> Option<f64> {
        let v = get(o, key)?;
        let n = v.as_f64().filter(|n| (min..=max).contains(n));
        if n.is_none() {
            self.bad(join(at, key), format!("has to be a number between {min} and {max}"));
        }
        n
    }

    fn whole(&mut self, at: &str, o: &Obj, key: &str, min: i64, max: i64) -> Option<i64> {
        let v = get(o, key)?;
        let n = v.as_i64().filter(|n| (min..=max).contains(n));
        if n.is_none() {
            self.bad(join(at, key), format!("has to be a whole number between {min} and {max}"));
        }
        n
    }

    fn flag(&mut self, at: &str, o: &Obj, key: &str) {
        if get(o, key).is_some_and(|v| !v.is_boolean()) {
            self.bad(join(at, key), "has to be true or false");
        }
    }

    fn time(&mut self, at: &str, o: &Obj, key: &str) -> Option<f64> {
        let v = get(o, key)?;
        let at = join(at, key);
        match time::seconds(v) {
            Some(s) if (0.0..=MAX_TIME).contains(&s) => Some(s),
            Some(_) => {
                self.bad(at, "a time has to be between 0 and 7 days");
                None
            }
            None => {
                self.bad(at, "is not a time: use seconds or h:mm:ss");
                None
            }
        }
    }

    /// A start and, if there is one, an end after it. `needs_end`: a filter has to say where it stops.
    fn range(&mut self, at: &str, o: &Obj, needs_end: bool) {
        if get(o, "start").is_none() {
            self.bad(join(at, "start"), "has to say where it starts");
        }
        let start = self.time(at, o, "start");
        let end = self.time(at, o, "end");
        if needs_end && get(o, "end").is_none() {
            self.bad(join(at, "end"), "has to say where it ends");
        }
        if let (Some(s), Some(e)) = (start, end)
            && e <= s
        {
            self.bad(join(at, "end"), "has to come after the start");
        }
    }

    fn one_of(&mut self, at: &str, o: &Obj, key: &str, allowed: &[&str]) {
        if let Some(v) = get(o, key)
            && !v.as_str().is_some_and(|s| allowed.contains(&s))
        {
            self.bad(join(at, key), format!("{v} is not one of {}", allowed.join(", ")));
        }
    }

    fn required_one_of(&mut self, at: &str, o: &Obj, key: &str, allowed: &[&str]) {
        if get(o, key).is_none() {
            self.bad(join(at, key), format!("has to be one of {}", allowed.join(", ")));
        }
        self.one_of(at, o, key, allowed);
    }

    fn object<'v>(&mut self, at: &str, o: &'v Obj, key: &str) -> Option<&'v Obj> {
        let v = get(o, key)?;
        let found = v.as_object();
        if found.is_none() {
            self.bad(join(at, key), "has to be an object");
        }
        found
    }

    fn array<'v>(&mut self, at: &str, o: &'v Obj, key: &str, max: usize) -> &'v [Value] {
        let Some(v) = get(o, key) else { return &[] };
        let at = join(at, key);
        let Some(a) = v.as_array() else {
            self.bad(at, "has to be a list");
            return &[];
        };
        if a.len() > max {
            self.bad(at, format!("more than {max} entries"));
            return &[];
        }
        a
    }

    /// The objects of a list, each with its place.
    fn objects<'v>(&mut self, at: &str, o: &'v Obj, key: &str, max: usize) -> Vec<(String, &'v Obj)> {
        let mut out = Vec::new();
        for (i, v) in self.array(at, o, key, max).iter().enumerate() {
            let at = format!("{}[{i}]", join(at, key));
            match v.as_object() {
                Some(o) => out.push((at, o)),
                None => self.bad(at, "has to be an object"),
            }
        }
        out
    }

    fn strings(&mut self, at: &str, o: &Obj, key: &str, max_len: usize) {
        for (i, v) in self.array(at, o, key, 50).iter().enumerate() {
            let at = format!("{}[{i}]", join(at, key));
            match v.as_str() {
                Some(s) => self.check_text(&at, s, max_len),
                None => self.bad(at, "has to be text"),
            }
        }
    }

    fn tag(&mut self, at: &str, o: &Obj, key: &str) {
        if let Some(s) = self.text(at, o, key, 35)
            && !s.is_empty()
            && lang::canonical(s).is_none()
        {
            self.bad(
                join(at, key),
                format!("{s:?} is not a language code (use one such as en, deu, pt-BR or zh-Hant)"),
            );
        }
    }

    /// A name of another member: a plain name, in the right folder, of a member that is there. Never a URL or a path.
    fn member(&mut self, at: &str, name: &str, folder: &str) {
        if !valid_member_name(name) {
            self.bad(at, format!("has to name a file inside the .wittyinfo, in its {folder} folder"));
        } else if !name.to_ascii_lowercase().starts_with(&format!("{folder}/")) {
            self.bad(at, format!("has to be in the {folder} folder of the .wittyinfo"));
        } else if !self.files.contains_key(name) {
            self.bad(at, format!("names {name}, which isn't in the .wittyinfo"));
        }
    }

    /// An id, not used before.
    fn id(&mut self, at: &str, o: &Obj, seen: &mut BTreeSet<String>) -> Option<String> {
        let v = get(o, "id")?;
        let at = join(at, "id");
        match v.as_str() {
            Some("") => None,
            Some(s) if id_ok(s) => {
                if !seen.insert(s.to_owned()) {
                    self.bad(at, format!("the id {s:?} is used twice"));
                }
                Some(s.to_owned())
            }
            _ => {
                self.bad(at, "an id is up to 64 letters, digits and _ . : -");
                None
            }
        }
    }

    fn identity(&mut self, id: &Obj) {
        let at = "identity";
        if self.time(at, id, "durationSec").unwrap_or(0.0) <= 0.0 {
            self.bad("identity.durationSec", "has to be the video's length");
        }
        self.number(at, id, "toleranceSec", 0.0, 600.0);
        self.text(at, id, "fileName", 255);
        self.text(at, id, "edition", SHORT);
        self.whole(at, id, "fileSize", 0, i64::MAX);
        if let Some(fp) = self.object(at, id, "fingerprint") {
            self.text("identity.fingerprint", fp, "kind", 64);
            self.text("identity.fingerprint", fp, "value", 512);
        }
    }

    fn authorship(&mut self, a: &Obj) {
        let at = "authorship";
        self.text(at, a, "author", SHORT);
        self.text(at, a, "license", 64);
        self.text(at, a, "source", 2000);
        for key in ["created", "updated"] {
            if let Some(s) = self.text(at, a, key, 64)
                && !s.is_empty()
                && !date_time_ok(s)
            {
                self.bad(join(at, key), "has to be a date and time such as 2026-11-18T20:15:00Z");
            }
        }
        if let Some(t) = self.object(at, a, "tool") {
            self.text("authorship.tool", t, "name", SHORT);
            self.text("authorship.tool", t, "version", 64);
        }
    }

    /// The details, and a translation's (which holds the same text fields).
    fn metadata(&mut self, at: &str, m: &Obj) {
        for key in ["title", "originalTitle", "sortTitle", "edition", "tagline", "contentRating", "collection"] {
            self.text(at, m, key, SHORT);
        }
        self.text(at, m, "overview", LONG);
        self.whole(at, m, "year", 1800, 3000);
        if let Some(s) = self.text(at, m, "releaseDate", 10)
            && !s.is_empty()
            && !date_ok(s)
        {
            self.bad(join(at, "releaseDate"), "has to be a date such as 2023-05-19");
        }
        self.one_of(at, m, "episodeKind", &["canon", "filler", "mixed", "recap"]);
        for key in ["genres", "tags", "countries"] {
            self.strings(at, m, key, 64);
        }
        self.strings(at, m, "studios", SHORT);
        self.strings(at, m, "trivia", 2000);
        for (i, v) in self.array(at, m, "languages", 50).iter().enumerate() {
            if v.as_str().and_then(lang::canonical).is_none() {
                self.bad(format!("{at}.languages[{i}]"), "is not a language code");
            }
        }
        if let Some(ids) = self.object(at, m, "externalIds") {
            if ids.len() > 50 {
                self.bad(join(at, "externalIds"), "more than 50 ids");
            }
            for k in ids.keys().take(50) {
                if !id_ok(k) {
                    self.bad(join(at, "externalIds"), format!("{k:?} isn't a plain name"));
                }
                self.text(&join(at, "externalIds"), ids, k, 128);
            }
        }
    }

    fn playback(&mut self, p: &Obj) {
        let at = "playback";
        self.time(at, p, "startAt");
        self.tag(at, p, "audioLanguage");
        self.tag(at, p, "subtitleLanguage");
        self.one_of(at, p, "subtitleMode", &["off", "forced", "always"]);
        self.number(at, p, "volumeDb", -30.0, 30.0);
        if let Some(s) = self.text(at, p, "aspectRatio", 16)
            && !s.is_empty()
            && !aspect_ok(s)
        {
            self.bad("playback.aspectRatio", "has to be written as 16:9 or 2.39:1");
        }
    }

    fn lyrics(&mut self, at: &str, l: &Obj) {
        self.tag(at, l, "language");
        self.text(at, l, "plain", LONG * 5);
        self.flag(at, l, "instrumental");
        let mut last = -1.0;
        for (at, line) in self.objects(at, l, "lines", 5000) {
            self.range(&at, line, false);
            if let Some(s) = get(line, "start").and_then(time::seconds) {
                if s < last {
                    self.bad(join(&at, "start"), "lines have to be in time order");
                }
                last = s;
            }
            self.text(&at, line, "text", 1000);
            self.text(&at, line, "singer", SHORT);
            for (at, word) in self.objects(&at, line, "words", 200) {
                self.time(&at, word, "start");
                self.time(&at, word, "end");
                self.text(&at, word, "text", SHORT);
            }
        }
    }

    fn audio(&mut self, a: &Obj) {
        let at = "audio";
        for key in ["artists", "composers", "lyricists"] {
            self.strings(at, a, key, SHORT);
        }
        self.strings(at, a, "moods", 64);
        for key in ["album", "albumArtist", "label", "barcode"] {
            self.text(at, a, key, SHORT);
        }
        self.text(at, a, "biography", LONG);
        self.flag(at, a, "explicit");
        self.flag(at, a, "compilation");
        if let Some(s) = self.text(at, a, "isrc", 32)
            && !s.is_empty()
            && !isrc_ok(s)
        {
            self.bad("audio.isrc", "has to be an ISRC such as GB-AAA-26-00001");
        }
        if let Some(s) = self.text(at, a, "key", 16)
            && !s.is_empty()
            && !key_ok(s)
        {
            self.bad("audio.key", "has to be a key such as A minor or F#m");
        }
        for key in ["track", "trackTotal", "disc", "discTotal"] {
            self.whole(at, a, key, 0, 9999);
        }
        if self.number(at, a, "bpm", 0.0, 1000.0) == Some(0.0) {
            self.bad("audio.bpm", "has to be more than 0");
        }
        let start = self.time(at, a, "trimStart");
        let end = self.time(at, a, "trimEnd");
        self.time(at, a, "fadeIn");
        self.time(at, a, "fadeOut");
        if let (Some(s), Some(e)) = (start, end)
            && e <= s
        {
            self.bad("audio.trimEnd", "has to come after the trim's start");
        }
        if let Some(g) = self.object(at, a, "loudness") {
            self.number("audio.loudness", g, "trackGain", -60.0, 60.0);
            self.number("audio.loudness", g, "albumGain", -60.0, 60.0);
            self.number("audio.loudness", g, "trackPeak", 0.0, 10.0);
            self.number("audio.loudness", g, "albumPeak", 0.0, 10.0);
        }
        if let Some(l) = self.object(at, a, "lyrics") {
            self.lyrics("audio.lyrics", l);
        }
    }

    fn translations(&mut self, all: &Obj, ids: &[(&str, BTreeSet<String>)]) {
        if all.len() > 200 {
            self.bad("translations", "more than 200 languages");
            return;
        }
        let mut seen: BTreeMap<String, &str> = BTreeMap::new();
        for (tag, v) in all {
            let at = format!("translations.{tag}");
            let Some(code) = lang::canonical(tag) else {
                self.bad(at, format!("{tag:?} is not a language code"));
                continue;
            };
            if let Some(other) = seen.insert(code, tag) {
                self.bad(at.clone(), format!("the same language as {other}"));
            }
            if v.is_null() {
                continue;
            }
            let Some(tr) = v.as_object() else {
                self.bad(at, "has to be an object");
                continue;
            };
            for (kind, known) in ids {
                let Some(parts) = self.object(&at, tr, kind) else { continue };
                for (id, p) in parts {
                    let at = format!("{at}.{kind}.{id}");
                    if !known.contains(id) {
                        self.bad(at.clone(), format!("names a {} that isn't in the file", &kind[..kind.len() - 1]));
                    }
                    let Some(p) = p.as_object() else {
                        self.bad(at, "has to be an object");
                        continue;
                    };
                    self.text(&at, p, "label", SHORT);
                    self.text(&at, p, "title", SHORT);
                    self.text(&at, p, "note", 2000);
                    self.text(&at, p, "description", 2000);
                }
            }
            if let Some(m) = self.object(&at, tr, "metadata") {
                self.metadata(&format!("{at}.metadata"), m);
            }
            self.text(&at, tr, "notes", LONG);
            if let Some(l) = self.object(&at, tr, "lyrics") {
                self.lyrics(&format!("{at}.lyrics"), l);
            }
        }
    }
}

/// Everything wrong with a file.
pub(crate) fn check(x: &Info) -> Result<(), Error> {
    let mut c = Checker { files: &x.files, problems: Vec::new() };
    let m = &x.manifest;
    let format = m.get("format").and_then(Value::as_str).unwrap_or("");
    let scopes: &[&str] = match format {
        "wittyinfo" => &["item", "season", "show"],
        "wittyaudio" => &["song", "album", "artist"],
        _ => {
            c.bad("format", "has to be \"wittyinfo\" (or \"wittyaudio\" for music)");
            &[]
        }
    };
    if get(m, "version").and_then(Value::as_u64).unwrap_or(0) == 0 {
        c.bad("version", "has to be a whole number, 1 or more");
    }
    if !scopes.is_empty() && get(m, "scope").is_some_and(|v| !v.is_string()) {
        c.bad("scope", "has to be text");
    } else if !scopes.is_empty() && !scopes.contains(&x.scope()) {
        c.bad("scope", format!("{:?} is not one of {}", x.scope(), scopes.join(", ")));
    }
    c.whole("", m, "season", 0, 9999);
    if x.scope() == "season" && get(m, "season").is_none() {
        c.bad("season", "a season file says which season it is for");
    }
    if !x.single() {
        for (key, words) in [("scenes", "scenes belong"), ("filters", "content filters belong")] {
            if m.get(key).and_then(Value::as_array).is_some_and(|a| !a.is_empty()) {
                c.bad(key, format!("{words} to one video, not to a {}", x.scope()));
            }
        }
        if get(m, "identity").is_some() {
            c.bad("identity", "only a file for one video says which video it is");
        }
    }
    if let Some(o) = c.object("", m, "identity") {
        c.identity(o);
    }
    if let Some(o) = c.object("", m, "authorship") {
        c.authorship(o);
    }

    let mut seen = BTreeSet::new();
    let mut segment_ids = BTreeSet::new();
    for (at, s) in c.objects("", m, "segments", MAX_SEGMENTS) {
        segment_ids.extend(c.id(&at, s, &mut seen));
        c.required_one_of(&at, s, "type", &SEGMENT_TYPES);
        c.one_of(&at, s, "action", &["button", "auto", "mark"]);
        c.range(&at, s, false);
        c.text(&at, s, "label", SHORT);
        c.text(&at, s, "note", 2000);
    }
    for (i, v) in c.array("", m, "absent", 100).iter().enumerate() {
        if !v.as_str().is_some_and(|s| SEGMENT_TYPES.contains(&s)) {
            c.bad(format!("absent[{i}]"), format!("{v} is not one of {}", SEGMENT_TYPES.join(", ")));
        }
    }
    let mut scene_ids = BTreeSet::new();
    for (at, s) in c.objects("", m, "scenes", MAX_SCENES) {
        scene_ids.extend(c.id(&at, s, &mut seen));
        if get(s, "start").is_none() {
            c.bad(join(&at, "start"), "has to say where it starts");
        }
        c.time(&at, s, "start");
        c.time(&at, s, "thumbnailAt");
        if get(s, "title").is_none() {
            c.bad(join(&at, "title"), "has to be there");
        }
        c.text(&at, s, "title", SHORT);
        c.text(&at, s, "description", 2000);
        if let Some(name) = c.text(&at, s, "image", 500)
            && !name.is_empty()
        {
            c.member(&join(&at, "image"), name, "images");
        }
    }
    let mut filter_ids = BTreeSet::new();
    for (at, f) in c.objects("", m, "filters", MAX_FILTERS) {
        filter_ids.extend(c.id(&at, f, &mut seen));
        c.required_one_of(
            &at,
            f,
            "category",
            &["violence", "language", "nudity", "sex", "drugs", "frightening", "flashing", "discrimination", "other"],
        );
        c.whole(&at, f, "severity", 0, 3);
        c.one_of(&at, f, "action", &["skip", "mute", "warn"]);
        c.range(&at, f, true);
        c.text(&at, f, "label", SHORT);
    }
    if let Some(o) = c.object("", m, "metadata") {
        c.metadata("metadata", o);
    }
    if let Some(art) = c.object("", m, "artwork") {
        for (role, v) in art {
            let at = format!("artwork.{role}");
            if !ROLES.contains(&role.as_str()) {
                c.bad(at.clone(), format!("is not one of {}", ROLES.join(", ")));
            }
            let names: Vec<&Value> = match v {
                Value::Array(a) => a.iter().collect(),
                other => vec![other],
            };
            if names.is_empty() {
                c.bad(at.clone(), "names no picture");
            }
            if names.len() > MAX_PICTURES {
                c.bad(at, format!("has {} pictures; {MAX_PICTURES} at most", names.len()));
                continue;
            }
            let mut once = BTreeSet::new();
            for (i, name) in names.iter().enumerate() {
                let at = if names.len() > 1 { format!("{at}[{i}]") } else { at.clone() };
                match name.as_str() {
                    Some(name) => {
                        if !once.insert(name) {
                            c.bad(at.clone(), format!("names {name:?} twice"));
                        }
                        c.member(&at, name, "images");
                    }
                    None => c.bad(at, "a picture is a name in the archive, or a list of them"),
                }
            }
        }
    }
    if let Some(o) = c.object("", m, "playback") {
        c.playback(o);
    }
    for (at, s) in c.objects("", m, "subtitles", 100) {
        match c.text(&at, s, "file", 500) {
            Some(name) => c.member(&join(&at, "file"), name, "subtitles"),
            None => c.bad(join(&at, "file"), "has to name a subtitle file"),
        }
        c.tag(&at, s, "language");
        c.text(&at, s, "title", SHORT);
        c.flag(&at, s, "forced");
        c.flag(&at, s, "sdh");
    }
    c.text("", m, "notes", LONG);
    c.tag("", m, "language");
    if let Some(all) = c.object("", m, "translations") {
        c.translations(all, &[("segments", segment_ids), ("scenes", scene_ids), ("filters", filter_ids)]);
    }
    if let Some(a) = c.object("", m, "audio") {
        if x.is_audio() {
            c.audio(a);
        } else {
            c.bad("audio", "music details belong in a .wittyaudio");
        }
    }
    if c.object("", m, "extensions").is_some_and(|e| e.len() > 100) {
        c.bad("extensions", "more than 100 extensions");
    }
    if c.problems.is_empty() { Ok(()) } else { Err(Error { problems: c.problems }) }
}
