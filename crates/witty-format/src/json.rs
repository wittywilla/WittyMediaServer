// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Strict reading of JSON, keeping the order of keys: no key twice in one object, no number that is not finite, no
//! control characters in texts but newline and tab, and no deeper or longer than [`crate::limits`] say.

use std::cell::Cell;
use std::fmt;

use serde::de::{DeserializeSeed, Deserializer, Error as _, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};

use crate::limits::{MAX_DEPTH, MAX_ENTRIES};

#[derive(Clone, Copy)]
struct Seed<'a> {
    depth: usize,
    most: usize,
    entries: &'a Cell<usize>,
}

fn plain<E: serde::de::Error>(s: &str) -> Result<(), E> {
    if s.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
        return Err(E::custom("a text holds control characters"));
    }
    Ok(())
}

impl<'de> DeserializeSeed<'de> for Seed<'_> {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
        d.deserialize_any(self)
    }
}

impl<'a> Seed<'a> {
    fn inner<E: serde::de::Error>(self) -> Result<Seed<'a>, E> {
        if self.depth >= MAX_DEPTH {
            return Err(E::custom(format!("more than {MAX_DEPTH} levels inside each other")));
        }
        Ok(Seed { depth: self.depth + 1, ..self })
    }
}

impl<'de> Visitor<'de> for Seed<'_> {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON")
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
        Ok(Value::Bool(v))
    }

    fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Value, E> {
        Number::from_f64(v).map(Value::Number).ok_or_else(|| E::custom("a number is not finite"))
    }

    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Value, E> {
        plain(v)?;
        Ok(v.into())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
        let inner = self.inner()?;
        let mut out = Vec::new();
        while let Some(v) = a.next_element_seed(inner)? {
            self.entries.set(self.entries.get() + 1);
            if self.entries.get() > self.most {
                return Err(A::Error::custom(format!("more than {} entries in its lists", self.most)));
            }
            out.push(v);
        }
        Ok(Value::Array(out))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
        let inner = self.inner()?;
        let mut out = Map::new();
        while let Some(key) = a.next_key::<String>()? {
            plain(&key)?;
            let value = a.next_value_seed(inner)?;
            if out.insert(key.clone(), value).is_some() {
                return Err(A::Error::custom(format!("the key \"{key}\" is there twice")));
            }
        }
        Ok(Value::Object(out))
    }
}

/// Reads a manifest, or any document of that size. A byte order mark in front is allowed.
pub fn parse(data: &[u8]) -> Result<Value, String> {
    parse_with(data, MAX_ENTRIES)
}

/// Reads a document whose lists may hold `most` entries in all.
pub fn parse_with(data: &[u8], most: usize) -> Result<Value, String> {
    let data = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
    let entries = Cell::new(0);
    let mut d = serde_json::Deserializer::from_slice(data);
    let v = Seed { depth: 0, most, entries: &entries }.deserialize(&mut d).map_err(|e| e.to_string())?;
    d.end().map_err(|e| e.to_string())?;
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::unwrap_used)]
    fn keeps_order() {
        let v = parse(br#"{"b":1,"a":[{"z":null,"y":1.5}]}"#).unwrap();
        assert_eq!(v.to_string(), r#"{"b":1,"a":[{"z":null,"y":1.5}]}"#);
    }

    #[test]
    fn refuses() {
        let deep = |n: usize| format!("{}{}", "[".repeat(n), "]".repeat(n));
        assert!(parse(deep(MAX_DEPTH).as_bytes()).is_ok());
        assert!(parse(deep(MAX_DEPTH + 1).as_bytes()).is_err());
        assert!(parse(deep(1_000_000).as_bytes()).is_err());
        let long = format!("[{}0]", "0,".repeat(MAX_ENTRIES));
        assert!(parse(long.as_bytes()).is_err());
        for bad in [
            r#"{"a":1,"a":2}"#,
            r#"{"a":{"b":1,"b":1}}"#,
            r#""\u0000""#,
            r#""\r""#,
            r#"{"\u0007":1}"#,
            "1e999",
            "NaN",
            "{} {}",
            "{",
            "",
        ] {
            assert!(parse(bad.as_bytes()).is_err(), "{bad}");
        }
        assert!(parse(b"\"a\\n\\tb\"").is_ok());
        assert!(parse(b"\xff\xfe").is_err());
    }
}
