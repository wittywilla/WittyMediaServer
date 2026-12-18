// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reading what the services send. They mix strings and numbers and leave things out, so
//! answers are read as loose JSON through these small readers, never failing on a missing or odd field.

use serde_json::Value;

static EMPTY: Vec<Value> = Vec::new();

/// A string, or a number or true/false as text; anything else is "".
pub fn s(v: &Value) -> String {
    match v {
        Value::String(x) => x.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

/// A whole number, from a number or a string of digits; 0 otherwise.
pub fn i(v: &Value) -> i64 {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0),
        Value::String(x) => x.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

/// A number, from a number or a string; 0 otherwise.
pub fn f(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(x) => x.trim().parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// A number when there is one.
pub fn opt_f(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(x) => x.trim().parse().ok(),
        _ => None,
    }
}

/// The items of an array; none for anything else.
pub fn arr(v: &Value) -> &Vec<Value> {
    match v {
        Value::Array(a) => a,
        _ => &EMPTY,
    }
}

/// A value of an object by key, or Null.
pub fn at<'a>(v: &'a Value, key: &str) -> &'a Value {
    v.get(key).unwrap_or(&Value::Null)
}

/// A rating from a service: only above 0 means something.
pub fn positive(v: &Value) -> Option<f64> {
    opt_f(v).filter(|r| *r > 0.0)
}
