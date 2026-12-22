// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The cast and crew: searching them, a person's page and their picture. A person is there for someone only when they
//! are credited on a title that person may see, and their filmography names nothing else.

use std::collections::{BTreeMap, HashMap};

use serde_json::Value as Json;
use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension, params_from_iter, types::Value};
use wms_scan::sidecars::people::person_key;

use crate::music_files::{PictureData, blocking, cached_picture, inside, open_plain, roots};
use crate::{Error, ItemKind, Library, Online, browse_music};

/// Someone found by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundPerson {
    /// Their number.
    pub id: i64,
    /// Their name.
    pub name: String,
    /// Whether they have a picture.
    pub has_photo: bool,
    /// On how many titles the viewer may see.
    pub titles: i64,
}

/// A person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonFacts {
    /// Their number.
    pub id: i64,
    /// Their name.
    pub name: String,
    /// The name they sort by.
    pub sort_name: String,
    /// Whether they have a picture.
    pub has_photo: bool,
    /// When they were born.
    pub birthday: Option<String>,
    /// When they died.
    pub deathday: Option<String>,
    /// Where they were born.
    pub birthplace: Option<String>,
    /// About them.
    pub biography: Option<String>,
    /// What they are mostly known for.
    pub known_for: Option<String>,
    /// Their ids on the services.
    pub ids: BTreeMap<String, String>,
}

/// A title a person had a part in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonTitle {
    /// The title: a show, when they were in its episodes.
    pub id: i64,
    /// What it is.
    pub kind: ItemKind,
    /// Its name.
    pub title: String,
    /// Its year.
    pub year: Option<i64>,
    /// Who they played.
    pub character: Option<String>,
    /// What they did.
    pub job: Option<String>,
    /// How many episodes they were in.
    pub episodes: i64,
    /// Only ever as a guest.
    pub guest: bool,
    /// Whether it has a poster or cover.
    pub has_picture: bool,
}

/// The titles of one part: `acting`, or a crew department.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreditGroup {
    /// The part.
    pub part: String,
    /// Newest first.
    pub titles: Vec<PersonTitle>,
}

/// A person's page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonPage {
    /// Who.
    pub person: PersonFacts,
    /// Acting first, then the crew departments.
    pub filmography: Vec<CreditGroup>,
}

/// The order of the parts on a page.
const PARTS: [&str; 11] = [
    "acting",
    "directing",
    "writing",
    "production",
    "camera",
    "lighting",
    "editing",
    "sound",
    "art",
    "effects",
    "crew",
];

/// The part a credit belongs to, from how a source named the department.
fn part_of(role: &str, department: &str) -> &'static str {
    if role != "crew" {
        return "acting";
    }
    let department = department.to_ascii_lowercase();
    let starts = [
        ("direct", "directing"),
        ("writ", "writing"),
        ("produc", "production"),
        ("camera", "camera"),
        ("light", "lighting"),
        ("edit", "editing"),
        ("sound", "sound"),
        ("music", "sound"),
        ("art", "art"),
        ("costume", "art"),
        ("visual", "effects"),
        ("effect", "effects"),
    ];
    starts.iter().find(|(start, _)| department.starts_with(start)).map_or("crew", |(_, part)| *part)
}

/// The viewer's titles with their credits: `c` the credit, `i` the title, `p` and `g` what holds it.
const CREDITED: &str = "credits c CROSS JOIN items i ON i.id = c.item_id LEFT JOIN items p ON p.id = i.parent_id \
    LEFT JOIN items g ON g.id = p.parent_id";

fn visible(viewer: &Viewer) -> (String, Vec<Value>) {
    let seen = browse_music::seen(viewer);
    (format!("i.kind != 'extra' AND {}", seen.text), seen.args)
}

/// Titles are counted once: a show for all its episodes.
const TITLE: &str = "CASE i.kind WHEN 'episode' THEN coalesce(g.id, p.id, i.id) WHEN 'season' THEN coalesce(p.id, i.id) \
    ELSE i.id END";

fn search(c: &Connection, viewer: &Viewer, text: &str, limit: u32) -> Result<Vec<FoundPerson>, Error> {
    let key = person_key(text);
    if key.chars().count() < 2 {
        return Ok(Vec::new());
    }
    let (rule, rule_args) = visible(viewer);
    let plain: String = key.chars().filter(|c| !matches!(c, '%' | '_' | '\\')).collect();
    let sql = format!(
        "SELECT h.id, h.name, coalesce(h.photo, '') != '', count(DISTINCT {TITLE}) AS titles
         FROM people h CROSS JOIN {CREDITED}
         WHERE c.person_id = h.id AND h.key LIKE ? AND {rule}
         GROUP BY h.id ORDER BY (h.key = ?) DESC, (h.key LIKE ?) DESC, titles DESC, h.sort_name COLLATE NOCASE, h.id
         LIMIT ?"
    );
    let mut args = vec![Value::Text(format!("%{plain}%"))];
    args.extend(rule_args);
    args.extend([
        Value::Text(key.clone()),
        Value::Text(format!("{plain}%")),
        Value::Integer(i64::from(limit.clamp(1, 100))),
    ]);
    let found = c
        .prepare(&sql)?
        .query_map(params_from_iter(&args), |r| {
            Ok(FoundPerson { id: r.get(0)?, name: r.get(1)?, has_photo: r.get(2)?, titles: r.get(3)? })
        })?
        .collect::<Result<_, _>>()?;
    Ok(found)
}

/// One row of a filmography.
struct Credit {
    part: &'static str,
    title: i64,
    role: String,
    job: String,
    character: String,
    episode: Option<i64>,
}

fn credits_of(c: &Connection, viewer: &Viewer, person: i64) -> Result<Vec<Credit>, Error> {
    let (rule, rule_args) = visible(viewer);
    let sql = format!(
        "SELECT c.role, c.department, c.job, c.character, {TITLE}, CASE WHEN i.kind = 'episode' THEN i.id END
         FROM {CREDITED} WHERE c.person_id = ? AND {rule} ORDER BY c.position, c.item_id"
    );
    let mut args = vec![Value::Integer(person)];
    args.extend(rule_args);
    let found = c
        .prepare(&sql)?
        .query_map(params_from_iter(&args), |r| {
            let role: String = r.get(0)?;
            let department: String = r.get(1)?;
            Ok(Credit {
                part: part_of(&role, &department),
                role,
                job: r.get(2)?,
                character: r.get(3)?,
                title: r.get(4)?,
                episode: r.get(5)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(found)
}

fn person(c: &Connection, id: i64) -> Result<PersonFacts, Error> {
    let row = c
        .query_row(
            "SELECT name, sort_name, coalesce(photo, '') != '', details, ids FROM people WHERE id = ?1",
            [id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, bool>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            },
        )
        .optional()?;
    let (name, sort_name, has_photo, details, ids) = row.ok_or(Error::NotFound)?;
    let details: Json = serde_json::from_str(&details).unwrap_or_default();
    let said = |key: &str| details[key].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    Ok(PersonFacts {
        id,
        name,
        sort_name,
        has_photo,
        birthday: said("birthday"),
        deathday: said("deathday"),
        birthplace: said("birthplace"),
        biography: said("biography"),
        known_for: said("knownFor"),
        ids: serde_json::from_str(&ids).unwrap_or_default(),
    })
}

/// Adds a word to a list kept as text, once.
fn add(list: &mut Vec<String>, word: &str) {
    if !word.is_empty() && !list.iter().any(|w| w.eq_ignore_ascii_case(word)) {
        list.push(word.to_owned());
    }
}

#[derive(Default)]
struct Part {
    characters: Vec<String>,
    jobs: Vec<String>,
    episodes: std::collections::BTreeSet<i64>,
    regular: bool,
}

fn page(c: &Connection, viewer: &Viewer, id: i64) -> Result<PersonPage, Error> {
    let credits = credits_of(c, viewer, id)?;
    if credits.is_empty() {
        return Err(Error::NotFound);
    }
    let mut parts: BTreeMap<(&str, i64), Part> = BTreeMap::new();
    for credit in &credits {
        let part = parts.entry((credit.part, credit.title)).or_default();
        if credit.role == "crew" {
            add(&mut part.jobs, &credit.job);
        } else {
            add(&mut part.characters, &credit.character);
        }
        part.regular |= credit.role != "guest";
        part.episodes.extend(credit.episode);
    }
    let ids: std::collections::BTreeSet<i64> = parts.keys().map(|(_, id)| *id).collect();
    let marks = vec!["?"; ids.len()].join(",");
    let sql = format!(
        "SELECT id, kind, title, year, sort_title,
           EXISTS (SELECT 1 FROM item_pictures x WHERE x.item_id = items.id AND x.role IN ('poster', 'cover'))
         FROM items WHERE id IN ({marks})"
    );
    let titles: HashMap<i64, (String, String, Option<i64>, String, bool)> = c
        .prepare(&sql)?
        .query_map(params_from_iter(ids.iter()), |r| {
            Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))
        })?
        .collect::<Result<_, _>>()?;
    let mut filmography = Vec::new();
    for name in PARTS {
        let mut listed: Vec<(&str, PersonTitle)> = parts
            .iter()
            .filter(|((part, _), _)| *part == name)
            .filter_map(|((_, id), part)| {
                let (kind, title, year, sort, has_picture) = titles.get(id)?;
                let join = |words: &[String], by: &str| (!words.is_empty()).then(|| words.join(by));
                Some((
                    sort.as_str(),
                    PersonTitle {
                        id: *id,
                        kind: ItemKind::from_word(kind).unwrap_or(ItemKind::Video),
                        title: title.clone(),
                        year: *year,
                        character: join(&part.characters, " / "),
                        job: join(&part.jobs, ", "),
                        episodes: i64::try_from(part.episodes.len()).unwrap_or(0),
                        guest: name == "acting" && !part.regular,
                        has_picture: *has_picture,
                    },
                ))
            })
            .collect();
        listed.sort_by(|a, b| b.1.year.cmp(&a.1.year).then_with(|| a.0.cmp(b.0)));
        if !listed.is_empty() {
            let titles = listed.into_iter().map(|(_, t)| t).collect();
            filmography.push(CreditGroup { part: name.to_owned(), titles });
        }
    }
    Ok(PersonPage { person: person(c, id)?, filmography })
}

/// Whether the viewer may know of a person, and where their picture is.
fn photo_place(c: &Connection, viewer: &Viewer, id: i64) -> Result<(String, Vec<std::path::PathBuf>), Error> {
    let (rule, rule_args) = visible(viewer);
    let sql = format!("SELECT i.library_id FROM {CREDITED} WHERE c.person_id = ? AND {rule} LIMIT 1");
    let mut args = vec![Value::Integer(id)];
    args.extend(rule_args);
    let library: i64 = c.query_row(&sql, params_from_iter(&args), |r| r.get(0)).optional()?.ok_or(Error::NotFound)?;
    let photo: Option<String> = c.query_row("SELECT photo FROM people WHERE id = ?1", [id], |r| r.get(0))?;
    let photo = photo.filter(|p| !p.is_empty()).ok_or(Error::NotFound)?;
    let mut folders = roots(c, library)?;
    let every = c
        .prepare_cached("SELECT path FROM library_folders")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    folders.extend(every.into_iter().map(Into::into));
    Ok((photo, folders))
}

impl Library {
    /// People credited on titles the viewer may see whose name has these words. Fewer than two letters find nobody.
    pub async fn search_people(&self, viewer: &Viewer, text: String, limit: u32) -> Result<Vec<FoundPerson>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| search(c, &viewer, &text, limit)).await
    }

    /// A person and what they did on the titles the viewer may see.
    pub async fn person_page(&self, viewer: &Viewer, person: i64) -> Result<PersonPage, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| page(c, &viewer, person)).await
    }

    /// A person's picture. One known only by its web address is fetched the first time and kept.
    pub async fn person_picture(&self, viewer: &Viewer, person: i64, online: &Online) -> Result<PictureData, Error> {
        let viewer = viewer.clone();
        let (photo, folders) = self.db.read(move |c| photo_place(c, &viewer, person)).await?;
        let reference = if photo.starts_with("http://") || photo.starts_with("https://") {
            let reference = online.keep_picture(&photo).await.ok_or(Error::NotFound)?;
            let kept = reference.clone();
            self.db
                .write(move |tx| {
                    tx.execute("UPDATE people SET photo = ?2 WHERE id = ?1 AND photo = ?3", (person, kept, photo))?;
                    Ok::<_, Error>(())
                })
                .await?;
            reference
        } else {
            photo
        };
        let images = online.images.clone();
        blocking(move || {
            if reference.starts_with("cache:") {
                return cached_picture(&images, &reference).ok_or(Error::NotFound);
            }
            let path = inside(std::path::Path::new(&reference), &folders).ok_or(Error::NotFound)?;
            let file = open_plain(&path).ok_or(Error::NotFound)?;
            let mut data = Vec::new();
            std::io::Read::read_to_end(
                &mut std::io::Read::take(file, wms_pictures::MAX_PICTURE_BYTES as u64 + 1),
                &mut data,
            )
            .map_err(|_| Error::NotFound)?;
            let mime = wms_scan::music::native::sniff_image(&data)
                .filter(|_| data.len() <= wms_pictures::MAX_PICTURE_BYTES)
                .ok_or(Error::NotFound)?;
            Ok(PictureData { mime, data, location: reference })
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn departments_fall_into_parts() {
        assert_eq!(part_of("cast", ""), "acting");
        assert_eq!(part_of("guest", "Acting"), "acting");
        assert_eq!(part_of("crew", "Directing"), "directing");
        assert_eq!(part_of("crew", "Visual Effects"), "effects");
        assert_eq!(part_of("crew", "Something"), "crew");
    }
}
