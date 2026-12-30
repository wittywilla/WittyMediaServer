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

/// A search that finds fewer titles than this is also tried with the closest words the index knows.
pub(crate) const FEW: usize = 3;

/// The most words tried in place of one.
const MOST_ALIKE: usize = 6;

/// What was typed, with the words the index doesn't know put right.
pub(crate) struct Respelled {
    /// The FTS5 query: every word, or one of those like it.
    pub(crate) query: String,
    /// The words as they were most likely meant, in small letters.
    pub(crate) words: String,
}

/// The words of a search as they are compared: in small letters, without what stands between them.
pub(crate) fn words_of(typed: &str) -> Vec<String> {
    typed.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).take(16).map(str::to_lowercase).collect()
}

/// How many letters of a word may be wrong: one in a word of four to seven, two in a longer one, none in a short one or
/// a number.
fn slack(word: &str) -> usize {
    match word.chars().count() {
        _ if word.chars().all(|c| c.is_ascii_digit()) => 0,
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    }
}

/// The same search with each word that no title or person has replaced by the closest words some have. A letter wrong,
/// missing, extra or swapped with its neighbour counts as one. None when there is nothing to put right. Only the words
/// change: who may see what stays with the query the words go into.
pub(crate) fn respelled(c: &Connection, typed: &str) -> Result<Option<Respelled>, rusqlite::Error> {
    let words = words_of(typed);
    let mut parts = Vec::with_capacity(words.len());
    let mut meant = Vec::with_capacity(words.len());
    let mut changed = false;
    for (at, word) in words.iter().enumerate() {
        // The last word is still being typed: it may be the start of one.
        let star = if at + 1 == words.len() { "*" } else { "" };
        let known: bool = c.query_row(
            "SELECT EXISTS (SELECT 1 FROM items_search WHERE items_search MATCH ?1)",
            [format!("\"{word}\"{star}")],
            |r| r.get(0),
        )?;
        let alike = if known || slack(word) == 0 { Vec::new() } else { alike(c, word)? };
        if let Some(first) = alike.first() {
            changed = true;
            meant.push(first.clone());
            let any: Vec<String> = alike.iter().map(|w| format!("\"{w}\"{star}")).collect();
            parts.push(format!("({})", any.join(" OR ")));
        } else {
            meant.push(word.clone());
            parts.push(format!("\"{word}\"{star}"));
        }
    }
    Ok(changed.then(|| Respelled { query: parts.join(" AND "), words: meant.join(" ") }))
}

/// The words of the index closest to this one, those of the most titles first. Empty when none is close enough.
fn alike(c: &Connection, word: &str) -> Result<Vec<String>, rusqlite::Error> {
    // A view of the index's own words, made where only this connection sees it.
    c.execute_batch("CREATE VIRTUAL TABLE IF NOT EXISTS temp.search_words USING fts5vocab(main, items_search, row)")?;
    let (letters, slack) = (word.chars().count(), slack(word));
    let mut read = c.prepare_cached("SELECT term, doc FROM temp.search_words WHERE length(term) BETWEEN ?1 AND ?2")?;
    let mut rows = read.query([letters - slack, letters + slack].map(|n| i64::try_from(n).unwrap_or(i64::MAX)))?;
    let mut found: Vec<(usize, i64, String)> = Vec::new();
    let mut closest = slack;
    while let Some(row) = rows.next()? {
        let term: String = row.get(0)?;
        let apart = strsim::osa_distance(word, &term);
        if apart <= closest && term.chars().all(char::is_alphanumeric) {
            closest = apart;
            found.push((apart, row.get(1)?, term));
        }
    }
    found.retain(|(apart, _, _)| *apart == closest);
    found.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.cmp(&b.2)));
    Ok(found.into_iter().take(MOST_ALIKE).map(|(_, _, term)| term).collect())
}

/// Puts a title into the search index again, from what the database says now.
pub(crate) fn index(c: &Connection, item: i64) -> Result<(), rusqlite::Error> {
    c.execute("DELETE FROM items_search WHERE rowid = ?1", [item])?;
    let row = c.query_row(
        "SELECT i.title, coalesce(i.original_title, ''), i.extra,
           coalesce((SELECT group_concat(p.name, ' ') FROM credits cr JOIN people p ON p.id = cr.person_id
                     WHERE cr.item_id = i.id AND cr.position < 20), '')
           || ' ' || coalesce(i.artist, '') || ' ' || coalesce(i.album_artist, '')
         FROM items i WHERE i.id = ?1",
        [item],
        |r| {
            // The names in other languages are found where the original one is.
            let others = crate::other_titles::for_search(&r.get::<_, Option<String>>(2)?.unwrap_or_default());
            let original: String = r.get(1)?;
            Ok((r.get::<_, String>(0)?, format!("{original} {others}").trim().to_owned(), r.get::<_, String>(3)?))
        },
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
