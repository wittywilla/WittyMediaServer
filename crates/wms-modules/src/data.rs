// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a module keeps through the Host API: the server's settings, each person's own, and its store.
//!
//! Settings are checked against the module's settings schema, as the SDK's witty-host checks them: a setting with
//! `"x-witty-scope": "person"` is each person's own, and one with `"x-witty-secret": true` or `"writeOnly": true` is
//! a secret, which only `getSecret` gives out.
//!
//! The SDK's contract sets no limits on the store, so these are this server's:
//! - a key is 1 to 128 bytes, with no control characters ([`MOST_KEY`]);
//! - a value is at most 64 KiB as JSON ([`MOST_VALUE`]);
//! - a module keeps at most 1,000 keys ([`MOST_KEYS`]) and 1 MiB of keys and values together ([`MOST_BYTES`]);
//! - `listStore` gives 100 entries a page.

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use witty_api::{
    Problem,
    host::{StoreList, StoreValue},
};

use crate::{
    Error,
    manage::{Actor, note},
};

/// The longest key of the store, in bytes.
pub const MOST_KEY: usize = 128;
/// The largest value of the store, as JSON, in bytes: 64 KiB.
pub const MOST_VALUE: usize = 64 << 10;
/// The most keys a module keeps in its store.
pub const MOST_KEYS: i64 = 1000;
/// The most bytes of keys and values a module keeps in its store: 1 MiB.
pub const MOST_BYTES: i64 = 1 << 20;
/// Entries in one page of `listStore`.
const PAGE: usize = 100;

/// Why something couldn't be kept: the database, or what the module asked.
pub(crate) enum Failed {
    Db(Error),
    Said(Problem),
}

impl From<wms_db::Error> for Failed {
    fn from(e: wms_db::Error) -> Self {
        Failed::Db(e.into())
    }
}

impl From<Error> for Failed {
    fn from(e: Error) -> Self {
        Failed::Db(e)
    }
}

impl From<rusqlite::Error> for Failed {
    fn from(e: rusqlite::Error) -> Self {
        Failed::Db(e.into())
    }
}

impl From<Problem> for Failed {
    fn from(p: Problem) -> Self {
        Failed::Said(p)
    }
}

impl From<Failed> for Problem {
    fn from(f: Failed) -> Self {
        match f {
            Failed::Said(p) => p,
            Failed::Db(e) => {
                tracing::error!(error = %e, "a module's data couldn't be kept");
                Problem::new(500, "WM5010", "The host couldn't keep it", "the server's database failed")
            }
        }
    }
}

/// A module's settings schema.
pub(crate) struct Schema(pub(crate) Value);

impl Schema {
    fn property(&self, key: &str) -> Option<&Value> {
        self.0["properties"].get(key)
    }

    fn is_person(&self, key: &str) -> bool {
        self.property(key).is_some_and(|p| p[witty_schemas::SCOPE] == witty_schemas::SCOPE_PERSON)
    }

    fn is_secret(&self, key: &str) -> bool {
        self.property(key).is_some_and(|p| p["x-witty-secret"] == true || p["writeOnly"] == true)
    }

    /// The defaults of the properties of the server, or of a person, leaving out secrets.
    fn defaults(&self, person: bool) -> BTreeMap<String, Value> {
        let all = self.0["properties"].as_object().into_iter().flatten();
        all.filter(|(k, _)| self.is_person(k) == person && !self.is_secret(k))
            .filter_map(|(k, p)| Some((k.clone(), p.get("default")?.clone())))
            .collect()
    }

    /// Checks values against one half of the schema: the server's, or a person's.
    fn check(&self, person: bool, values: &BTreeMap<String, Value>) -> Result<(), Problem> {
        let (server, mine) = witty_schemas::split_settings(&self.0);
        let v = witty_schemas::compile(if person { &mine } else { &server }).map_err(Problem::mismatch)?;
        match witty_schemas::mismatches(&v, &json!(values)).first() {
            Some(m) => Err(Problem::mismatch(format!("{}: {}", m.pointer, m.message))),
            None => Ok(()),
        }
    }
}

fn no_schema(changed: &BTreeMap<String, Value>) -> Problem {
    let k = changed.keys().next().map_or(String::new(), |k| format!(" ({k})"));
    Problem::mismatch(format!("the module has no settings schema{k}"))
}

fn read_map(c: &Connection, sql: &str, p: impl rusqlite::Params) -> Result<BTreeMap<String, Value>, Failed> {
    let mut q = c.prepare_cached(sql)?;
    let rows = q.query_map(p, |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (k, v) = row?;
        // What was kept was written as JSON by this module, so it reads back.
        out.insert(k, serde_json::from_str(&v).unwrap_or(Value::Null));
    }
    Ok(out)
}

pub(crate) fn server_kept(c: &Connection, module: &str) -> Result<BTreeMap<String, Value>, Failed> {
    read_map(c, "SELECT key, value FROM module_settings WHERE module = ?1", [module])
}

fn person_kept(c: &Connection, module: &str, account: i64) -> Result<BTreeMap<String, Value>, Failed> {
    let sql = "SELECT key, value FROM module_person_settings WHERE module = ?1 AND account_id = ?2";
    read_map(c, sql, params![module, account])
}

/// The settings a module reads: the server's with their defaults, the defaults of what each person sets, and, when
/// the call acts for someone, what they set; and which of them were really set. Secrets are left out.
pub(crate) fn settings(
    c: &Connection,
    module: &str,
    schema: Option<&Schema>,
    person: Option<i64>,
) -> Result<witty_api::host::Settings, Failed> {
    let Some(s) = schema else { return Ok(witty_api::host::Settings::default()) };
    let mut values = s.defaults(true);
    values.extend(s.defaults(false));
    let mut kept = server_kept(c, module)?;
    kept.retain(|k, _| s.property(k).is_some() && !s.is_person(k));
    // That a secret is set is no secret; what it is, only `getSecret` says.
    let set = kept.keys().cloned().collect();
    values.extend(kept.into_iter().filter(|(k, _)| !s.is_secret(k)));
    let (person, person_set) = match person {
        Some(id) => {
            let mut own = person_kept(c, module, id)?;
            own.retain(|k, _| s.is_person(k));
            let (own_set, mut mine) = (own.keys().cloned().collect(), s.defaults(true));
            mine.extend(own);
            (mine, own_set)
        }
        None => Default::default(),
    };
    Ok(witty_api::host::Settings { values, set, person, person_set })
}

/// Changes the server's settings of a module. A null takes a value away, so the default applies again.
pub(crate) fn set_settings(
    tx: &Transaction<'_>,
    module: &str,
    schema: Option<&Schema>,
    changed: &BTreeMap<String, Value>,
    by: Option<&Actor>,
) -> Result<(), Failed> {
    if changed.is_empty() {
        return Ok(());
    }
    let s = schema.ok_or_else(|| no_schema(changed))?;
    for k in changed.keys() {
        if s.property(k).is_none() {
            return Err(Problem::mismatch(format!("{k} isn't one of the module's settings")).into());
        }
        if s.is_person(k) {
            return Err(Problem::mismatch(format!(
                "{k} is a setting each person sets for themselves, not the server's"
            ))
            .into());
        }
    }
    let mut all = server_kept(tx, module)?;
    all.retain(|k, _| s.property(k).is_some() && !s.is_person(k));
    write(&mut all, changed);
    s.check(false, &all)?;
    for (k, v) in changed {
        if v.is_null() {
            tx.execute("DELETE FROM module_settings WHERE module = ?1 AND key = ?2", params![module, k])?;
        } else {
            tx.execute(
                "INSERT INTO module_settings (module, key, value, secret) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (module, key) DO UPDATE SET value = ?3, secret = ?4",
                params![module, k, v.to_string(), s.is_secret(k)],
            )?;
        }
        if let Some(by) = by.filter(|_| s.is_secret(k)) {
            note(tx, module, if v.is_null() { "secret-removed" } else { "secret-set" }, None, by, Some(k))?;
        }
    }
    Ok(())
}

/// Changes what a person set for themselves. A null takes a value away, so the default applies again.
pub(crate) fn set_person_settings(
    tx: &Transaction<'_>,
    module: &str,
    schema: Option<&Schema>,
    account: i64,
    changed: &BTreeMap<String, Value>,
) -> Result<(), Failed> {
    if changed.is_empty() {
        return Ok(());
    }
    let s = schema.ok_or_else(|| no_schema(changed))?;
    if let Some(k) = changed.keys().find(|k| !s.is_person(k)) {
        let how = if s.property(k).is_some() {
            "is a setting of the server's, not a person's"
        } else {
            "isn't one of the module's settings"
        };
        return Err(Problem::mismatch(format!("{k} {how}")).into());
    }
    let mut own = person_kept(tx, module, account)?;
    own.retain(|k, _| s.is_person(k));
    write(&mut own, changed);
    s.check(true, &own)?;
    for (k, v) in changed {
        if v.is_null() {
            let sql = "DELETE FROM module_person_settings WHERE module = ?1 AND account_id = ?2 AND key = ?3";
            tx.execute(sql, params![module, account, k])?;
        } else {
            tx.execute(
                "INSERT INTO module_person_settings (module, account_id, key, value) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (module, account_id, key) DO UPDATE SET value = ?4",
                params![module, account, k, v.to_string()],
            )?;
        }
    }
    Ok(())
}

fn write(all: &mut BTreeMap<String, Value>, changed: &BTreeMap<String, Value>) {
    for (k, v) in changed {
        if v.is_null() {
            all.remove(k);
        } else {
            all.insert(k.clone(), v.clone());
        }
    }
}

/// Keeps the secrets among these out of the log from now on.
pub(crate) fn hide_secrets(schema: Option<&Schema>, changed: &BTreeMap<String, Value>) {
    let secrets = changed.iter().filter(|(k, _)| schema.is_some_and(|s| s.is_secret(k)));
    secrets.filter_map(|(_, v)| v.as_str()).for_each(wms_log::redact::hold_secret);
}

/// Keeps the secrets that modules were given before out of the log, as the server starts.
pub(crate) fn hide_kept(c: &Connection) -> Result<(), Error> {
    let mut q = c.prepare("SELECT value FROM module_settings WHERE secret")?;
    for value in q.query_map([], |r| r.get::<_, String>(0))? {
        if let Ok(Value::String(secret)) = serde_json::from_str(&value?) {
            wms_log::redact::hold_secret(&secret);
        }
    }
    // A person's own are marked only by their names here.
    let mut q = c.prepare("SELECT key, value FROM module_person_settings")?;
    for row in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (key, value) = row?;
        if wms_log::redact::secret_key(&key)
            && let Ok(Value::String(secret)) = serde_json::from_str(&value)
        {
            wms_log::redact::hold_secret(&secret);
        }
    }
    Ok(())
}

/// A secret an administrator entered: a setting the schema marks secret. Anything else isn't a secret.
pub(crate) fn secret(c: &Connection, module: &str, schema: Option<&Schema>, name: &str) -> Result<String, Failed> {
    let missing = || Problem::new(404, "WM4001", "It isn't there", format!("there is no secret {name:?}"));
    if !schema.is_some_and(|s| s.is_secret(name)) {
        return Err(missing().into());
    }
    let sql = "SELECT value FROM module_settings WHERE module = ?1 AND key = ?2";
    let kept: Option<String> = c.query_row(sql, params![module, name], |r| r.get(0)).optional()?;
    let value: Value = serde_json::from_str(&kept.ok_or_else(missing)?).unwrap_or(Value::Null);
    Ok(match value {
        Value::String(s) => s,
        other => other.to_string(),
    })
}

/// Checks a key of the store.
pub(crate) fn key_fits(key: &str) -> Result<(), Problem> {
    if key.is_empty() || key.len() > MOST_KEY || key.chars().any(char::is_control) {
        return Err(Problem::mismatch(format!("a store key is 1 to {MOST_KEY} bytes, without control characters")));
    }
    Ok(())
}

fn entry(r: &rusqlite::Row<'_>) -> rusqlite::Result<StoreValue> {
    let value: String = r.get(1)?;
    Ok(StoreValue { key: r.get(0)?, value: serde_json::from_str(&value).unwrap_or(Value::Null), version: r.get(2)? })
}

/// The store's entries whose keys start with `prefix`, in the order of their keys, a page at a time. The cursor is
/// the last key of the page before.
pub(crate) fn list(c: &Connection, module: &str, prefix: &str, cursor: &str) -> Result<StoreList, Failed> {
    let mut q = c.prepare_cached(
        "SELECT key, value, version FROM module_store
         WHERE module = ?1 AND key > ?2 AND substr(key, 1, length(?3)) = ?3 ORDER BY key LIMIT ?4",
    )?;
    let rows = q.query_map(params![module, cursor, prefix, (PAGE + 1) as i64], entry)?;
    let mut entries = rows.collect::<Result<Vec<_>, _>>()?;
    let next = (entries.len() > PAGE).then(|| {
        entries.truncate(PAGE);
        entries.last().map(|e| e.key.clone()).unwrap_or_default()
    });
    Ok(StoreList { entries, next })
}

/// One entry of the store.
pub(crate) fn get(c: &Connection, module: &str, key: &str) -> Result<StoreValue, Failed> {
    let sql = "SELECT key, value, version FROM module_store WHERE module = ?1 AND key = ?2";
    let found = c.query_row(sql, params![module, key], entry).optional()?;
    found
        .ok_or_else(|| Problem::new(404, "WM4001", "It isn't there", format!("there is no store entry {key:?}")).into())
}

fn full(what: String) -> Problem {
    Problem::new(413, "WM3003", "The module's store is full", what).fix("Remove entries the module no longer needs.")
}

/// Writes an entry; with `if_match`, only if its version is still that (0 for one that isn't there).
pub(crate) fn put(
    tx: &Transaction<'_>,
    module: &str,
    key: &str,
    if_match: Option<&str>,
    value: &Value,
) -> Result<StoreValue, Failed> {
    let text = value.to_string();
    if text.len() > MOST_VALUE {
        let what = format!("a value is at most {MOST_VALUE} bytes as JSON, and this one is {}", text.len());
        return Err(Problem::new(413, "WM3003", "The value is too large", what).into());
    }
    let sql = "SELECT version, length(CAST(key AS BLOB)) + length(CAST(value AS BLOB)) FROM module_store
               WHERE module = ?1 AND key = ?2";
    let old: Option<(i64, i64)> = tx.query_row(sql, params![module, key], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let now = old.map_or(0, |o| o.0);
    if let Some(want) = if_match.filter(|w| w.trim().trim_matches('"') != now.to_string()) {
        let what = format!("{key} is at version {now}, not {want}");
        return Err(Problem::new(412, "WM4002", "It changed in the meantime", what).into());
    }
    let sql = "SELECT count(*), coalesce(sum(length(CAST(key AS BLOB)) + length(CAST(value AS BLOB))), 0)
               FROM module_store WHERE module = ?1";
    let (count, bytes): (i64, i64) = tx.query_row(sql, [module], |r| Ok((r.get(0)?, r.get(1)?)))?;
    if old.is_none() && count >= MOST_KEYS {
        return Err(full(format!("a module keeps at most {MOST_KEYS} keys")).into());
    }
    let after = bytes - old.map_or(0, |o| o.1) + (key.len() + text.len()) as i64;
    if after > MOST_BYTES {
        return Err(full(format!("a module keeps at most {MOST_BYTES} bytes of keys and values")).into());
    }
    tx.execute(
        "INSERT INTO module_store (module, key, value, version) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (module, key) DO UPDATE SET value = ?3, version = ?4",
        params![module, key, text, now + 1],
    )?;
    Ok(StoreValue { key: key.into(), value: value.clone(), version: now + 1 })
}

/// Removes an entry. One that isn't there is no error.
pub(crate) fn delete(tx: &Transaction<'_>, module: &str, key: &str) -> Result<(), Failed> {
    tx.execute("DELETE FROM module_store WHERE module = ?1 AND key = ?2", params![module, key])?;
    Ok(())
}

/// Half of a module's settings, the server's or one person's: every value, defaults included and secrets left out, and
/// which are set, secrets included.
pub(crate) fn half(
    c: &Connection,
    module: &str,
    s: &Schema,
    account: Option<i64>,
) -> Result<(BTreeMap<String, Value>, Vec<String>), Failed> {
    let mut kept = match account {
        Some(a) => person_kept(c, module, a)?,
        None => server_kept(c, module)?,
    };
    // A setting an older version had isn't one any more.
    kept.retain(|k, _| s.property(k).is_some() && s.is_person(k) == account.is_some());
    let set = kept.keys().cloned().collect();
    let mut values = s.defaults(account.is_some());
    values.extend(kept.into_iter().filter(|(k, _)| !s.is_secret(k)));
    Ok((values, set))
}

const PERSON_BYTES: &str = "SELECT coalesce(sum(length(CAST(key AS BLOB)) + length(CAST(value AS BLOB))), 0)
     FROM module_person_store WHERE module = ?1 AND account_id = ?2";

/// The keys a person keeps for a module, and the bytes they and their values take.
pub(crate) fn person_keys(c: &Connection, module: &str, account: i64) -> Result<(Vec<String>, i64), Failed> {
    let sql = "SELECT key FROM module_person_store WHERE module = ?1 AND account_id = ?2 ORDER BY key";
    let mut q = c.prepare_cached(sql)?;
    let keys = q.query_map(params![module, account], |r| r.get(0))?.collect::<Result<_, _>>()?;
    Ok((keys, c.query_row(PERSON_BYTES, params![module, account], |r| r.get(0))?))
}

/// A value a person keeps for a module, as JSON.
pub(crate) fn person_value(c: &Connection, module: &str, account: i64, key: &str) -> Result<String, Failed> {
    let sql = "SELECT value FROM module_person_store WHERE module = ?1 AND account_id = ?2 AND key = ?3";
    let found = c.query_row(sql, params![module, account, key], |r| r.get(0)).optional()?;
    found.ok_or_else(|| Problem::new(404, "WM4001", "It isn't there", format!("nothing is kept as {key:?}")).into())
}

/// Keeps a value for a person. A module keeps at most [`MOST_BYTES`] for each.
pub(crate) fn put_person_value(
    tx: &Transaction<'_>,
    module: &str,
    account: i64,
    key: &str,
    value: &Value,
) -> Result<(), Failed> {
    let text = value.to_string();
    if text.len() > MOST_VALUE {
        let what = format!("a value is at most {MOST_VALUE} bytes as JSON, and this one is {}", text.len());
        return Err(Problem::new(413, "WM3003", "The value is too large", what).into());
    }
    tx.execute(
        "INSERT INTO module_person_store (module, account_id, key, value) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (module, account_id, key) DO UPDATE SET value = ?4",
        params![module, account, key, text],
    )?;
    let bytes: i64 = tx.query_row(PERSON_BYTES, params![module, account], |r| r.get(0))?;
    if bytes > MOST_BYTES {
        // The whole change is taken back with the error.
        let what = format!("a module keeps at most {MOST_BYTES} bytes for each person");
        let full = Problem::new(409, "WM4021", "The view's storage is full", what);
        return Err(full.fix("Remove what the view no longer needs.").into());
    }
    Ok(())
}

/// Removes a value a person keeps. One that isn't there is no error.
pub(crate) fn remove_person_value(tx: &Transaction<'_>, module: &str, account: i64, key: &str) -> Result<(), Failed> {
    let sql = "DELETE FROM module_person_store WHERE module = ?1 AND account_id = ?2 AND key = ?3";
    tx.execute(sql, params![module, account, key])?;
    Ok(())
}
