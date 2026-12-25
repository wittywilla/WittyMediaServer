// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Categories: a library's genres, with the different spellings of one brought together. An administrator can rename one,
//! hide it, fold it into another, choose its picture and put them in order. What titles say of their genres never
//! changes.

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap, HashSet};

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension, params};
use wms_pictures::logos::brand_key;

use crate::facets::{Fact, facts};
use crate::{Error, Library};

/// The most pictures a category offers.
const PICTURES: usize = 12;

/// One category of a library.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Category {
    /// What changes name it by.
    pub key: String,
    /// Its name, which the genre filter takes.
    pub name: String,
    /// How many titles are in it.
    pub count: i64,
    /// Whether it is left off the library's page.
    pub hidden: bool,
    /// Its place, from 1. 0 for one that was never placed: those follow by size.
    pub position: i64,
    /// The keys of the categories folded into it.
    pub merged: Vec<String>,
    /// Pictures to draw it with, for getPicture: the one that was chosen, then its best scored titles'.
    pub pictures: Vec<String>,
}

/// A change to one category. What is left out stays.
#[derive(Debug, Clone, Default)]
pub struct CategoryChange {
    /// Which one.
    pub key: String,
    /// Another name. Empty gives its own back.
    pub name: Option<String>,
    /// Leave it off the library's page.
    pub hidden: Option<bool>,
    /// Fold it into the category with this key. Empty takes it out again.
    pub merge_into: Option<String>,
    /// The title whose picture it shows. 0 for the best scored.
    pub art_item: Option<i64>,
}

#[derive(Debug, Clone, Default)]
struct Override {
    name: String,
    hidden: bool,
    position: i64,
    merged: String,
    art: Option<i64>,
}

/// What a library's categories were changed to.
#[derive(Default)]
pub(crate) struct Arranged(HashMap<String, Override>);

/// Services write one genre differently, and some put two in one.
fn plain_names(raw: &str) -> Vec<String> {
    let lower = raw.trim().to_lowercase();
    let names: &[&str] = match lower.as_str() {
        "sci-fi" | "sci fi" | "scifi" | "science-fiction" | "science fiction film" => &["Science Fiction"],
        "sci-fi & fantasy" | "science fiction & fantasy" => &["Science Fiction", "Fantasy"],
        "action & adventure" | "action/adventure" => &["Action", "Adventure"],
        "war & politics" => &["War", "Politics"],
        "children" | "children's" | "childrens" => &["Kids"],
        "animated" | "computer-animated" | "computer animated" | "cartoon" => &["Animation"],
        "documentaries" | "docu" => &["Documentary"],
        "rom-com" | "romcom" => &["Romantic Comedy"],
        "suspense" => &["Thriller"],
        _ => &[],
    };
    if !names.is_empty() {
        return names.iter().map(|n| (*n).to_owned()).collect();
    }
    if let Some(short) = lower.strip_suffix(" film") {
        return vec![capitals(short)];
    }
    // A name all in small letters gets its capitals; any other is as it was written.
    vec![if raw.trim() == lower { capitals(&lower) } else { raw.trim().to_owned() }]
}

pub(crate) fn capitals(words: &str) -> String {
    let word = |w: &str| {
        let mut chars = w.chars();
        chars.next().map(|c| c.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default()
    };
    words.split_whitespace().map(word).collect::<Vec<_>>().join(" ")
}

impl Arranged {
    /// What was changed in a library. Over every library at once nothing is.
    pub(crate) fn read(c: &Connection, library: Option<i64>) -> Result<Arranged, Error> {
        let Some(library) = library else { return Ok(Arranged::default()) };
        let mut stmt = c.prepare_cached(
            "SELECT key, name, hidden, position, merged_into, art_item FROM library_categories WHERE library_id = ?1",
        )?;
        let rows = stmt.query_map([library], |r| {
            let change =
                Override { name: r.get(1)?, hidden: r.get(2)?, position: r.get(3)?, merged: r.get(4)?, art: r.get(5)? };
            Ok((r.get(0)?, change))
        })?;
        Ok(Arranged(rows.collect::<Result<_, _>>()?))
    }

    /// The categories a genre belongs to, as (key, name).
    fn of(&self, raw: &str) -> Vec<(String, String)> {
        plain_names(raw)
            .into_iter()
            .filter_map(|mut name| {
                let mut key = brand_key(&name);
                // A category folded into another can itself be folded into a third, but never round in a circle.
                for _ in 0..8 {
                    let Some(into) = self.0.get(&key).map(|o| o.merged.clone()).filter(|m| !m.is_empty()) else {
                        break;
                    };
                    name = capitals(&into);
                    key = into;
                }
                if let Some(o) = self.0.get(&key).filter(|o| !o.name.is_empty()) {
                    name = o.name.clone();
                }
                (!key.is_empty()).then_some((key, name))
            })
            .collect()
    }

    /// The categories a title with these genres is in, each once.
    pub(crate) fn categories(&self, genres: &[String]) -> Vec<(String, String)> {
        let mut seen = HashSet::new();
        genres.iter().flat_map(|g| self.of(g)).filter(|(key, _)| seen.insert(key.clone())).collect()
    }

    /// The genres titles use that a category's name stands for, of all these: "Science Fiction" finds "Sci-Fi" too. A
    /// name that is no category's is a genre as a title writes it, and stands for the category that is in.
    pub(crate) fn spellings(&self, name: &str, all: &[String]) -> Vec<String> {
        let wanted = name.trim().to_lowercase();
        let by_name: Vec<String> =
            all.iter().filter(|raw| self.of(raw).iter().any(|(_, n)| n.to_lowercase() == wanted)).cloned().collect();
        if !by_name.is_empty() {
            return by_name;
        }
        let keys: Vec<String> = self.of(name).into_iter().map(|(key, _)| key).take(1).collect();
        let mut found: Vec<String> =
            all.iter().filter(|raw| self.of(raw).iter().any(|(k, _)| keys.contains(k))).cloned().collect();
        if found.is_empty() {
            found.push(name.to_owned());
        }
        found
    }
}

/// The categories these titles make, in their order. No two show the same picture first while there is another.
pub(crate) fn arrange(arranged: &Arranged, facts: &[Fact], hidden: bool) -> Vec<Category> {
    let mut found: HashMap<String, (Category, Vec<&Fact>)> = HashMap::new();
    for f in facts {
        for (key, name) in arranged.categories(&f.genres) {
            let (category, titles) =
                found.entry(key.clone()).or_insert_with(|| (Category { key, name, ..Category::default() }, Vec::new()));
            category.count += 1;
            if f.art.is_some() {
                titles.push(f);
            }
        }
    }
    let mut merged: HashMap<&str, BTreeSet<&str>> = HashMap::new();
    for (key, o) in arranged.0.iter().filter(|(_, o)| !o.merged.is_empty()) {
        merged.entry(&o.merged).or_default().insert(key);
    }
    let mut out: Vec<Category> = found
        .into_values()
        .filter_map(|(mut category, mut titles)| {
            let change = arranged.0.get(&category.key).cloned().unwrap_or_default();
            (category.hidden, category.position) = (change.hidden, change.position);
            if category.hidden && !hidden {
                return None;
            }
            category.merged =
                merged.get(category.key.as_str()).into_iter().flatten().map(|k| (*k).to_owned()).collect();
            // The chosen picture first.
            titles.sort_by(|a, b| {
                (Some(b.id) == change.art)
                    .cmp(&(Some(a.id) == change.art))
                    .then(b.rating.total_cmp(&a.rating))
                    .then(a.id.cmp(&b.id))
            });
            category.pictures = titles.iter().filter_map(|f| f.picture()).take(PICTURES).collect();
            Some(category)
        })
        .collect();
    // Those that were placed come first, in their places; the rest follow by size.
    out.sort_by(|a, b| {
        let place = |c: &Category| (c.position == 0, c.position, Reverse(c.count));
        place(a).cmp(&place(b)).then_with(|| a.name.cmp(&b.name))
    });
    let mut used = HashSet::new();
    for category in &mut out {
        let chosen = arranged.0.get(&category.key).is_some_and(|o| o.art.is_some());
        if !chosen && let Some(n) = category.pictures.iter().position(|p| !used.contains(p)) {
            category.pictures.swap(0, n);
        }
        used.extend(category.pictures.first().cloned());
    }
    out
}

fn change(c: &Connection, library: i64, changes: &[CategoryChange], order: &[String]) -> Result<(), Error> {
    let touch = |key: &str| {
        c.execute(
            "INSERT INTO library_categories (library_id, key) VALUES (?1, ?2) ON CONFLICT (library_id, key) DO NOTHING",
            params![library, key],
        )
    };
    let set = |column: &str, key: &str, value: &dyn wms_db::rusqlite::ToSql| {
        c.execute(
            &format!("UPDATE library_categories SET {column} = ?3 WHERE library_id = ?1 AND key = ?2"),
            params![library, key, value],
        )
    };
    for one in changes {
        let key = brand_key(&one.key);
        if key.is_empty() {
            return Err(Error::invalid("changes", "Say which category to change."));
        }
        touch(&key)?;
        if let Some(name) = &one.name {
            let name: String = name.chars().filter(|c| !c.is_control()).collect();
            set("name", &key, &name.trim().chars().take(60).collect::<String>())?;
        }
        if let Some(hidden) = one.hidden {
            set("hidden", &key, &hidden)?;
        }
        if let Some(item) = one.art_item {
            if item != 0 {
                c.query_row("SELECT id FROM items WHERE id = ?1 AND library_id = ?2", [item, library], |_| Ok(()))
                    .optional()?
                    .ok_or(Error::NotFound)?;
            }
            set("art_item", &key, &Some(item).filter(|i| *i != 0))?;
        }
        if let Some(into) = &one.merge_into {
            let into = brand_key(into);
            // Folding one into another that is already folded into it would lose both.
            let arranged = Arranged::read(c, Some(library))?;
            let mut at = into.clone();
            for _ in 0..16 {
                if at == key {
                    return Err(Error::invalid("changes", "A category can't be folded into itself."));
                }
                match arranged.0.get(&at) {
                    Some(o) if !o.merged.is_empty() => at = o.merged.clone(),
                    _ => break,
                }
            }
            if !into.is_empty() {
                touch(&into)?;
            }
            set("merged_into", &key, &into)?;
        }
    }
    for (n, key) in order.iter().map(|k| brand_key(k)).filter(|k| !k.is_empty()).enumerate() {
        touch(&key)?;
        set("position", &key, &(n as i64 + 1))?;
    }
    Ok(())
}

impl Library {
    /// A library's categories in their order, with the hidden ones when they are asked for.
    pub async fn categories(&self, viewer: &Viewer, library: i64, hidden: bool) -> Result<Vec<Category>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let facts = facts(c, &viewer, Some(library), false)?;
                Ok(arrange(&Arranged::read(c, Some(library))?, &facts, hidden))
            })
            .await
    }

    /// Changes a library's categories and puts these keys first, in this order. All of it is done or none.
    pub async fn change_categories(
        &self,
        library: i64,
        changes: Vec<CategoryChange>,
        order: Vec<String>,
    ) -> Result<(), Error> {
        self.db
            .write(move |tx| {
                known(tx, library)?;
                change(tx, library, &changes, &order)
            })
            .await
    }

    /// Forgets every change to a library's categories.
    pub async fn reset_categories(&self, library: i64) -> Result<(), Error> {
        self.db
            .write(move |tx| {
                known(tx, library)?;
                tx.execute("DELETE FROM library_categories WHERE library_id = ?1", [library])?;
                Ok(())
            })
            .await
    }
}

fn known(c: &Connection, library: i64) -> Result<(), Error> {
    c.query_row("SELECT id FROM libraries WHERE id = ?1", [library], |_| Ok(())).optional()?.ok_or(Error::NotFound)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn genres_that_mean_the_same_are_one_category() {
        for (raw, names) in [
            ("sci-fi", vec!["Science Fiction"]),
            ("Sci-Fi & Fantasy", vec!["Science Fiction", "Fantasy"]),
            ("animated", vec!["Animation"]),
            ("crime film", vec!["Crime"]),
            ("film noir", vec!["Film Noir"]),
            ("Film Noir", vec!["Film Noir"]),
        ] {
            assert_eq!(plain_names(raw), names, "{raw}");
        }
        let all: Vec<String> = ["Sci-Fi", "Science Fiction", "Drama"].map(String::from).to_vec();
        let plain = Arranged::default();
        assert_eq!(plain.spellings("science fiction", &all), all[..2]);
        assert_eq!(plain.spellings("Sci-Fi", &all), all[..2], "a title's own word finds its category");
        assert_eq!(plain.spellings("Western", &all), ["Western"], "nothing has it, so nothing is found");
    }
}
