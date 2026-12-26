// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reading text in whatever encoding it was written in: UTF-8, UTF-16 (with or without a byte order mark), a charset
//! named inside an XML or HTML head, and the old single-byte codepages (Windows-1252 and 1251, Latin-1, Latin-9).

/// Text as UTF-8, whatever it was written in. A byte order mark or a charset named in the head wins; else UTF-8 when
/// it is valid; else Windows-1252, which is what old text files from Europe and America nearly always are.
pub fn decode_text(data: &[u8]) -> String {
    if let Some(rest) = data.strip_prefix(b"\xEF\xBB\xBF") {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if data.starts_with(b"\xFF\xFE") {
        return decode_utf16(&data[2..], true);
    }
    if data.starts_with(b"\xFE\xFF") {
        return decode_utf16(&data[2..], false);
    }
    // UTF-16 with no mark: ASCII text shows as a zero in every other byte.
    if data.len() >= 4 && data[0] != 0 && data[1] == 0 && data[2] != 0 && data[3] == 0 {
        return decode_utf16(data, true);
    }
    if data.len() >= 4 && data[0] == 0 && data[1] != 0 && data[2] == 0 && data[3] != 0 {
        return decode_utf16(data, false);
    }
    let head = String::from_utf8_lossy(&data[..data.len().min(1024)]).to_ascii_lowercase();
    if let Some(label) = declared_charset(&head)
        && let Some(s) = decode_named(data, &label)
    {
        return s;
    }
    match std::str::from_utf8(data) {
        Ok(s) => s.to_owned(),
        Err(_) => decode_single_byte(data),
    }
}

/// The charset an XML declaration or an HTML meta tag names, in lower case.
fn declared_charset(head: &str) -> Option<String> {
    let label_after = |at: usize| -> Option<String> {
        let rest = head[at..].trim_start_matches(['"', '\'', ' ']);
        let label: String =
            rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').take(40).collect();
        (!label.is_empty()).then_some(label)
    };
    if let Some(x) = head.find("<?xml")
        && let Some(e) = head[x..].find("encoding=")
    {
        return label_after(x + e + "encoding=".len());
    }
    if let Some(m) = head.find("<meta")
        && let Some(c) = head[m..].find("charset=")
    {
        return label_after(m + c + "charset=".len());
    }
    None
}

fn decode_named(data: &[u8], label: &str) -> Option<String> {
    let enc = encoding_rs::Encoding::for_label(label.as_bytes())?;
    // UTF-16 labels in a head that is itself ASCII-readable are wrong; the BOM and zero-byte checks above cover
    // real UTF-16 files, so a declared UTF-16 here is read as UTF-8.
    let enc = if enc == encoding_rs::UTF_16LE || enc == encoding_rs::UTF_16BE { encoding_rs::UTF_8 } else { enc };
    Some(enc.decode_without_bom_handling(data).0.into_owned())
}

/// Windows-1252 (a superset of Latin-1 for text), the guess for old text files that are not UTF-8.
fn decode_single_byte(data: &[u8]) -> String {
    encoding_rs::WINDOWS_1252.decode_without_bom_handling(data).0.into_owned()
}

/// Text in an encoding named by its label ("windows-1250", "shift_jis", "koi8-r", "gbk", "big5", "euc-kr"...), as
/// UTF-8. None when the label is unknown. Used for subtitles whose language the caller knows.
pub fn decode_with_charset(data: &[u8], label: &str) -> Option<String> {
    decode_named(data, label.trim())
}

/// UTF-16 with the byte order given; a stray odd byte or a lone surrogate becomes U+FFFD.
pub fn decode_utf16(bytes: &[u8], little_endian: bool) -> String {
    let units = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| if little_endian { u16::from_le_bytes([p[0], p[1]]) } else { u16::from_be_bytes([p[0], p[1]]) });
    char::decode_utf16(units).map(|r| r.unwrap_or('\u{FFFD}')).collect()
}

/// Text as UTF-8 whatever it was written in, without a byte order mark and with plain line ends (\n).
pub fn normalize(data: &[u8]) -> String {
    normalize_as(data, None)
}

/// As [`normalize`], with a charset to read the bytes in when they are not UTF-8 and say nothing themselves (a
/// Shift_JIS subtitle for a Japanese track, Windows-1250 for a Czech one). A byte order mark, valid UTF-8 or a
/// declared charset still win over the hint.
pub fn normalize_as(data: &[u8], hint: Option<&str>) -> String {
    let plain_legacy = !data.starts_with(b"\xEF\xBB\xBF")
        && !data.starts_with(b"\xFF\xFE")
        && !data.starts_with(b"\xFE\xFF")
        && std::str::from_utf8(data).is_err()
        && declared_charset(&String::from_utf8_lossy(&data[..data.len().min(1024)]).to_ascii_lowercase()).is_none();
    let s = match hint.filter(|_| plain_legacy).and_then(|h| decode_named(data, h)) {
        Some(s) => s,
        None => decode_text(data),
    };
    let s = s.strip_prefix('\u{FEFF}').unwrap_or(&s);
    if s.contains('\r') { s.replace("\r\n", "\n").replace('\r', "\n") } else { s.to_owned() }
}

/// The charset old files in a language are usually written in, for [`normalize_as`]: Shift_JIS for Japanese, GBK for
/// Chinese, EUC-KR for Korean, the Windows page of the language's region otherwise. None for languages whose old
/// files are Windows-1252 (the default guess).
pub fn charset_for_language(lang: &str) -> Option<&'static str> {
    Some(match lang.trim().to_ascii_lowercase().as_str() {
        "ja" => "shift_jis",
        "ko" => "euc-kr",
        "zh" => "gbk",
        "cs" | "pl" | "hu" | "sk" | "sl" | "hr" | "ro" | "sq" | "bs" => "windows-1250",
        "ru" | "bg" | "uk" | "sr" | "mk" | "be" => "windows-1251",
        "el" => "windows-1253",
        "tr" | "az" => "windows-1254",
        "he" => "windows-1255",
        "ar" | "fa" | "ur" => "windows-1256",
        "et" | "lv" | "lt" => "windows-1257",
        "vi" => "windows-1258",
        "th" => "windows-874",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodings_are_read() {
        assert_eq!(decode_text(b"\xEF\xBB\xBFCaf\xC3\xA9"), "Café");
        assert_eq!(decode_text(b"Caf\xE9"), "Café");
        assert_eq!(decode_text(b"\xFF\xFEC\x00a\x00f\x00\xE9\x00"), "Café");
        assert_eq!(decode_text(b"\xFE\xFF\x00C\x00a\x00f\x00\xE9"), "Café");
        assert_eq!(decode_text(b"C\x00a\x00f\x00\xE9\x00"), "Café");
        assert_eq!(
            decode_text(b"<?xml version=\"1.0\" encoding=\"windows-1251\"?>\xCF\xF0\xE8"),
            "<?xml version=\"1.0\" encoding=\"windows-1251\"?>При"
        );
        assert_eq!(decode_text(b"<?xml encoding='iso-8859-15'?>\xA4"), "<?xml encoding='iso-8859-15'?>€");
        assert_eq!(decode_text(b"\x93hi\x94"), "\u{201C}hi\u{201D}");
        assert_eq!(normalize(b"\xEF\xBB\xBFa\r\nb\rc"), "a\nb\nc");
        // Windows-1250 (Czech), Shift_JIS (Japanese), KOI8-R, Big5 and EUC-KR, by hint and by label.
        assert_eq!(normalize_as(b"P\xF8\xED\x9Aern\xE1 \x9Eelva", Some("windows-1250")), "Příšerná želva");
        assert_eq!(normalize_as(b"\x82\xB1\x82\xF1\x82\xC9\x82\xBF\x82\xCD", Some("shift_jis")), "こんにちは");
        assert_eq!(decode_with_charset(b"\xF0\xD2\xC9\xD7\xC5\xD4", "koi8-r").as_deref(), Some("Привет"));
        assert_eq!(decode_with_charset(b"\xA7\x41\xA6\x6E", "big5").as_deref(), Some("你好"));
        assert_eq!(decode_with_charset(b"\xBE\xC8\xB3\xE7", "euc-kr").as_deref(), Some("안녕"));
        assert_eq!(decode_with_charset(b"\xC4\xE3\xBA\xC3", "gbk").as_deref(), Some("你好"));
        assert_eq!(decode_with_charset(b"x", "no-such"), None);
        // A declared charset beats the hint, and UTF-8 beats both.
        assert_eq!(normalize_as("Příšerná".as_bytes(), Some("shift_jis")), "Příšerná");
        assert_eq!(charset_for_language("ja"), Some("shift_jis"));
    }

    #[test]
    fn a_lone_surrogate_does_not_break_it() {
        assert_eq!(decode_utf16(&[0x00, 0xD8, 0x41, 0x00], true), "\u{FFFD}A");
    }
}
