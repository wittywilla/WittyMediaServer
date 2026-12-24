// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The content ratings modules give their items. One is kept as a film's is, in `content_rating` and `min_age`, which
//! every age limit looks at, and beside them as the module said it, so that nothing that writes the title again loses
//! it. It makes what a service or a file says stricter, and never looser. A rating an administrator chose stands over it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use wms_core::{MediaKind, UNKNOWN_AGE};
use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{Error, Library};

type Sql<T> = wms_db::rusqlite::Result<T>;

/// Where an item keeps the rating its module gave it.
pub(crate) const MODULE_RATING: &str = "moduleRating";

/// Where an item keeps what else says something of its rating, while its module's stands.
pub(crate) const OTHER_RATING: &str = "otherRating";

/// The name the certificate has among a title's fields, their sources and their locks.
pub(crate) const FIELD: &str = "contentRating";

/// A rating as a module gave it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ModuleRating {
    /// The system, such as `us-tv`, `pegi` or `age`.
    pub system: String,
    /// The rating in it.
    pub value: String,
    /// Whether it was given to the item itself, or to its file. One given with the whole set of a library's entries
    /// goes when the next set has none.
    #[serde(default)]
    pub own: bool,
}

/// Looks again at the ratings whose age was never known, at each start: those from before such a title was kept from
/// people with an age limit, and those a newer server knows.
pub(crate) fn settle_unknown(c: &Connection, country: &str) -> Result<(), Error> {
    const HERE: &str =
        "content_rating <> '' AND (min_age IS NULL OR min_age = ?1) AND extra ->> '$.moduleRating' IS NULL";
    let ratings: Vec<String> = c
        .prepare(&format!("SELECT DISTINCT content_rating FROM items WHERE {HERE}"))?
        .query_map([UNKNOWN_AGE], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let mut set = c.prepare(&format!("UPDATE items SET min_age = ?2 WHERE content_rating = ?3 AND {HERE}"))?;
    for rating in ratings {
        set.execute(params![UNKNOWN_AGE, wms_core::ratings::kept_age(&rating, Some(country)), rating])?;
    }
    Ok(())
}

impl ModuleRating {
    /// The rating an item keeps. One that can't be read is one nobody knows, never none.
    pub(crate) fn of(extra: &Map<String, Value>) -> Option<ModuleRating> {
        let kept = extra.get(MODULE_RATING).filter(|v| !v.is_null())?;
        Some(serde_json::from_value(kept.clone()).unwrap_or_default())
    }

    /// The youngest age it is for, as `min_age` keeps it: [`UNKNOWN_AGE`] for one we don't know.
    pub(crate) fn age(&self) -> i64 {
        wms_core::rated(&self.system, &self.value).1.map_or(UNKNOWN_AGE, i64::from)
    }

    /// The kind of title whose limit it is held to, when it says one.
    pub(crate) fn kind(&self) -> Option<&'static str> {
        let (kind, _) = wms_core::rated(&self.system, &self.value);
        (kind != MediaKind::Other).then(|| kind.as_str())
    }
}

/// A rating an item has from somewhere else than its module: a service, or a file beside it. A module makes it stricter
/// and never looser, so it is kept while the module's stands.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Other {
    /// Its words.
    pub value: Option<String>,
    /// The youngest age it is for.
    pub age: Option<i64>,
    /// The kind of title whose limit it is held to, when it says one.
    pub kind: Option<String>,
    /// Where it is from.
    pub source: Option<String>,
}

impl Other {
    pub(crate) fn of(extra: &Map<String, Value>) -> Option<Other> {
        serde_json::from_value(extra.get(OTHER_RATING)?.clone()).ok().flatten()
    }
}

/// The rating that holds of a module's and another: the stricter one, and of two alike the module's.
pub(crate) fn in_force(module: &ModuleRating, other: Option<&Other>) -> Other {
    match other {
        Some(o) if o.age > Some(module.age()) => o.clone(),
        _ => Other {
            value: Some(module.value.clone()),
            age: Some(module.age()),
            kind: module.kind().map(str::to_owned),
            source: None,
        },
    }
}

/// Rates an item by its module and by what else says something of it.
fn hold(c: &Connection, id: i64, now: &Has, module: &ModuleRating, other: Option<Other>) -> Sql<()> {
    let holds = in_force(module, other.as_ref());
    let same = (&now.words, now.age, &now.kind) == (&holds.value, holds.age, &holds.kind);
    if same && now.rating.as_ref() == Some(module) && now.other == other {
        return Ok(());
    }
    c.prepare_cached(
        "UPDATE items SET content_rating = ?2, min_age = ?3, updated_at = ?7,
           extra = json_set(json_patch(extra, json_object('ratedAs', ?4)),
             '$.moduleRating', json(?5), '$.otherRating', json(?6)) WHERE id = ?1",
    )?
    .execute(params![
        id,
        holds.value,
        holds.age,
        holds.kind,
        serde_json::json!(module).to_string(),
        serde_json::json!(other).to_string(),
        crate::now()
    ])?;
    Ok(())
}

/// Whether an administrator chose the rating of an item with these sources and locks, or fixed the one it had.
pub(crate) fn chosen(sources: &str, locks: &str) -> bool {
    let sources: BTreeMap<String, String> = serde_json::from_str(sources).unwrap_or_default();
    let locks: Vec<String> = serde_json::from_str(locks).unwrap_or_default();
    sources.get(FIELD).is_some_and(|s| s == "you") || locks.iter().any(|l| l == FIELD)
}

/// What an item has of a rating.
struct Has {
    rating: Option<ModuleRating>,
    chosen: bool,
    words: Option<String>,
    age: Option<i64>,
    kind: Option<String>,
    source: Option<String>,
    /// What else says something of it, as it was kept.
    other: Option<Other>,
}

impl Has {
    fn read(extra: &Map<String, Value>, sources: &str, locks: &str, words: Option<String>, age: Option<i64>) -> Has {
        let of = serde_json::from_str::<BTreeMap<String, String>>(sources).unwrap_or_default().remove(FIELD);
        Has {
            rating: ModuleRating::of(extra),
            chosen: chosen(sources, locks),
            words,
            age,
            kind: extra.get("ratedAs").and_then(Value::as_str).map(str::to_owned),
            source: of,
            other: Other::of(extra),
        }
    }

    /// What something else than the module says of it.
    fn elsewhere(&self) -> Option<Other> {
        let modules =
            self.rating.as_ref().is_some_and(|r| (&self.words, self.age) == (&Some(r.value.clone()), Some(r.age())));
        if modules {
            return self.other.clone();
        }
        let now =
            Other { value: self.words.clone(), age: self.age, kind: self.kind.clone(), source: self.source.clone() };
        (now.value.is_some() || now.age.is_some()).then_some(now)
    }
}

/// What something else than its module says of the rating of an item with this `extra`, these sources and this rating.
pub(crate) fn elsewhere(extra: &str, sources: &str, words: Option<String>, age: Option<i64>) -> Option<Other> {
    Has::read(&serde_json::from_str(extra).unwrap_or_default(), sources, "", words, age).elsewhere()
}

/// The stricter of two.
fn stricter(a: Option<Other>, b: Option<Other>) -> Option<Other> {
    if b.as_ref().and_then(|b| b.age) > a.as_ref().and_then(|a| a.age) { b } else { a.or(b) }
}

fn has(c: &Connection, id: i64) -> Sql<Option<Has>> {
    let sql = "SELECT extra, sources, locks, content_rating, min_age FROM items WHERE id = ?1";
    let row = |r: &wms_db::rusqlite::Row<'_>| {
        let extra: Map<String, Value> = serde_json::from_str(&r.get::<_, String>(0)?).unwrap_or_default();
        Ok(Has::read(&extra, &r.get::<_, String>(1)?, &r.get::<_, String>(2)?, r.get(3)?, r.get(4)?))
    };
    c.prepare_cached(sql)?.query_row([id], row).optional()
}

/// Rates an item as its module says, unless something else is stricter: then that holds, and the module's is kept.
///
/// # Errors
/// [`Error::Fixed`] when an administrator chose the rating.
pub(crate) fn rate(c: &Connection, id: i64, system: &str, value: &str) -> Result<(), Error> {
    let now = has(c, id)?.ok_or(Error::NotFound)?;
    if now.chosen {
        return Err(Error::Fixed("Someone chose this title's rating."));
    }
    let rating = ModuleRating { system: system.to_owned(), value: value.to_owned(), own: true };
    hold(c, id, &now, &rating, now.elsewhere())?;
    // An item made again of the same file is rated as it was last.
    c.prepare_cached(
        "UPDATE file_ratings SET system = ?2, value = ?3
         WHERE path IN (SELECT path FROM media_files WHERE item_id = ?1)",
    )?
    .execute(params![id, system, value])?;
    Ok(())
}

/// Gives an item the ratings of its files that it wasn't given yet, and puts back the rating its module gave it when
/// what was written since changed it. Of several the strictest holds, and none makes an item less strict.
pub(crate) fn keep(c: &Connection, id: i64) -> Result<(), Error> {
    let of_files: Vec<(ModuleRating, bool)> = c
        .prepare_cached(
            "SELECT r.system, r.value, r.item_id IS ?1 FROM file_ratings r JOIN media_files m ON m.path = r.path
             WHERE m.item_id = ?1",
        )?
        .query_map([id], |r| Ok((ModuleRating { system: r.get(0)?, value: r.get(1)?, own: true }, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    let Some(now) = has(c, id)? else { return Ok(()) };
    if of_files.is_empty() && now.rating.is_none() {
        return Ok(());
    }
    if !now.chosen {
        let is_rated = now.rating.is_some();
        let new = of_files.into_iter().filter(|(_, given)| !is_rated || !given).map(|(r, _)| r);
        let strictest = new.chain(now.rating.clone()).max_by_key(ModuleRating::age);
        if let Some(r) = strictest {
            hold(c, id, &now, &r, now.elsewhere())?;
        }
    }
    c.prepare_cached(
        "UPDATE file_ratings SET item_id = ?1 WHERE path IN (SELECT path FROM media_files WHERE item_id = ?1)",
    )?
    .execute([id])?;
    Ok(())
}

/// Gives an item the rating of another that becomes part of it, when that is stricter.
pub(crate) fn take_over(c: &Connection, id: i64, other: i64) -> Sql<()> {
    let (Some(now), Some(other)) = (has(c, id)?, has(c, other)?) else { return Ok(()) };
    match other.rating.clone().filter(|r| !now.chosen && Some(r.age()) > now.age) {
        Some(r) => hold(c, id, &now, &r, now.elsewhere()),
        None => Ok(()),
    }
}

/// Gives a module's entry the limit of the item whose file it takes in. One an administrator chose goes with the file
/// whatever the entry says. What a module said of the file goes when the entry has a rating of its own (`is_rated`), and
/// what something else says stays, as one that is only made stricter.
pub(crate) fn take_in(c: &Connection, entry: i64, other: i64, is_rated: bool) -> Sql<()> {
    let (Some(now), Some(other_has)) = (has(c, entry)?, has(c, other)?) else { return Ok(()) };
    let more = (other_has.age, other_has.words.is_some()) > (now.age, now.words.is_some());
    if now.chosen {
        return Ok(());
    }
    if let (true, false, Some(own)) = (is_rated, other_has.chosen, &now.rating) {
        return hold(c, entry, &now, own, stricter(now.elsewhere(), other_has.elsewhere()));
    }
    if !other_has.chosen && !more {
        return Ok(());
    }
    c.prepare_cached(
        "UPDATE items SET content_rating = o.content_rating, min_age = o.min_age,
           extra = json_patch(items.extra, json_object('ratedAs', o.extra ->> '$.ratedAs',
             'moduleRating', json(o.extra -> '$.moduleRating'), 'otherRating', json(o.extra -> '$.otherRating'))),
           sources = CASE WHEN ?3 THEN json_set(items.sources, '$.contentRating', 'you') ELSE items.sources END
         FROM (SELECT content_rating, min_age, extra FROM items WHERE id = ?2) o WHERE items.id = ?1",
    )?
    .execute(params![entry, other, other_has.chosen])?;
    Ok(())
}

/// Keeps an item's limit for a file that is about to be no longer its, so that the item it is next has it too.
pub(crate) fn let_go(c: &Connection, id: i64, path: &str) -> Sql<()> {
    let Some(now) = has(c, id)? else { return Ok(()) };
    let age = now.age;
    let limit = match (now.rating.filter(|r| Some(r.age()) == age), age) {
        (Some(r), _) => r,
        // Not a module's: the age says as much. One nobody knows stays one nobody knows.
        (None, Some(age)) if age < UNKNOWN_AGE => {
            ModuleRating { system: "age".into(), value: age.to_string(), own: true }
        }
        (None, Some(_)) => ModuleRating { system: String::new(), value: now.words.unwrap_or_default(), own: true },
        (None, None) => return Ok(()),
    };
    c.prepare_cached(
        "INSERT INTO file_ratings (path, system, value) VALUES (?1, ?2, ?3)
         ON CONFLICT (path) DO UPDATE SET system = ?2, value = ?3, item_id = NULL",
    )?
    .execute(params![path, limit.system, limit.value])?;
    Ok(())
}

impl Library {
    /// Keeps the rating a module gives a file it is about to write, for the item a scan will make of it. None: it has
    /// none, whatever a file of this name had before.
    pub async fn rate_file(&self, path: String, rating: Option<(String, String)>) -> Result<(), Error> {
        self.db
            .write(move |tx| {
                match rating {
                    Some((system, value)) => tx.execute(
                        "INSERT INTO file_ratings (path, system, value) VALUES (?1, ?2, ?3)
                         ON CONFLICT (path) DO UPDATE SET system = ?2, value = ?3, item_id = NULL",
                        params![path, system, value],
                    )?,
                    None => tx.execute("DELETE FROM file_ratings WHERE path = ?1", [path])?,
                };
                Ok(())
            })
            .await
    }
}
