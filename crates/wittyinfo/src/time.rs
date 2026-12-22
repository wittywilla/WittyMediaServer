// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Times in a video: seconds, or a clock string in files written by hand.

use serde_json::Value;

/// Reads 85.5, 1:05, 1:02:03 or 1:02:03.250.
pub fn parse_clock(s: &str) -> Option<f64> {
    let parts: Vec<&str> = s.trim().split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    let mut total = 0.0;
    for (i, p) in parts.iter().enumerate() {
        let last = i == parts.len() - 1;
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit() || b == b'.') || (!last && p.contains('.')) {
            return None;
        }
        let v: f64 = p.parse().ok()?;
        if !v.is_finite() || (i > 0 && v >= 60.0) {
            return None;
        }
        total = total * 60.0 + v;
    }
    Some(total)
}

/// A time as a manifest gives it: a number of seconds or a clock string.
pub fn seconds(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => parse_clock(s),
        _ => None,
    }
}

/// Seconds to the millisecond, as they are written: a whole number without a fraction.
pub fn number(sec: f64) -> Value {
    let v = (sec * 1000.0).round() / 1000.0;
    if v.fract() == 0.0 && v.abs() < 1e15 {
        // In range and whole, so nothing is lost.
        Value::from(v as i64)
    } else {
        Value::from(v)
    }
}

/// Writes seconds as m:ss or h:mm:ss, with milliseconds when there are any.
pub fn clock(sec: f64) -> String {
    let ms = (sec.max(0.0) * 1000.0).round() as u64;
    let (h, m, s, f) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000);
    let mut out = if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") };
    if f > 0 {
        out.push_str(format!(".{f:03}").trim_end_matches('0'));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_strings() {
        for (s, want) in [("85.5", 85.5), ("1:05", 65.0), ("1:02:03", 3723.0), ("0:00:01.25", 1.25)] {
            assert_eq!(parse_clock(s), Some(want), "{s}");
        }
        for s in ["", "1:60", "a", "-1", "1e3", "1:2:3:4", "1.5:00", "1..2"] {
            assert_eq!(parse_clock(s), None, "{s}");
        }
        assert_eq!(clock(3723.25), "1:02:03.25");
        assert_eq!(clock(65.0), "1:05");
        assert_eq!(number(1.23456).to_string(), "1.235");
        assert_eq!(number(90.0).to_string(), "90");
    }
}
