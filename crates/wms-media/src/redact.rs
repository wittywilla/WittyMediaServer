// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Command lines for the log, without the logins an input can carry.

use std::ffi::OsStr;

/// Options whose next argument is never logged.
const HIDDEN_AFTER: &[&str] = &["-headers", "-cookies", "-user_agent_secret"];

/// A command line for the log, without the headers and logins a stream's input options can carry:
/// the value after `-headers` or `-cookies`, and `user:password@` in an address. A long format whitelist
/// (it would be on every line of the log) is shortened.
pub fn redact_args<S: AsRef<OsStr>>(args: &[S]) -> String {
    let mut out: Vec<String> = Vec::with_capacity(args.len());
    let mut previous = String::new();
    for a in args {
        let a = a.as_ref().to_string_lossy().into_owned();
        let shown = if HIDDEN_AFTER.contains(&previous.as_str()) {
            "(hidden)".to_string()
        } else if previous == "-format_whitelist" && a.len() > 80 {
            "(media formats)".to_string()
        } else {
            hide_address_logins(&a)
        };
        previous = a;
        out.push(shown);
    }
    out.join(" ")
}

/// `scheme://user:pw@host` becomes `scheme://(hidden)@host`, wherever it is in the text.
fn hide_address_logins(text: &str) -> String {
    if !text.contains("://") {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (before, after) = rest.split_at(at + 3);
        out.push_str(before);
        // The login runs to the first "@" if nothing that ends an address comes first.
        let end = after.find(|c: char| c == '/' || c == '@' || c.is_whitespace());
        match end {
            Some(i) if after.as_bytes()[i] == b'@' && i > 0 && scheme_before(before) => {
                out.push_str("(hidden)@");
                rest = &after[i + 1..];
            }
            _ => rest = after,
        }
    }
    out.push_str(rest);
    out
}

/// The text before "://" ends in a scheme name (letters, digits, "+", "-", ".").
fn scheme_before(before: &str) -> bool {
    let name = &before[..before.len() - 3];
    let start = name.rfind(|c: char| !(c.is_ascii_alphanumeric() || "+-.".contains(c))).map_or(0, |i| i + 1);
    start < name.len()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::redact_args;

    #[test]
    fn secrets_are_gone_and_the_rest_stays() {
        let got = redact_args(&["-headers", "X-Secret: abc\r\n", "-i", "http://me:pw@tuner/1", "-y"]);
        assert!(!got.contains("abc") && !got.contains("pw"), "{got}");
        assert!(got.contains("http://(hidden)@tuner/1") && got.ends_with(" -y"), "{got}");
    }

    #[test]
    fn cookies_and_every_address_in_a_value_are_hidden() {
        let got = redact_args(&["-cookies", "sid=1", "-i", "concat:http://a:b@x/1|rtsp://u:p@y/2"]);
        assert!(!got.contains("sid=1") && !got.contains("a:b") && !got.contains("u:p"), "{got}");
        assert!(got.contains("http://(hidden)@x/1") && got.contains("rtsp://(hidden)@y/2"), "{got}");
    }

    #[test]
    fn an_address_without_a_login_is_left_alone() {
        let got = redact_args(&["-i", "http://host/a@b", "mail@me"]);
        assert_eq!(got, "-i http://host/a@b mail@me");
    }

    #[test]
    fn the_format_list_is_shortened() {
        let long = "a,".repeat(100);
        let got = redact_args(&["-format_whitelist", long.as_str(), "-i", "/a/b.mkv"]);
        assert_eq!(got, "-format_whitelist (media formats) -i /a/b.mkv");
        assert_eq!(redact_args(&["-format_whitelist", "mp4"]), "-format_whitelist mp4");
    }
}
