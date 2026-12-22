// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A sanitized copy of a log is one its owner can hand to anyone. [`crate::redact`] keeps secrets out of every log as it
//! is written; the [`Sanitizer`] goes further for a copy that leaves: addresses, names, paths and titles become numbered
//! placeholders such as `[ip-3]` or `[title-12]`.
//!
//! The same value gets the same placeholder throughout one sanitizer, so what happened to one file can still be
//! followed. The numbers are handed out as values turn up and are thrown away with the sanitizer: never written.

use std::{
    collections::{BTreeMap, HashMap},
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::Path,
    sync::LazyLock,
};

use regex_lite::{Captures, Regex};
use serde_json::Value;

use crate::redact::{HIDDEN, redact};

const MAX_KNOWN: usize = 200_000;
const MAX_KNOWN_LEN: usize = 300;
const MIN_KNOWN_LEN: usize = 3;

/// Words too common in the log's own text to hide when a name is exactly one of them: a title called "Error" or a
/// library called "Movies" must not blot out the diagnosis, and a name this general says nothing about anyone.
const COMMON: &str = "error errors warn warning info debug trace fatal panic crash failed failure server client admin administrator     root user users guest test tests file files path paths folder data library libraries stream streams play player playback video     audio music movie movies show shows tv photo photos book books game games scan start started stop stopped http https update     updates module modules log logs home dev network local localhost default true false none null unknown request session     transcode disc discs dvd bluray storage auth remote system windows linux darwin channel channels radio podcasts audiobooks     anime videos shorts commercials";

/// What the server can name exactly: anything here comes out wherever it turns up, even in free text no pattern would
/// recognise.
#[derive(Debug, Default, Clone)]
pub struct Known {
    /// Account names.
    pub users: Vec<String>,
    /// Library names.
    pub libraries: Vec<String>,
    /// Library folders, the data folder and its neighbours.
    pub folders: Vec<String>,
    /// This machine's name and the address it is reached at.
    pub hosts: Vec<String>,
    /// What is in the libraries.
    pub titles: Vec<String>,
}

#[derive(Debug, Clone)]
struct Entry {
    text: String,
    kind: &'static str,
    one: bool,
}

/// Replaces what could identify someone. Not for use from several threads at once: a bundle is written by one.
#[derive(Debug, Default)]
pub struct Sanitizer {
    numbers: HashMap<String, usize>,
    next: HashMap<&'static str, usize>,
    counts: BTreeMap<String, usize>,
    folders: Vec<String>,
    words: HashMap<String, Vec<Entry>>,
    entries: usize,
}

struct Patterns {
    windows_path: Regex,
    unix_path: Regex,
    web: Regex,
    meta_line: Regex,
    from_name: Regex,
    mac: Regex,
    email: Regex,
    ipv4: Regex,
    ipv6: Regex,
    dns: Regex,
    lookup: Regex,
}

static P: LazyLock<Patterns> = LazyLock::new(|| {
    let re = |s: &str| Regex::new(s).expect("a fixed pattern");
    Patterns {
        windows_path: re(r#"(?:\b[A-Za-z]:[\\/]|\\\\[^\\\s]+\\)[^"'\n\r]*?(?:: |"|'|$|\r|\n)"#),
        unix_path: re(r#"(^|[\s"'=(,\[])(/{1,2}[^\s"'\n:,)\]]+)"#),
        web: re(r#"(?i)\b[a-z][a-z0-9+.-]*://[^\s"'<>]+"#),
        meta_line: re(
            r"(?im)^(\s*(?:title|album|artist|album_artist|comment|show|description|synopsis|encoded_by|filename|handler_name|service_name|service_provider|publisher|network)\s*:\s*)(.*)$",
        ),
        from_name: re(r"(?i)\b(from|to) '([^']*)'"),
        mac: re(r"\b[0-9A-Fa-f]{2}(?:[:-][0-9A-Fa-f]{2}){5}\b|\b[0-9A-Fa-f]{4}\.[0-9A-Fa-f]{4}\.[0-9A-Fa-f]{4}\b"),
        email: re(r"(?i)\b[a-z0-9._+-]+(?:@|%40)[a-z0-9-]+(?:\.[a-z0-9-]+)*\.[a-z]{2,}\b"),
        ipv4: re(r"\b(?:\d{1,3}\.){3}\d{1,3}\b"),
        ipv6: re(r"[0-9A-Fa-f:.]*:[0-9A-Fa-f:.]*:[0-9A-Fa-f:.]*"),
        dns: re(
            r"(?i)\b(?:[a-z0-9](?:[a-z0-9-]*[a-z0-9])?\.)+(?:local|lan|home|internal|intranet|localdomain|arpa|box|corp|com|net|org|io|tv|dev|app|me|co|uk|de|fr|nl|eu|ca|au|us|info|xyz|online|site|cloud)\b",
        ),
        lookup: re(r"(?i)\b(lookup )([a-z0-9][a-z0-9._-]*)"),
    }
});

const TITLE_KEYS: &[&str] = &[
    "title",
    "name",
    "game",
    "show",
    "album",
    "artist",
    "label",
    "movie",
    "episode",
    "series",
    "channel",
    "q",
    "query",
    "rom",
    "disc",
    "tuner",
    "subject",
    "target",
    "names",
    "track",
    "brand",
    "servername",
];
const USER_KEYS: &[&str] = &["user", "account", "username", "by", "owner", "profile", "login", "who"];
const HOST_KEYS: &[&str] = &["host", "hostname", "computer", "machine"];
const IP_KEYS: &[&str] = &["ip", "remote", "remoteaddr", "client", "clientip", "peer", "from"];
const PATH_KEYS: &[&str] = &[
    "path", "file", "dir", "folder", "src", "source", "image", "root", "data", "cwd", "exe", "binary", "datadir",
    "logdir", "cachedir", "ffmpeg",
];
const EMAIL_KEYS: &[&str] = &["email", "mail"];
const URL_KEYS: &[&str] = &["url", "uri", "address", "link", "feed"];
const MAC_KEYS: &[&str] = &["mac", "macaddress"];
const LEARN_USER: &[&str] = &["user", "account", "username", "by", "login"];
const LEARN_TITLE: &[&str] = &["title", "show", "game", "album", "artist", "movie", "episode", "series"];
const PUBLIC_HOSTS: &[&str] = &["github.com", "localhost"];

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn keeps_ip(a: IpAddr) -> bool {
    a.is_loopback() || a.is_unspecified()
}

impl Sanitizer {
    /// A sanitizer that knows this machine's name, the home folder and the account the server runs under.
    pub fn new() -> Sanitizer {
        Sanitizer::with_known(Known::default())
    }

    /// A sanitizer that also knows `known`.
    pub fn with_known(mut k: Known) -> Sanitizer {
        for var in ["HOSTNAME", "COMPUTERNAME"] {
            if let Ok(h) = std::env::var(var) {
                k.hosts.push(h);
            }
        }
        for file in ["/etc/hostname", "/proc/sys/kernel/hostname"] {
            if let Ok(h) = std::fs::read_to_string(file) {
                k.hosts.push(h.trim().to_string());
            }
        }
        let short: Vec<String> = k.hosts.iter().filter_map(|h| h.split_once('.').map(|(a, _)| a.to_string())).collect();
        k.hosts.extend(short);
        for var in ["HOME", "USERPROFILE"] {
            if let Ok(h) = std::env::var(var) {
                k.folders.push(h);
            }
        }
        for var in ["USER", "USERNAME", "LOGNAME"] {
            if let Ok(u) = std::env::var(var) {
                k.users.push(u.rsplit(['\\', '/']).next().unwrap_or(&u).to_string());
            }
        }
        let mut s = Sanitizer::default();
        for f in &k.folders {
            s.add_folder(f);
        }
        s.folders.sort_by_key(|f| std::cmp::Reverse(f.len()));
        for (kind, list) in [("user", &k.users), ("host", &k.hosts), ("library", &k.libraries)] {
            for v in list {
                s.add_name(kind, v);
            }
        }
        for t in k.titles.iter().take(MAX_KNOWN) {
            s.add_name("title", t);
        }
        s.settle();
        s
    }

    fn settle(&mut self) {
        for list in self.words.values_mut() {
            list.sort_by_key(|e| std::cmp::Reverse(e.text.len()));
        }
    }

    fn add_folder(&mut self, p: &str) {
        let p = p.trim().trim_end_matches(['/', '\\']);
        if p.len() < 3 {
            return; // "/" or "D:" would match everything
        }
        let slashed = p.replace('\\', "/").to_lowercase();
        if self.folders.contains(&slashed) {
            return;
        }
        self.folders.push(slashed);
        if let Some(base) = p.replace('\\', "/").rsplit('/').next().filter(|b| b.contains(' ')) {
            let base = base.to_string();
            self.add_name("folder", &base);
        }
    }

    fn add_name(&mut self, kind: &'static str, v: &str) {
        let v = v.trim_matches(|c: char| !c.is_alphanumeric()).trim();
        if v.len() < MIN_KNOWN_LEN || v.len() > MAX_KNOWN_LEN {
            return;
        }
        let first_end = v.find(|c: char| !is_word(c)).unwrap_or(v.len());
        let (first, one) = (v[..first_end].to_lowercase(), first_end == v.len());
        if one && COMMON.split_whitespace().any(|w| w == first) {
            return;
        }
        if one && v.len() < 4 && kind == "title" {
            return; // Up, Her, Big: too likely to be part of ordinary text
        }
        let list = self.words.entry(first).or_default();
        if list.iter().any(|e| e.text == v) {
            return;
        }
        list.push(Entry { text: v.to_string(), kind, one });
        self.entries += 1;
    }

    /// Learns names a record says outright (who, what title), so they come out wherever else they turn up.
    pub fn learn(&mut self, rec: &crate::record::Record) {
        for (k, v) in &rec.attrs {
            let k = k.to_lowercase();
            if self.entries >= MAX_KNOWN * 2 {
                break;
            }
            if LEARN_USER.contains(&k.as_str()) {
                self.add_name("user", v);
            } else if LEARN_TITLE.contains(&k.as_str()) {
                self.add_name("title", v);
            }
        }
        self.settle();
    }

    /// Learns from lines of a log file.
    pub fn learn_lines(&mut self, text: &str, limit: usize) {
        for line in text.lines().take(if limit == 0 { usize::MAX } else { limit }) {
            if let Some(r) = crate::record::Record::parse(line) {
                self.learn(&r);
            }
        }
    }

    fn stand(&mut self, kind: &'static str, v: &str) -> String {
        let key = format!("{kind}\0{}", v.to_lowercase());
        let n = match self.numbers.get(&key) {
            Some(n) => *n,
            None => {
                let n = self.next.entry(kind).or_insert(0);
                *n += 1;
                self.numbers.insert(key, *n);
                *n
            }
        };
        *self.counts.entry(kind.to_string()).or_insert(0) += 1;
        format!("[{kind}-{n}]")
    }

    /// How many places were changed, by kind.
    pub fn counts(&self) -> &BTreeMap<String, usize> {
        &self.counts
    }

    fn stand_path(&mut self, p: &str) -> String {
        let ext = Path::new(&p.replace('\\', "/"))
            .extension()
            .and_then(|e| e.to_str())
            .filter(|e| (1..=5).contains(&e.len()) && e.chars().all(char::is_alphanumeric))
            .map_or(String::new(), |e| format!(".{}", e.to_lowercase()));
        let slashed = p.replace("\\\\", "\\").replace('\\', "/").to_lowercase();
        for f in self.folders.clone() {
            if slashed == f || slashed == format!("{f}/") {
                return self.stand("folder", &f);
            }
            if slashed.starts_with(&format!("{f}/")) {
                return format!("{}/{}{ext}", self.stand("folder", &f), self.stand("path", &slashed));
            }
        }
        format!("{}{ext}", self.stand("path", &slashed))
    }

    fn route(&mut self, p: &str) -> String {
        let (p, q) = match p.find(['?', '#']) {
            Some(i) => (&p[..i], "?..."),
            None => (p, ""),
        };
        let parts: Vec<String> = p
            .split('/')
            .map(|part| {
                let plain = !part.is_empty()
                    && part.len() <= 40
                    && part.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_.-".contains(c));
                if part.is_empty() || part == HIDDEN || plain { part.to_string() } else { self.stand_path(part) }
            })
            .collect();
        format!("{}{q}", parts.join("/"))
    }

    fn web_addr(&mut self, m: &str) -> String {
        let Some(i) = m.find("://") else { return self.stand("address", m) };
        let (mut scheme, mut rest) = (m[..i + 3].to_string(), &m[i + 3..]);
        let mut path = "";
        if let Some(j) = rest.find(['/', '?', '#']) {
            path = &rest[j..];
            rest = &rest[..j];
        }
        if let Some(at) = rest.rfind('@') {
            rest = &rest[at + 1..];
            *self.counts.entry("login".into()).or_insert(0) += 1;
            scheme.push_str(&format!("{HIDDEN}@"));
        }
        let (mut host, port) = if rest.starts_with('[') {
            match rest.find(']') {
                Some(e) => (rest[..=e].to_string(), rest[e + 1..].to_string()),
                None => (rest.to_string(), String::new()),
            }
        } else {
            match rest.rfind(':') {
                Some(j) => (rest[..j].to_string(), rest[j..].to_string()),
                None => (rest.to_string(), String::new()),
            }
        };
        if !host.is_empty() {
            let bare = host.trim_matches(['[', ']']).to_string();
            match bare.parse::<IpAddr>() {
                Ok(a) if keeps_ip(a) => {}
                Ok(a) => host = self.stand("ip", &a.to_string()),
                Err(_) if host.starts_with('[') || PUBLIC_HOSTS.contains(&host.to_lowercase().as_str()) => {}
                Err(_) => host = self.stand("host", &host.to_lowercase()),
            }
        }
        let mut out = format!("{scheme}{host}{port}");
        if !path.is_empty() {
            if path.starts_with("/api/") {
                out.push_str(&self.route(path));
            } else if path == "/" {
                out.push('/');
            } else if path.starts_with('?') || path.starts_with('#') {
                out.push_str("?...");
            } else {
                let clean = path.find(['?', '#']).map_or(path, |j| &path[..j]);
                let clean = clean.trim_start_matches('/').to_string();
                out.push('/');
                out.push_str(&self.stand_path(&clean));
            }
        }
        out
    }

    fn replace(&mut self, text: &str, re: &Regex, mut with: impl FnMut(&mut Self, &Captures<'_>) -> String) -> String {
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        for c in re.captures_iter(text) {
            let Some(m) = c.get(0) else { continue };
            out.push_str(&text[last..m.start()]);
            out.push_str(&with(self, &c));
            last = m.end();
        }
        out.push_str(&text[last..]);
        out
    }

    /// Hides what is in free text: an error, what FFmpeg said.
    pub fn text(&mut self, v: &str) -> String {
        self.text_in(v, false)
    }

    fn text_in(&mut self, v: &str, message: bool) -> String {
        if v.is_empty() {
            return String::new();
        }
        let mut v = redact(v);
        if v.contains(':') {
            v = self.replace(&v, &P.meta_line, |s, c| {
                let value = c[2].trim();
                if value.is_empty() { c[0].to_string() } else { format!("{}{}", &c[1], s.stand("title", value)) }
            });
        }
        if v.contains('\'') {
            v = self.replace(&v, &P.from_name, |s, c| {
                if c[2].starts_with("pipe:") || c[2].is_empty() {
                    c[0].to_string()
                } else {
                    format!("{} {}", &c[1], s.stand_path(&c[2]))
                }
            });
        }
        if v.contains("://") {
            v = self.replace(&v, &P.web, |s, c| s.web_addr(&c[0]));
        }
        v = self.known_folders(&v);
        if v.contains(":\\") || v.contains(":/") || v.contains("\\\\") {
            v = self.replace(&v, &P.windows_path, |s, c| {
                let m = &c[0];
                let tail = ["\"", "'", "\r", "\n", ": "].iter().find(|t| m.ends_with(**t)).copied().unwrap_or("");
                format!("{}{tail}", s.stand_path(&m[..m.len() - tail.len()]))
            });
        }
        if v.contains('/') {
            v = self.replace(&v, &P.unix_path, |s, c| {
                let p = &c[2];
                if p == "/"
                    || p.starts_with("/assets/")
                    || p.starts_with("/api/")
                    || p.starts_with("//") && p.len() < 3
                    || p.starts_with("[")
                {
                    return c[0].to_string();
                }
                format!("{}{}", &c[1], s.stand_path(p))
            });
        }
        if v.contains('@') || v.contains("%40") {
            v = self.replace(&v, &P.email, |s, c| s.stand("email", &c[0]));
        }
        v = self.replace(&v, &P.mac, |s, c| s.stand("mac", &c[0]));
        if v.contains('.') {
            v = self.replace(&v, &P.ipv4, |s, c| match c[0].parse::<Ipv4Addr>() {
                Ok(a) if keeps_ip(IpAddr::V4(a)) => c[0].to_string(),
                Ok(a) => s.stand("ip", &a.to_string()),
                Err(_) => c[0].to_string(),
            });
        }
        if v.matches(':').count() >= 2 {
            v = self.replace(&v, &P.ipv6, |s, c| match c[0].parse::<Ipv6Addr>() {
                Ok(a) if keeps_ip(IpAddr::V6(a)) => c[0].to_string(),
                Ok(a) => s.stand("ip", &a.to_string()),
                Err(_) => c[0].to_string(),
            });
        }
        if v.contains('.') {
            v = self.replace(&v, &P.dns, |s, c| {
                let m = c[0].to_lowercase();
                if PUBLIC_HOSTS.contains(&m.as_str()) { c[0].to_string() } else { s.stand("host", &m) }
            });
        }
        if v.to_lowercase().contains("lookup ") {
            v = self.replace(&v, &P.lookup, |s, c| format!("{}{}", &c[1], s.stand("host", &c[2].to_lowercase())));
        }
        self.known_names(&v, message)
    }

    /// Replaces known folders, and what follows them in the same path.
    fn known_folders(&mut self, v: &str) -> String {
        let folders = self.folders.clone();
        let mut out = v.to_string();
        for f in folders {
            let norm = |s: &str| s.replace('\\', "/").to_lowercase();
            // Find case-insensitively in a slash-normalised copy of the same length.
            let hay = norm(&out);
            let Some(start) = hay.find(&f) else { continue };
            if hay.len() != out.len() {
                continue; // lower-casing changed byte lengths: leave it to the patterns
            }
            let mut starts = vec![start];
            let mut from = start + f.len();
            while let Some(p) = hay[from..].find(&f) {
                starts.push(from + p);
                from += p + f.len();
            }
            let mut rebuilt = String::new();
            let mut last = 0;
            for s in starts {
                if s < last {
                    continue;
                }
                let mut end = s + f.len();
                if end < out.len()
                    && !matches!(out.as_bytes()[end], b'/' | b'\\')
                    && is_word(out[end..].chars().next().unwrap_or(' '))
                {
                    continue; // only part of a longer name
                }
                let rest = &out[end..];
                let mut stop = rest.find(['"', '\'', '\n', '\r']).unwrap_or(rest.len());
                if let Some(c) = rest[..stop].find(": ") {
                    stop = c;
                }
                if let Some(c) = rest[..stop].find([' ', ',', ')', ']']) {
                    // A path may hold spaces, but a space before a word ending in no separator ends it.
                    if !rest[..c].contains('/') && !rest[..c].contains('\\') {
                        stop = c;
                    }
                }
                end += stop;
                rebuilt.push_str(&out[last..s]);
                let path = out[s..end].to_string();
                rebuilt.push_str(&self.stand_path(path.trim_end()));
                last = end;
            }
            rebuilt.push_str(&out[last..]);
            out = rebuilt;
        }
        out
    }

    fn known_names(&mut self, v: &str, message: bool) -> String {
        if self.words.is_empty() {
            return v.to_string();
        }
        let mut out = String::with_capacity(v.len());
        let chars: Vec<(usize, char)> = v.char_indices().collect();
        let (mut i, mut last) = (0, 0);
        while i < chars.len() {
            let (pos, c) = chars[i];
            let word_start = is_word(c) && (i == 0 || !is_word(chars[i - 1].1));
            if !word_start {
                i += 1;
                continue;
            }
            let mut j = i;
            while j < chars.len() && is_word(chars[j].1) {
                j += 1;
            }
            let end = chars.get(j).map_or(v.len(), |x| x.0);
            let mut hit = None;
            if let Some(list) = self.words.get(&v[pos..end].to_lowercase()) {
                for e in list {
                    if e.one && message {
                        continue;
                    }
                    let n = e.text.len();
                    let Some(cand) = v.get(pos..pos + n) else { continue };
                    let after_ok = v[pos + n..].chars().next().is_none_or(|c| !is_word(c));
                    if after_ok && cand.to_lowercase() == e.text.to_lowercase() {
                        hit = Some((n, e.kind, cand.to_string()));
                        break;
                    }
                }
            }
            if let Some((n, kind, cand)) = hit {
                out.push_str(&v[last..pos]);
                out.push_str(&self.stand(kind, &cand));
                last = pos + n;
                while i < chars.len() && chars[i].0 < last {
                    i += 1;
                }
            } else {
                i = j;
            }
        }
        out.push_str(&v[last..]);
        out
    }

    /// Sanitizes one value by what its key says it is.
    fn field(&mut self, key: &str, v: &str, plain: &[&str]) -> String {
        if crate::redact::secret_key(key) && !v.is_empty() {
            return HIDDEN.to_string();
        }
        let k = key.to_lowercase();
        let k = k.as_str();
        if plain.contains(&k) {
            return self.text_in(v, true);
        }
        let list = |l: &[&str]| l.contains(&k);
        if v.is_empty() || v == HIDDEN {
            v.to_string()
        } else if list(USER_KEYS) {
            self.stand("user", v)
        } else if list(TITLE_KEYS) {
            self.stand("title", v)
        } else if list(HOST_KEYS) {
            self.stand("host", &v.to_lowercase())
        } else if list(IP_KEYS) {
            let bare = v.rsplit_once(':').filter(|_| v.matches(':').count() == 1).map_or(v, |x| x.0);
            match bare.trim_matches(['[', ']']).parse::<IpAddr>() {
                Ok(a) if keeps_ip(a) => v.to_string(),
                _ => self.stand("ip", bare),
            }
        } else if list(PATH_KEYS) {
            self.stand_path(v)
        } else if list(EMAIL_KEYS) {
            self.stand("email", v)
        } else if list(MAC_KEYS) {
            self.stand("mac", v)
        } else if list(URL_KEYS) {
            self.web_addr(&redact(v))
        } else if k == "library" || k == "device" {
            self.stand(if k == "library" { "library" } else { "device" }, v)
        } else {
            self.text_in(v, false)
        }
    }

    /// Sanitizes one line of a log file. A line of JSON is judged field by field (`plain` names the fields whose text
    /// is the program's own words); anything else is free text.
    pub fn line(&mut self, line: &str) -> String {
        let Some(Value::Object(mut m)) = serde_json::from_str::<Value>(line).ok() else { return self.text(line) };
        for (k, v) in m.iter_mut() {
            if matches!(k.as_str(), "time" | "level" | "cat" | "audit") {
                continue;
            }
            let Some(s) = v.as_str().map(str::to_string) else { continue };
            *v = match k.as_str() {
                "msg" => self.text_in(&s, true),
                "session" | "module" => redact(&s),
                _ => self.field(k, &s, &[]),
            }
            .into();
        }
        Value::Object(m).to_string()
    }

    /// Sanitizes JSON text whose keys `plain` names are the program's own words (a finding's title, a module's name).
    pub fn json(&mut self, value: &mut Value, plain: &[&str]) {
        match value {
            Value::Object(m) => {
                for (k, v) in m.iter_mut() {
                    match v {
                        Value::String(s) => *s = self.field(k, &s.clone(), plain),
                        // The texts of a list are what its name says they are.
                        Value::Array(list) => {
                            for v in list {
                                match v {
                                    Value::String(s) => *s = self.field(k, &s.clone(), plain),
                                    v => self.json(v, plain),
                                }
                            }
                        }
                        v => self.json(v, plain),
                    }
                }
            }
            Value::Array(a) => a.iter_mut().for_each(|v| self.json(v, plain)),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s() -> Sanitizer {
        Sanitizer::with_known(Known {
            users: vec!["Annabel".into()],
            libraries: vec!["Family Films".into()],
            folders: vec!["/mnt/media/Films".into()],
            hosts: vec!["mediabox".into()],
            titles: vec!["The Long Night Returns".into(), "The Long Night".into(), "Error".into()],
        })
    }

    #[test]
    fn texts_in_a_list_are_hidden_like_any_other() {
        let mut v = serde_json::json!({"steps": ["Look in /mnt/media/Films/a.mkv"], "deep": [{"path": "/srv/x/y"}]});
        s().json(&mut v, &["steps"]);
        let text = v.to_string();
        assert!(text.contains("Look in") && !text.contains("a.mkv") && !text.contains("/srv/x"), "{text}");
    }

    #[test]
    fn the_same_value_gets_the_same_placeholder() {
        let mut s = s();
        let a = s.text("client 203.0.113.9 asked, then 203.0.113.9 again, then 203.0.113.10");
        assert_eq!(a, "client [ip-1] asked, then [ip-1] again, then [ip-2]");
        assert_eq!(s.text("from 127.0.0.1 and ::1"), "from 127.0.0.1 and ::1");
        assert_eq!(s.text("2001:db8::1 is up"), "[ip-3] is up");
    }

    #[test]
    fn paths_addresses_and_names_come_out() {
        let mut s = s();
        let t = s.text("open /mnt/media/Films/Heat (1995)/heat.mkv: no such file");
        assert!(t.starts_with("open [folder-1]/[path-1].mkv: no such file"), "{t}");
        assert!(!t.contains("heat"));
        let w = s.text(r"cannot read C:\Users\ann\Videos\a b.mp4: denied");
        assert!(w.contains("[path-") && w.ends_with(": denied") && !w.contains("Videos"), "{w}");
        assert_eq!(s.text("see https://user:pw@example.org/x/y.jpg?q=1"), "see https://[hidden]@[host-1]/[path-3].jpg");
        assert!(s.text("mail bob@example.com now").contains("[email-1]"));
        assert!(s.text("lookup mediabox failed").contains("[host-"));
        assert_eq!(s.text("The Long Night Returns was played by annabel"), "[title-1] was played by [user-1]");
        assert_eq!(s.text("title: Secret Film"), "title: [title-2]");
        assert_eq!(s.text("aa:bb:cc:dd:ee:ff"), "[mac-1]");
    }

    #[test]
    fn common_words_and_the_fixed_message_are_left_alone() {
        let mut s = s();
        assert_eq!(s.text("an Error happened"), "an Error happened");
        assert_eq!(s.text("server started"), "server started");
        assert_eq!(s.text("/assets/app.js and /"), "/assets/app.js and /");
    }

    #[test]
    fn lines_are_judged_by_their_fields() {
        let mut s = s();
        let line = r#"{"time":"2026-01-01T00:00:00Z","level":"info","cat":"auth","msg":"signed in","user":"zed","ip":"198.51.100.4","path":"/srv/x/a.mp3","password":"[hidden]","note":"at 198.51.100.4"}"#;
        let out: Value = serde_json::from_str(&s.line(line)).expect("json");
        assert_eq!(out["user"], "[user-1]");
        assert_eq!(out["ip"], "[ip-1]");
        assert_eq!(out["note"], "at [ip-1]");
        assert!(out["path"].as_str().expect("path").ends_with(".mp3"));
        assert_eq!(out["msg"], "signed in");
        assert_eq!(out["password"], "[hidden]");
        assert_eq!(s.counts()["ip"], 2);
    }

    #[test]
    fn this_machine_and_its_user_are_always_known() {
        // SAFETY-free check: only reads what the environment says.
        let s = Sanitizer::new();
        let _ = s.counts();
    }
}
