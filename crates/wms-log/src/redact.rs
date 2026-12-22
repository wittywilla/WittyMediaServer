// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Keeps secrets out of what is logged. Three nets: the name of a field, patterns in free text (addresses, command
//! lines, headers, JSON) and the exact values of secrets the server knows about.

use std::{
    fmt::Write as _,
    sync::{LazyLock, Mutex, PoisonError},
};

use regex_lite::Regex;

/// What a hidden value shows as.
pub const HIDDEN: &str = "[hidden]";

const ENDINGS: &[&str] = &[
    "token",
    "password",
    "passwd",
    "passphrase",
    "secret",
    "apikey",
    "apikeys",
    "api_key",
    "_key",
    "-key",
    "authorization",
    "cookie",
    "credential",
    "credentials",
    "privatekey",
    "private_key",
    "setupcode",
    "setup_code",
    "recoverycode",
    "recoverycodes",
    "recovery_code",
    "recovery_codes",
    "paircode",
    "pair_code",
    "pairingcode",
    "pairing_code",
    "bearer",
];

const EXACT: &[&str] = &[
    "pin",
    "st",
    "otp",
    "totp",
    "pass",
    "pwd",
    "sig",
    "signature",
    "key",
    "tmdbkey",
    "tvdbkey",
    "tvdbpin",
    "tvdb_pin",
    "tvdb-pin",
    "guidekey",
    "transcodemanagerkey",
    "rawgkey",
    "tgdbkey",
    "accesskey",
    "secretkey",
    "signingkey",
    "p2pkey",
    "seed",
    "joincode",
    "join_code",
    "roomcode",
    "room_code",
    "member",
    "memberid",
    "member_id",
    "k",
];

/// Whether a field of this name holds a secret, whatever it looks like.
pub fn secret_key(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let last = lower.rsplit('.').next().unwrap_or(&lower);
    EXACT.contains(&last) || ENDINGS.iter().any(|e| last.ends_with(e))
}

struct Pattern {
    chars: &'static str,
    words: &'static [&'static str],
    re: Regex,
    with: &'static str,
}

fn pattern(chars: &'static str, words: &'static [&'static str], re: &str, with: &'static str) -> Pattern {
    Pattern { chars, words, re: Regex::new(re).expect("a fixed pattern"), with }
}

static PATTERNS: LazyLock<Vec<Pattern>> = LazyLock::new(|| {
    vec![
        pattern(
            "=",
            &[],
            r##"(?i)(\b(?:[a-z0-9_-]*(?:token|password|passwd|passphrase|secret|key)|auth|pwd|pass|pin|tvdb[_-]?pin|st|sig|signature|setup[_-]?code|recovery[_-]?code|pair(?:ing)?[_-]?code|otp|totp)=)[^&\s"'<>]+"##,
            "${1}[hidden]",
        ),
        pattern(
            "=",
            &["?", "&"],
            r##"(?i)([?&](?:sid|session|session[_-]?id|sign|hash|code|member|member[_-]?id)=)[^&\s"'<>]+"##,
            "${1}[hidden]",
        ),
        pattern("=", &["wittymedia:"], r##"(?i)(wittymedia://[^\s"'<>]*?[?&]s=)[^&\s"'<>]+"##, "${1}[hidden]"),
        pattern("=", &["pair"], r##"(?i)([?&]k=)[^&\s"'<>]+"##, "${1}[hidden]"),
        pattern(
            "%=",
            &[],
            r##"(?i)((?:%[0-9a-f]{2}|[a-z_-])*%[0-9a-f]{2}(?:%[0-9a-f]{2}|[a-z_-])*=)[^&\s"'<>]+"##,
            "${1}[hidden]",
        ),
        pattern(
            "",
            &["authorization", "cookie", "x-wms-token", "x-api-key", "x-witty-connect"],
            r##"(?i)\b(proxy-authorization|authorization|set-cookie|cookie|x-wms-token|x-api-key|x-witty-connect)(\s*[:=]\s*)[^\r\n"']+"##,
            "${1}${2}[hidden]",
        ),
        pattern("", &["bearer"], r##"(?i)\b(Bearer\s+)[A-Za-z0-9._~+/=-]+"##, "${1}[hidden]"),
        pattern("", &["basic "], r##"\b(Basic\s+)[A-Za-z0-9+/]*[A-Z0-9+/][A-Za-z0-9+/]{10,}={0,2}"##, "${1}[hidden]"),
        pattern(
            "\":",
            &[],
            r##"(?i)("(?:[a-z0-9_-]*(?:token|password|passwd|passphrase|secret|api[_-]?key|apikey|private[_-]?key|secret[_-]?key|access[_-]?key|signing[_-]?key)|key|auth|credentials?|cookie|rawgkey|tgdbkey|tmdb[_-]?key|tvdb[_-]?key|tvdb[_-]?pin|guide[_-]?key|transcodemanagerkey|pin|setup[_-]?code|recovery[_-]?code|pair(?:ing)?[_-]?code)"\s*:\s*)"(?:[^"\\]|\\.)*""##,
            "${1}\"[hidden]\"",
        ),
        pattern("\":", &["\"code\""], r##"(?i)("code"\s*:\s*)"[0-9]{4,10}""##, "${1}\"[hidden]\""),
        pattern(
            "\":",
            &["code\""],
            r##"((?i:"(?:code|join[_-]?code|room[_-]?code)")\s*:\s*)"[A-Z0-9]{4}-?[A-Z0-9]{2,4}""##,
            "${1}\"[hidden]\"",
        ),
        pattern(
            ":",
            &["password", "passwd", "passphrase", "token", "secret", "api key", "api_key", "api-key", "apikey"],
            r##"(?i)\b((?:password|passwd|passphrase|token|secret|api[ _-]?key)\s*:\s*)[^\s"',;]+"##,
            "${1}[hidden]",
        ),
        pattern("\":[", &["recovery"], r##"(?i)("recovery[_-]?codes"\s*:\s*)\[[^\]]*\]"##, "${1}\"[hidden]\""),
        pattern(":@", &[], r##"(?i)\b([a-z][a-z0-9+.-]*://)[^/\s@]+@"##, "${1}[hidden]@"),
        pattern(
            "://",
            &["/live/", "/movie/", "/series/", "/timeshift/"],
            r##"(?i)(://[^/\s]+/(?:live|movie|series|timeshift)/)[^/\s"']+/[^/\s"']+/"##,
            "${1}[hidden]/",
        ),
        pattern("/", &["/s/", "/share/"], r##"(/(?:api/)?(?:s|share)/)[A-Za-z0-9_-]{8,}"##, "${1}[hidden]"),
        // Signed addresses: whoever has one can use it.
        pattern("=", &["signed=", "ticket="], r##"(?i)\b((?:signed|ticket)=)[^&\s"'<>]+"##, "${1}[hidden]"),
        pattern(
            "/",
            &["/streams/outside/", "/book-files/"],
            r##"(/(?:streams/outside|book-files)/)[A-Za-z0-9._~-]{8,}"##,
            "${1}[hidden]",
        ),
        pattern(
            "/",
            &["/views/"],
            r##"(/modules/[A-Za-z0-9._-]+/views/(?:~book|[A-Za-z0-9._-]+)/)[A-Za-z0-9._~-]{24,}"##,
            "${1}[hidden]",
        ),
        pattern("", &["wms_token=", "st1."], r##"(?i)\b(wms_token=|st1\.)[A-Za-z0-9._~-]+"##, "${1}[hidden]"),
    ]
});

static LONG_HEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b[a-fA-F0-9]{48,}\b").expect("a fixed pattern"));

/// The exact values to hide: the newest 64 (`added`) and the ones that live as long as the server (`kept`).
static KNOWN: Mutex<(Vec<String>, Vec<String>)> = Mutex::new((Vec::new(), Vec::new()));

/// Makes sure this exact value never appears in a log, wherever it turns up. Short values are ignored, as they would
/// blot out ordinary words. Only the newest 64 are held.
pub fn add_secret(value: &str) {
    if value.len() < 6 {
        return;
    }
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if known.1.iter().chain(known.0.iter()).any(|s| s == value) {
        return;
    }
    if known.0.len() >= 64 {
        known.0.remove(0);
    }
    known.0.push(value.to_string());
}

/// Like [`add_secret`] for a value that lives as long as the server, such as its own private key: newer values never
/// push it out.
pub fn keep_secret(value: &str) {
    if value.len() < 6 {
        return;
    }
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if known.1.iter().any(|s| s == value) {
        return;
    }
    if known.1.len() >= 16 {
        known.1.remove(0);
    }
    known.1.push(value.to_string());
}

/// The values of secrets that are stored, such as a module's or a provider's key: many more than [`add_secret`]
/// holds, so that one doesn't push another out.
static STORED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The most stored secrets held.
const MOST_STORED: usize = 4096;

/// Keeps a stored secret out of every log, as it is, as JSON writes it and as an address carries it.
pub fn hold_secret(value: &str) {
    if value.len() < 6 {
        return;
    }
    let json = serde_json::to_string(value).unwrap_or_default();
    let json = json.trim_matches('"').to_string();
    let mut address = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            address.push(char::from(b));
        } else {
            let _ = write!(address, "%{b:02X}");
        }
    }
    let mut stored = STORED.lock().unwrap_or_else(PoisonError::into_inner);
    for form in [value.to_string(), json, address] {
        if !form.is_empty() && !stored.contains(&form) {
            if stored.len() >= MOST_STORED {
                stored.remove(0);
            }
            stored.push(form);
        }
    }
}

/// Holds every text kept under a secret's name in this, however deep.
pub fn hold_secrets_in(value: &serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            for (name, v) in map {
                match v.as_str() {
                    Some(text) if secret_key(name) => hold_secret(text),
                    _ => hold_secrets_in(v),
                }
            }
        }
        serde_json::Value::Array(all) => all.iter().for_each(hold_secrets_in),
        _ => {}
    }
}

/// Forgets every known secret (tests).
pub fn forget_secrets() {
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    known.0.clear();
    known.1.clear();
    STORED.lock().unwrap_or_else(PoisonError::into_inner).clear();
}

/// Removes secrets from free text: addresses, command lines, headers, errors.
pub fn redact(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let mut s = text.to_string();
    {
        let known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        for v in known.1.iter().chain(known.0.iter()) {
            if s.contains(v.as_str()) {
                s = s.replace(v.as_str(), HIDDEN);
            }
        }
    }
    {
        let stored = STORED.lock().unwrap_or_else(PoisonError::into_inner);
        for v in stored.iter() {
            if s.contains(v.as_str()) {
                s = s.replace(v.as_str(), HIDDEN);
            }
        }
    }
    let mut lower: Option<String> = None;
    for p in PATTERNS.iter() {
        if !p.chars.chars().all(|c| s.contains(c)) {
            continue;
        }
        if !p.words.is_empty() {
            let l = lower.get_or_insert_with(|| s.to_lowercase());
            if !p.words.iter().any(|w| l.contains(w)) {
                continue;
            }
        }
        if p.re.is_match(&s) {
            s = p.re.replace_all(&s, p.with).into_owned();
            lower = None;
        }
    }
    if has_hex_run(&s) {
        s = LONG_HEX.replace_all(&s, HIDDEN).into_owned();
    }
    s
}

fn has_hex_run(s: &str) -> bool {
    let mut run = 0;
    for b in s.bytes() {
        if b.is_ascii_hexdigit() {
            run += 1;
            if run >= 48 {
                return true;
            }
        } else {
            run = 0;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_that_hold_secrets() {
        for k in [
            "password",
            "apiKey",
            "tmdbKey",
            "x.userToken",
            "pin",
            "Authorization",
            "recovery_codes",
            "guideKey",
            "tvdbPin",
            "tmdb-key",
            "tvdb-key",
            "tvdb-pin",
            "guide-key",
        ] {
            assert!(secret_key(k), "{k}");
        }
        for k in ["title", "path", "monkey_business", "keyboard"] {
            assert!(!secret_key(k), "{k}");
        }
    }

    #[test]
    fn patterns_remove_secrets() {
        let cases = [
            ("GET /x?token=abc123&a=1", "GET /x?token=[hidden]&a=1"),
            ("Authorization: Bearer abc.def", "Authorization: [hidden]"),
            ("rtsp://user:pw@camera/1", "rtsp://[hidden]@camera/1"),
            (r#"{"password": "hunter2", "a": 1}"#, r#"{"password": "[hidden]", "a": 1}"#),
            ("http://h/live/joe/secretpw/1.ts", "http://h/live/[hidden]/1.ts"),
            ("password: swordfish now", "password: [hidden] now"),
            ("cookie wms_token=abcdef", "cookie wms_token=[hidden]"),
            (r#"{"guideKey": "g-123", "a": 1}"#, r#"{"guideKey": "[hidden]", "a": 1}"#),
            (r#"{"tvdbPin": "9876", "tmdbKey": "k1"}"#, r#"{"tvdbPin": "[hidden]", "tmdbKey": "[hidden]"}"#),
            (r#"{"tvdb-pin": "9876", "guide-key": "k2"}"#, r#"{"tvdb-pin": "[hidden]", "guide-key": "[hidden]"}"#),
            ("GET /x?guideKey=g-123&tvdbPin=9876&a=1", "GET /x?guideKey=[hidden]&tvdbPin=[hidden]&a=1"),
        ];
        for (from, to) in cases {
            assert_eq!(redact(from), to);
        }
        assert_eq!(redact("nothing to see"), "nothing to see");
        let hex = "a".repeat(64);
        assert_eq!(redact(&format!("id {hex}")), "id [hidden]");
    }

    #[test]
    fn signed_addresses_lose_their_signatures() {
        for (from, to) in [
            ("GET /api/v2/modules/m/x?a=1&signed=abc.def", "GET /api/v2/modules/m/x?a=1&signed=[hidden]"),
            ("/seg.ts?ticket=abcdefgh", "/seg.ts?ticket=[hidden]"),
            ("GET /api/v2/streams/outside/0a1b2c3d4e5f", "GET /api/v2/streams/outside/[hidden]"),
            ("GET /api/v2/book-files/0a1b2c3d4e5f", "GET /api/v2/book-files/[hidden]"),
            (
                "/api/v2/modules/m/views/~book/abcdefghijklmnopqrstuvwxyz012345",
                "/api/v2/modules/m/views/~book/[hidden]",
            ),
            (
                "/api/v2/modules/m/views/reader/abcdefghijklmnopqrstuvwxyz012345/index.html",
                "/api/v2/modules/m/views/reader/[hidden]/index.html",
            ),
        ] {
            assert_eq!(redact(from), to);
        }
    }

    #[test]
    fn stored_secrets_are_hidden_however_many_and_however_written() {
        hold_secrets_in(&serde_json::json!({"a": [{"apiKey": "pa ss/word\"1"}], "title": "kept words"}));
        for n in 0..200 {
            hold_secret(&format!("module-secret-{n:04}"));
        }
        assert_eq!(redact("x module-secret-0000 y"), "x [hidden] y");
        assert_eq!(redact("q=pa%20ss%2Fword%221 kept words"), "q=[hidden] kept words");
    }

    #[test]
    fn known_values_go_everywhere() {
        add_secret("zebra-secret-value");
        keep_secret("lifelong-key-123");
        assert_eq!(redact("a zebra-secret-value b lifelong-key-123"), "a [hidden] b [hidden]");
        add_secret("abc"); // too short
        assert_eq!(redact("abc"), "abc");
    }
}
