// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Search over titles and the people in them, with FTS5. Accents are folded by the tokenizer.

use wms_db::rusqlite::{self, Connection, params};

/// Turns what someone typed into an FTS5 query: every word must match, the last as a prefix, so results come while
/// typing. Quotes and operators are taken as plain words. None when there is nothing to look for.
pub fn fts_query(typed: &str) -> Option<String> {
    let words: Vec<String> = typed
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(16)
        .map(|w| format!("\"{}\"", w.replace('"', "")))
        .collect();
    let (last, rest) = words.split_last()?;
    let mut query = rest.join(" ");
    if !query.is_empty() {
        query.push(' ');
    }
    query.push_str(last);
    query.push('*');
    Some(query)
}

/// Puts a title into the search index again, from what the database says now.
#[allow(dead_code, reason = "called by scans")]
pub(crate) fn index(c: &Connection, item: i64) -> Result<(), rusqlite::Error> {
    c.execute("DELETE FROM items_search WHERE rowid = ?1", [item])?;
    let row = c.query_row(
        "SELECT i.title, coalesce(i.original_title, ''),
           coalesce((SELECT group_concat(p.name, ' ') FROM credits cr JOIN people p ON p.id = cr.person_id
                     WHERE cr.item_id = i.id AND cr.position < 20), '')
           || ' ' || coalesce(i.artist, '') || ' ' || coalesce(i.album_artist, '')
         FROM items i WHERE i.id = ?1",
        [item],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)),
    );
    match row {
        Ok((title, original, people)) => {
            c.execute(
                "INSERT INTO items_search (rowid, title, original_title, people) VALUES (?1, ?2, ?3, ?4)",
                params![item, title, original, people],
            )?;
            Ok(())
        }
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Fills the whole search index again from the titles and the people credited in them. A backup doesn't carry the
/// index (it is made of several tables, and is quick to make again), so a restore calls this once the rows are in.
pub(crate) fn rebuild(c: &Connection) -> Result<(), rusqlite::Error> {
    c.execute("DELETE FROM items_search", [])?;
    let ids: Vec<i64> = c.prepare("SELECT id FROM items")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    for id in ids {
        index(c, id)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_words_become_a_safe_query() {
        assert_eq!(fts_query("paper lan").as_deref(), Some("\"paper\" \"lan\"*"));
        assert_eq!(fts_query("\"a\" OR b*").as_deref(), Some("\"a\" \"OR\" \"b\"*"));
        assert_eq!(fts_query("  -- "), None);
    }
}
