// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reading text in whatever encoding it was written in: UTF-8, UTF-16 (with or without a byte order mark), a charset
//! named inside an XML or HTML head, and the old single-byte codepages (the Windows ones, Latin-1, Latin-9, KOI8-R).
//! The old multi-byte ones of East Asia are not read: their tables would make the program much bigger.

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
    let label = label.trim().to_ascii_lowercase();
    // UTF-16 labels in a head that is itself ASCII-readable are wrong; the BOM and zero-byte checks above cover
    // real UTF-16 files, so a declared UTF-16 here is read as UTF-8.
    if matches!(label.as_str(), "utf-8" | "utf8" | "unicode-1-1-utf-8" | "utf-16" | "utf-16le" | "utf-16be") {
        return Some(String::from_utf8_lossy(data).into_owned());
    }
    let name = match label.as_str() {
        // As browsers do: Latin-1 and ASCII are read as Windows-1252, which they are nearly always.
        "iso-8859-1" | "iso8859-1" | "latin1" | "l1" | "us-ascii" | "ascii" | "cp1252" | "x-cp1252" => "windows-1252",
        "iso-8859-15" | "iso8859-15" | "latin9" | "latin-9" | "l9" => "iso-8859-15",
        "koi8-r" | "koi8r" | "koi" | "koi8" => "koi8-r",
        "tis-620" | "iso-8859-11" | "cp874" | "x-cp874" => "windows-874",
        other => match other.strip_prefix("x-cp").or_else(|| other.strip_prefix("cp")) {
            Some(n) => return decode_named(data, &format!("windows-{n}")),
            None => other,
        },
    };
    let page = crate::subtitles::codepages::CODEPAGES.iter().find(|p| p.name == name)?;
    Some(decode_page(data, page))
}

/// Bytes in one single-byte codepage, as text.
fn decode_page(data: &[u8], page: &crate::subtitles::codepages::Codepage) -> String {
    data.iter()
        .map(|&b| {
            if b < 0x80 {
                char::from(b)
            } else {
                char::from_u32(u32::from(page.upper[usize::from(b - 0x80)])).unwrap_or('\u{FFFD}')
            }
        })
        .collect()
}

/// Windows-1252 (a superset of Latin-1 for text), the guess for old text files that are not UTF-8.
fn decode_single_byte(data: &[u8]) -> String {
    decode_named(data, "windows-1252").unwrap_or_else(|| String::from_utf8_lossy(data).into_owned())
}

/// Text in a single-byte codepage named by its label ("windows-1250", "koi8-r", "latin9"...), as UTF-8. None when the
/// label is unknown. Used for subtitles whose language the caller knows.
pub fn decode_with_charset(data: &[u8], label: &str) -> Option<String> {
    decode_named(data, label.trim())
}

/// UTF-16 with the byte order given; a stray odd byte or a lone surrogate becomes U+FFFD.
pub fn decode_utf16(bytes: &[u8], little_endian: bool) -> String {
    let units = bytes
        .chunks_exact(2)
        .map(|p| if little_endian { u16::from_le_bytes([p[0], p[1]]) } else { u16::from_be_bytes([p[0], p[1]]) });
    char::decode_utf16(units).map(|r| r.unwrap_or('\u{FFFD}')).collect()
}

/// Text as UTF-8 whatever it was written in, without a byte order mark and with plain line ends (\n).
pub fn normalize(data: &[u8]) -> String {
    normalize_as(data, None)
}

/// As [`normalize`], with a charset to read the bytes in when they are not UTF-8 and say nothing themselves (a
/// Windows-1251 subtitle for a Russian track, Windows-1250 for a Czech one). A byte order mark, valid UTF-8 or a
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

/// The charset old files in a language are usually written in, for [`normalize_as`]: the Windows page of the
/// language's region. None for languages whose old files are Windows-1252 (the default guess), and for those whose old
/// files used a multi-byte page, which isn't read here.
pub fn charset_for_language(lang: &str) -> Option<&'static str> {
    Some(match lang.trim().to_ascii_lowercase().as_str() {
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
        // Windows-1250 (Czech), KOI8-R and Windows-1253 (Greek), by hint and by label.
        assert_eq!(normalize_as(b"P\xF8\xED\x9Aern\xE1 \x9Eelva", Some("windows-1250")), "Příšerná želva");
        assert_eq!(decode_with_charset(b"\xF0\xD2\xC9\xD7\xC5\xD4", "koi8-r").as_deref(), Some("Привет"));
        assert_eq!(decode_with_charset(b"x", "no-such"), None);
        // A declared charset beats the hint, and UTF-8 beats both.
        assert_eq!(normalize_as("Příšerná".as_bytes(), Some("windows-1251")), "Příšerná");
        assert_eq!(decode_with_charset(b"\xE3\xE5\xE9\xE1", "windows-1253").as_deref(), Some("γειά"));
        assert_eq!(decode_with_charset(b"x", "shift_jis"), None, "multi-byte pages aren't read");
        assert_eq!(charset_for_language("ja"), None);
        assert_eq!(charset_for_language("el"), Some("windows-1253"));
    }

    #[test]
    fn a_lone_surrogate_does_not_break_it() {
        assert_eq!(decode_utf16(&[0x00, 0xD8, 0x41, 0x00], true), "\u{FFFD}A");
    }
}
