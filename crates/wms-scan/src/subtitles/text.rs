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
        Err(_) => decode_single_byte(data, Codepage::Windows1252),
    }
}

/// The charset an XML declaration or an HTML meta tag names, in lower case.
fn declared_charset(head: &str) -> Option<String> {
    let label_after = |at: usize| -> Option<String> {
        let rest = head[at..].trim_start_matches(['"', '\'', ' ']);
        let label: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .take(40)
            .collect();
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
    Some(match label {
        "utf-8" | "utf8" => String::from_utf8_lossy(data).into_owned(),
        "utf-16" | "utf-16le" | "utf16" => decode_utf16(data, true),
        "utf-16be" => decode_utf16(data, false),
        "iso-8859-1" | "latin1" | "latin-1" | "l1" | "iso8859-1" => decode_single_byte(data, Codepage::Latin1),
        "iso-8859-15" | "latin9" | "iso8859-15" => decode_single_byte(data, Codepage::Latin9),
        "windows-1252" | "cp1252" | "us-ascii" | "ascii" => decode_single_byte(data, Codepage::Windows1252),
        "windows-1251" | "cp1251" => decode_single_byte(data, Codepage::Windows1251),
        _ => return None,
    })
}

/// A single-byte codepage this reader knows.
#[derive(Clone, Copy)]
enum Codepage {
    Latin1,
    Latin9,
    Windows1252,
    Windows1251,
}

const CP1252_HIGH: [u16; 32] = [
    0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x8D, 0x017D,
    0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D,
    0x017E, 0x0178,
];

const CP1251_80_BF: [u16; 64] = [
    0x0402, 0x0403, 0x201A, 0x0453, 0x201E, 0x2026, 0x2020, 0x2021, 0x20AC, 0x2030, 0x0409, 0x2039, 0x040A, 0x040C,
    0x040B, 0x040F, 0x0452, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x0098, 0x2122, 0x0459, 0x203A,
    0x045A, 0x045C, 0x045B, 0x045F, 0x00A0, 0x040E, 0x045E, 0x0408, 0x00A4, 0x0490, 0x00A6, 0x00A7, 0x0401, 0x00A9,
    0x0404, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x0407, 0x00B0, 0x00B1, 0x0406, 0x0456, 0x0491, 0x00B5, 0x00B6, 0x00B7,
    0x0451, 0x2116, 0x0454, 0x00BB, 0x0458, 0x0405, 0x0455, 0x0457,
];

fn decode_single_byte(data: &[u8], page: Codepage) -> String {
    data.iter()
        .map(|&b| {
            let cp: u32 = match (page, b) {
                (_, 0..=0x7F) => u32::from(b),
                (Codepage::Windows1252, 0x80..=0x9F) => u32::from(CP1252_HIGH[usize::from(b - 0x80)]),
                (Codepage::Windows1251, 0x80..=0xBF) => u32::from(CP1251_80_BF[usize::from(b - 0x80)]),
                (Codepage::Windows1251, 0xC0..=0xFF) => 0x0410 + u32::from(b - 0xC0),
                (Codepage::Latin9, 0xA4) => 0x20AC,
                (Codepage::Latin9, 0xA6) => 0x0160,
                (Codepage::Latin9, 0xA8) => 0x0161,
                (Codepage::Latin9, 0xB4) => 0x017D,
                (Codepage::Latin9, 0xB8) => 0x017E,
                (Codepage::Latin9, 0xBC) => 0x0152,
                (Codepage::Latin9, 0xBD) => 0x0153,
                (Codepage::Latin9, 0xBE) => 0x0178,
                _ => u32::from(b),
            };
            char::from_u32(cp).unwrap_or('\u{FFFD}')
        })
        .collect()
}

/// UTF-16 with the byte order given; a stray odd byte or a lone surrogate becomes U+FFFD.
pub fn decode_utf16(bytes: &[u8], little_endian: bool) -> String {
    let units = bytes.chunks_exact(2).map(|p| {
        if little_endian { u16::from_le_bytes([p[0], p[1]]) } else { u16::from_be_bytes([p[0], p[1]]) }
    });
    char::decode_utf16(units).map(|r| r.unwrap_or('\u{FFFD}')).collect()
}

/// Text as UTF-8 whatever it was written in, without a byte order mark and with plain line ends (\n).
pub fn normalize(data: &[u8]) -> String {
    let s = decode_text(data);
    let s = s.strip_prefix('\u{FEFF}').unwrap_or(&s);
    if s.contains('\r') { s.replace("\r\n", "\n").replace('\r', "\n") } else { s.to_owned() }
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
        assert_eq!(decode_text(b"<?xml version=\"1.0\" encoding=\"windows-1251\"?>\xCF\xF0\xE8"), "<?xml version=\"1.0\" encoding=\"windows-1251\"?>При");
        assert_eq!(decode_text(b"<?xml encoding='iso-8859-15'?>\xA4"), "<?xml encoding='iso-8859-15'?>€");
        assert_eq!(decode_text(b"\x93hi\x94"), "\u{201C}hi\u{201D}");
        assert_eq!(normalize(b"\xEF\xBB\xBFa\r\nb\rc"), "a\nb\nc");
    }

    #[test]
    fn a_lone_surrogate_does_not_break_it() {
        assert_eq!(decode_utf16(&[0x00, 0xD8, 0x41, 0x00], true), "\u{FFFD}A");
    }
}
