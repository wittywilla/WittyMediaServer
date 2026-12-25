// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Join codes: how a device with no keyboard and no camera, such as a TV away from home, gets onto the list. The device
//! shows a short code, and someone who is signed in types it into the server.
//!
//! A code is 8 symbols (40 bits) from an alphabet with no look-alike letters, shown as two groups of four. Both ends turn
//! it into two keys with Argon2id: one to look each other up by, which the public address book sees, and one to prove
//! they know the code, which is never sent. Guessing the code from what is seen costs a run of Argon2id per guess.

use argon2::{Algorithm, Argon2, Params, Version};
use zeroize::Zeroize;

/// The symbols a code is made of: nothing that reads as a digit, or as another letter, across a room (no I, L, O or U).
pub const ALPHABET: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// How many symbols a code has: 40 bits.
pub const LEN: usize = 8;

/// How long a typed-in code waits for its device, in seconds.
pub const TTL: i64 = 15 * 60;

/// How many codes may be waiting at once.
pub const MAX_WAITING: usize = 16;

/// How many wrong proofs a waiting code takes before it gives up.
pub const MAX_WRONG: i64 = 3;

/// The most a code's conversation with the server may take, in seconds. The helper enforces it.
pub const TALK_SECS: u64 = 20;

/// Words for a code that can't be one.
pub const NOT_A_CODE: &str = "That isn't a code a device shows. It has eight letters and digits, like K7QM-2XHD.";

/// A new code, as it is shown: `K7QM-2XHD`. (Devices make their own; this is for tests and for the server's own use.)
pub fn generate() -> Result<String, getrandom::Error> {
    let mut raw = [0_u8; LEN];
    getrandom::fill(&mut raw)?;
    let symbols = ALPHABET.as_bytes();
    // 32 symbols and 256 values: every symbol is as likely as the others.
    let clean: String = raw.iter().map(|v| char::from(symbols[usize::from(*v) % symbols.len()])).collect();
    Ok(show(&clean))
}

/// Reads a code as a person typed it: either case, with or without a dash or spaces, and the letters that look like
/// digits taken for them. `None` means it can't be a code.
pub fn clean(typed: &str) -> Option<String> {
    let mut out = String::with_capacity(LEN);
    for c in typed.chars().flat_map(char::to_uppercase) {
        let c = match c {
            ' ' | '-' | '\t' => continue,
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        if !ALPHABET.contains(c) || out.len() >= LEN {
            return None;
        }
        out.push(c);
    }
    (out.len() == LEN).then_some(out)
}

/// Writes a clean code as it is shown: two groups of four.
pub fn show(clean: &str) -> String {
    match (clean.len() == LEN).then(|| clean.split_at(LEN / 2)) {
        Some((a, b)) => format!("{a}-{b}"),
        None => clean.to_owned(),
    }
}

/// What a code becomes: the lookup key and the proof key, each in hex.
#[derive(Clone, PartialEq, Eq)]
pub struct Keys {
    /// What the two ends look each other up by.
    pub find: String,
    /// What proves knowing the code. Never sent.
    pub proof: String,
}

impl std::fmt::Debug for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Keys").field("find", &self.find).finish_non_exhaustive()
    }
}

/// Turns a clean code into its keys. It costs 32 MiB and some tens of milliseconds, the same for every guess anyone
/// makes, so run it where blocking is fine. The hour is in it (see [`hour`]), so a table of all codes would be good
/// for an hour only.
pub fn keys(clean: &str, hour: i64) -> Option<Keys> {
    let params = Params::new(32 << 10, 2, 1, Some(64)).ok()?;
    let mut out = [0_u8; 64];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(clean.as_bytes(), format!("wittymedia-join-v2 {hour}").as_bytes(), &mut out)
        .ok()?;
    let keys = Keys { find: hex(&out[..32]), proof: hex(&out[32..]) };
    out.zeroize();
    Some(keys)
}

/// The hour this moment (in Unix seconds) is in. The server takes the one in which the code was typed.
pub fn hour(at: i64) -> i64 {
    at.div_euclid(3600)
}

/// The hours a server may have taken for a code shown since `shown`, when it is `at` now: a clock may be ten minutes
/// off.
pub fn hours(shown: i64, at: i64) -> std::ops::RangeInclusive<i64> {
    hour(shown - 600)..=hour(at + 600)
}

/// Bytes as lowercase hex.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Bytes from hex.
pub fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_code_is_eight_symbols_in_two_groups() {
        for _ in 0..50 {
            let code = generate().unwrap_or_default();
            assert_eq!(code.len(), 9, "{code}");
            assert_eq!(code.as_bytes()[4], b'-');
            assert!(code.chars().filter(|c| *c != '-').all(|c| ALPHABET.contains(c)), "{code}");
            assert_eq!(show(&clean(&code).unwrap_or_default()), code);
        }
        assert!(!ALPHABET.contains(['I', 'L', 'O', 'U']));
        assert_eq!(ALPHABET.len(), 32, "five bits a symbol, forty in all");
    }

    #[test]
    fn a_code_is_typed_in_either_case_with_or_without_dashes() {
        let want = Some("K7QM2XHD".to_owned());
        for typed in ["K7QM-2XHD", "k7qm-2xhd", "K7QM2XHD", "k7qm 2xhd", " K7QM - 2XHD ", "K7Q-M2X-HD", "k7qm\t2xhd"] {
            assert_eq!(clean(typed), want, "{typed:?}");
        }
        assert_eq!(show("K7QM2XHD"), "K7QM-2XHD");
    }

    #[test]
    fn look_alike_letters_are_taken_for_the_digits() {
        assert_eq!(clean("O0Il-1lOo"), Some("00111100".to_owned()));
    }

    #[test]
    fn what_is_not_a_code_is_refused() {
        for typed in ["", "K7QM-2XH", "K7QM-2XHDD", "K7QM-2XHU", "K7QM-2XH!", "K7QM-2XHé", "ＫＫＫＫＫＫＫＫ"]
        {
            assert_eq!(clean(typed), None, "{typed:?}");
        }
    }

    #[test]
    fn a_code_makes_two_keys_and_one_code_makes_the_same_ones() {
        let a = keys("K7QM2XHD", 7).expect("keys");
        assert_eq!(Some(&a), keys("K7QM2XHD", 7).as_ref());
        let b = keys("K7QM2XHE", 7).expect("keys");
        assert_ne!(a.find, b.find);
        assert_ne!(a.find, a.proof);
        assert_eq!((a.find.len(), a.proof.len()), (64, 64));
        assert!(!format!("{a:?}").contains(&a.proof), "the proof key stays out of a log");
    }

    #[test]
    fn hex_goes_both_ways() {
        assert_eq!(hex(&[0, 15, 255]), "000fff");
        assert_eq!(unhex("000fff"), Some(vec![0, 15, 255]));
        assert_eq!(unhex("0"), None);
        assert_eq!(unhex("zz"), None);
    }
}
