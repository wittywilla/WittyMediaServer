// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Email addresses: just enough to check one and to write one into a header safely.

/// An email address, and the name written with it if there was one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Address {
    /// The name in `Name <a@b>`, if there was one.
    pub name: String,
    /// `a@b`.
    pub address: String,
}

/// Whether a text holds no line break, which would let it start a header of its own.
pub(crate) fn no_crlf(text: &str) -> bool {
    !text.contains(['\r', '\n'])
}

/// Reads `a@b` or `Name <a@b>`. Anything that could break out of a header or a command is refused.
pub(crate) fn parse(text: &str) -> Option<Address> {
    let text = text.trim();
    if text.is_empty() || text.chars().any(char::is_control) {
        return None;
    }
    let (name, address) = match text.strip_suffix('>') {
        Some(rest) => {
            let (name, address) = rest.rsplit_once('<')?;
            (name.trim().trim_matches('"').trim().to_string(), address.trim())
        }
        None => (String::new(), text),
    };
    if name.contains(['"', '\\', '<', '>']) || !valid_address(address) {
        return None;
    }
    Some(Address { name, address: address.to_string() })
}

fn valid_address(address: &str) -> bool {
    let Some((local, domain)) = address.rsplit_once('@') else { return false };
    if local.is_empty() || local.len() > 64 || domain.is_empty() || address.len() > 254 {
        return false;
    }
    let local_ok = !local.starts_with('.')
        && !local.ends_with('.')
        && !local.contains("..")
        && local.chars().all(|c| !c.is_ascii() || c.is_ascii_alphanumeric() || "!#$%&'*+-/=?^_`{|}~.".contains(c));
    let domain_ok = !domain.starts_with(['.', '-'])
        && !domain.ends_with(['.', '-'])
        && !domain.contains("..")
        && domain.chars().all(|c| !c.is_ascii() || c.is_ascii_alphanumeric() || c == '-' || c == '.');
    local_ok && domain_ok
}

/// Writes a header's value to one line.
pub(crate) fn one_line(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}

/// Writes a text as a header word: as it is if it is plain, otherwise as an encoded word (`=?utf-8?q?...?=`).
pub(crate) fn q_encode(text: &str) -> String {
    if text.chars().all(|c| (' '..='~').contains(&c)) {
        return text.to_string();
    }
    let mut words = Vec::new();
    let mut word = String::new();
    for c in text.chars() {
        let mut piece = String::new();
        let mut buf = [0u8; 4];
        for &b in c.encode_utf8(&mut buf).as_bytes() {
            match b {
                b' ' => piece.push('_'),
                b'!' | b'*' | b'+' | b'-' | b'/' | b'0'..=b'9' | b'A'..=b'Z' | b'a'..=b'z' => piece.push(char::from(b)),
                _ => piece.push_str(&format!("={b:02X}")),
            }
        }
        // An encoded word is at most 75 characters, with its 12 of wrapping.
        if word.len() + piece.len() > 63 {
            words.push(std::mem::take(&mut word));
        }
        word.push_str(&piece);
    }
    if !word.is_empty() {
        words.push(word);
    }
    words.iter().map(|w| format!("=?utf-8?q?{w}?=")).collect::<Vec<_>>().join(" ")
}

impl Address {
    /// The address as a header writes it: `"Name" <a@b>`, or `<a@b>` with no name.
    pub(crate) fn header(&self) -> String {
        let address = format!("<{}>", self.address);
        if self.name.is_empty() {
            return address;
        }
        if self.name.chars().all(|c| (' '..='~').contains(&c)) {
            let quoted: String =
                self.name.chars().flat_map(|c| if c == '"' || c == '\\' { vec!['\\', c] } else { vec![c] }).collect();
            return format!("\"{quoted}\" {address}");
        }
        format!("{} {address}", q_encode(&self.name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_addresses_and_refuses_trouble() {
        assert_eq!(parse("me@example.com").map(|a| a.address), Some("me@example.com".into()));
        let named = parse("Ann <ann@example.com>").expect("a named address");
        assert_eq!((named.name.as_str(), named.address.as_str()), ("Ann", "ann@example.com"));
        for bad in ["", "no-at", "a@b.c\r\nBcc: x@y.z", "x\r\n@y", "a b@c.d", "@c.d", "a@", "a@b..c", "<a@b.c> <d@e.f>"]
        {
            assert!(parse(bad).is_none(), "{bad:?} was read as an address");
        }
    }

    #[test]
    fn writes_headers_on_one_line() {
        assert_eq!(q_encode("plain words"), "plain words");
        assert!(q_encode("Ünïcode").starts_with("=?utf-8?q?"));
        assert!(!one_line("a\r\nb").contains('\n'));
        let from = Address { name: "Den \"1\"".into(), address: "wms@example.com".into() };
        assert_eq!(from.header(), "\"Den \\\"1\\\"\" <wms@example.com>");
    }
}
