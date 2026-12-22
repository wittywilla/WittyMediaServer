// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A lyrics file's bytes as text, whatever it was written in: a byte-order mark is believed, then UTF-16 without
//! one, then UTF-8, and otherwise the old codepage the bytes look most like (Mozilla's detector).

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE};

use crate::MAX_BYTES;

/// UTF-16 with no mark: text in the Latin script has a zero in every other byte.
fn utf16_unmarked(b: &[u8]) -> Option<&'static Encoding> {
    let head = &b[..b.len().min(4096) & !1];
    let zeros = |odd: usize| head.iter().skip(odd).step_by(2).filter(|&&c| c == 0).count();
    let (even, odd, half) = (zeros(0), zeros(1), head.len() / 2);
    match () {
        () if half == 0 => None,
        () if odd * 3 > half && even * 10 < half => Some(UTF_16LE),
        () if even * 3 > half && odd * 10 < half => Some(UTF_16BE),
        () => None,
    }
}

/// The text of a lyrics file. Only the first [`MAX_BYTES`] are read; what can't be decoded becomes U+FFFD.
pub fn decode(bytes: &[u8]) -> String {
    let cut = bytes.len() > MAX_BYTES;
    let b = &bytes[..bytes.len().min(MAX_BYTES)];
    let (encoding, skip) = if let Some(found) = Encoding::for_bom(b) {
        found
    } else if let Some(wide) = utf16_unmarked(b) {
        (wide, 0)
    } else {
        match std::str::from_utf8(b) {
            Ok(s) => return s.to_string(),
            // Cut in the middle of a character: still UTF-8.
            Err(e) if cut && e.error_len().is_none() => (UTF_8, 0),
            Err(_) => {
                let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
                detector.feed(b, true);
                (detector.guess(None, Utf8Detection::Deny), 0)
            }
        }
    };
    encoding.decode_without_bom_handling(&b[skip..]).0.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORDS: &str = "[00:01.00]Caf\u{e9} by the d\u{e9}j\u{e0} vu\n";

    #[test]
    fn marked_and_unmarked_unicode() {
        assert_eq!(decode(WORDS.as_bytes()), WORDS);
        assert_eq!(decode(&[&[0xef, 0xbb, 0xbf], WORDS.as_bytes()].concat()), WORDS);
        let le: Vec<u8> = WORDS.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let be: Vec<u8> = WORDS.encode_utf16().flat_map(u16::to_be_bytes).collect();
        assert_eq!(decode(&[&[0xff, 0xfe][..], &le].concat()), WORDS);
        assert_eq!(decode(&[&[0xfe, 0xff][..], &be].concat()), WORDS);
        assert_eq!(decode(&le), WORDS);
        assert_eq!(decode(&be), WORDS);
    }

    #[test]
    fn old_codepages() {
        for (encoding, words) in [
            (
                encoding_rs::WINDOWS_1252,
                "Voil\u{e0} l'\u{e9}t\u{e9}, d\u{e9}j\u{e0} fini, \u{e0} c\u{f4}t\u{e9} de la fen\u{ea}tre",
            ),
            (encoding_rs::WINDOWS_1251, "Тихая река течёт мимо старого дома, и вечер приходит в сад"),
            (encoding_rs::SHIFT_JIS, "静かな川が古い家のそばを流れて、夕方が庭に来る"),
            (encoding_rs::EUC_KR, "조용한 강이 오래된 집 옆을 흐르고 저녁이 정원에 온다"),
        ] {
            let (bytes, _, lost) = encoding.encode(words);
            assert!(!lost, "{}", encoding.name());
            assert_eq!(decode(&bytes), words, "{}", encoding.name());
        }
    }

    #[test]
    fn a_long_file_is_cut_cleanly() {
        let big = format!("a{}", "\u{e9}".repeat(MAX_BYTES));
        let out = decode(big.as_bytes());
        assert!(out.starts_with("a\u{e9}") && out.len() <= MAX_BYTES + 3);
    }
}
