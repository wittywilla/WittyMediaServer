// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Titles attached to others: extras (a trailer, a featurette) and versions (another copy of a film).
//!
//! An attached title has its own files and is played from its own item, but lists show only the title it is attached
//! to. There is one level: what is attached has nothing attached to it, and what holds attachments is not attached.

use wms_core::Viewer;
use wms_db::rusqlite::types::Value;
use wms_db::rusqlite::{Connection, OptionalExtension, params, params_from_iter};

use crate::items::limits;
use crate::{Error, Library, now};

/// The longest label a version has.
const MAX_LABEL: usize = 80;
/// The most copies made versions of one film at once.
const MAX_AT_ONCE: usize = 20;
/// The kinds of bonus feature; anything else is `other`.
pub const EXTRA_TYPES: [&str; 9] = [
    "trailer",
    "featurette",
    "behind-the-scenes",
    "deleted-scene",
    "interview",
    "commentary",
    "short",
    "gallery",
    "other",
];

/// How a title is attached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    /// A bonus feature of a film, an episode or a show.
    Extra,
    /// Another copy of a film or video.
    Version,
}

impl Link {
    /// The word kept and sent.
    pub fn word(self) -> &'static str {
        match self {
            Link::Extra => "extra",
            Link::Version => "version",
        }
    }

    /// The link a word names.
    pub fn from_word(word: &str) -> Option<Link> {
        match word {
            "extra" => Some(Link::Extra),
            "version" => Some(Link::Version),
            _ => None,
        }
    }
}

/// A title attached to another, as the main title lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Attached {
    /// Its item.
    pub id: i64,
    /// Its title.
    pub title: String,
    /// How it is attached.
    pub link: Link,
    /// For an extra, its kind of bonus feature.
    pub extra_type: String,
    /// What tells a version from the main title. May be empty.
    pub label: String,
    /// Its length.
    pub runtime_ms: Option<i64>,
    /// Its picture's width, when its file has been read.
    pub width: Option<i64>,
    /// Its picture's height, when its file has been read.
    pub height: Option<i64>,
    /// The bytes its files take.
    pub size: i64,
}

fn clean_label(label: &str) -> String {
    label.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_LABEL).collect()
}

/// What a title is: its kind, its library, whether anything is attached to it, and whether it is attached.
fn facts(c: &Connection, id: i64) -> Result<(String, i64, bool, bool), Error> {
    c.query_row(
        "SELECT i.kind, i.library_id,
            EXISTS (SELECT 1 FROM item_links l WHERE l.main_id = i.id),
            EXISTS (SELECT 1 FROM item_links l WHERE l.item_id = i.id)
         FROM items i WHERE i.id = ?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .optional()?
    .ok_or(Error::NotFound)
}

/// Attaches `item` to `main`, with the rules of the item editor.
pub(crate) fn attach(
    c: &Connection,
    item: i64,
    main: i64,
    link: Link,
    extra_type: &str,
    label: &str,
) -> Result<(), Error> {
    if item == main {
        return Err(Error::invalid("main", "A title can't be attached to itself."));
    }
    let (kind, _, has_attached, _) = facts(c, item)?;
    let ok_item = match link {
        Link::Version => matches!(kind.as_str(), "movie" | "video"),
        Link::Extra => matches!(kind.as_str(), "movie" | "video" | "episode"),
    };
    if !ok_item {
        let words = match link {
            Link::Version => "Only a movie or a video can be another copy of a title.",
            Link::Extra => "Only a movie, a video or an episode can be an extra.",
        };
        return Err(Error::invalid("item", words));
    }
    let (main_kind, _, _, main_is_attached) = facts(c, main).map_err(|e| match e {
        Error::NotFound => Error::invalid("main", "There is no such title to attach it to."),
        other => other,
    })?;
    let ok_main = match link {
        Link::Version => matches!(main_kind.as_str(), "movie" | "video"),
        // Anything with a page of its own: not a song, a picture or an extra.
        Link::Extra => !matches!(main_kind.as_str(), "track" | "photo" | "extra"),
    };
    if !ok_main {
        let words = match link {
            Link::Version => "Another copy belongs to a movie or a video.",
            Link::Extra => "Special features can't be added to that title.",
        };
        return Err(Error::invalid("main", words));
    }
    if main_is_attached {
        return Err(Error::invalid("main", "That title is attached to something itself."));
    }
    if has_attached {
        return Err(Error::invalid("item", "This title has extras or versions of its own. Move those first."));
    }
    let (extra_type, label) = match link {
        Link::Version => (String::new(), clean_label(label)),
        Link::Extra => {
            let kind = if EXTRA_TYPES.contains(&extra_type) { extra_type } else { "other" };
            (kind.to_owned(), clean_label(label))
        }
    };
    c.execute(
        "INSERT INTO item_links (item_id, link, main_id, extra_type, label, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (item_id) DO UPDATE SET link = excluded.link, main_id = excluded.main_id,
           extra_type = excluded.extra_type, label = excluded.label",
        params![item, link.word(), main, extra_type, label, now()],
    )?;
    Ok(())
}

impl Library {
    /// Attaches `item` to `main` as an extra or another copy, so lists show only `main`. A title can't be attached to
    /// itself, to something attached, or while it has attachments; only films and videos are copies; an extra goes
    /// to any title with a page of its own.
    pub async fn attach(&self, item: i64, main: i64, link: Link, extra_type: &str, label: &str) -> Result<(), Error> {
        let (extra_type, label) = (extra_type.to_owned(), label.to_owned());
        let library = self
            .db
            .write(move |tx| {
                attach(tx, item, main, link, &extra_type, &label)?;
                Ok::<_, Error>(facts(tx, item)?.1)
            })
            .await?;
        self.core.tell(wms_core::Change::Items { library });
        Ok(())
    }

    /// Makes `item` a title of its own again. False when it wasn't attached.
    pub async fn detach(&self, item: i64) -> Result<bool, Error> {
        let (library, was) = self
            .db
            .write(move |tx| {
                let (kind, library, ..) = facts(tx, item)?;
                let n = tx.execute("DELETE FROM item_links WHERE item_id = ?1", [item])?;
                if n == 0 && kind == "extra" {
                    return Err(Error::Conflict(
                        "This extra was found in the title's own folder, so it stays with it. Move the file to make it a title of its own.".into(),
                    ));
                }
                Ok::<_, Error>((library, n > 0))
            })
            .await?;
        if was {
            self.core.tell(wms_core::Change::Items { library });
        }
        Ok(was)
    }

    /// Makes every other title a version of the first one (the health page's fix for copies of one film). They must
    /// still be what the page showed: two to twenty titles, all in one library, none attached already.
    pub async fn make_versions(&self, ids: &[i64]) -> Result<(), Error> {
        if ids.len() < 2 || ids.len() > MAX_AT_ONCE {
            return Err(Error::invalid("ids", "Choose two or more copies."));
        }
        let ids = ids.to_vec();
        let library = self
            .db
            .write(move |tx| {
                let main = ids[0];
                let library = facts(tx, main)?.1;
                for id in &ids[1..] {
                    if facts(tx, *id)?.1 != library {
                        return Err(Error::invalid("ids", "Those copies are in different libraries."));
                    }
                }
                for id in &ids[1..] {
                    attach(tx, *id, main, Link::Version, "", "")?;
                }
                Ok::<_, Error>(library)
            })
            .await?;
        self.core.tell(wms_core::Change::Items { library });
        Ok(())
    }

    /// What is attached to a title, of one kind of link or both, that the viewer may see: oldest link first.
    pub async fn attached_to(&self, viewer: &Viewer, main: i64, link: Option<Link>) -> Result<Vec<Attached>, Error> {
        let (limits_sql, mut args) = limits(viewer);
        let limits_len = args.len();
        args.push(Value::Integer(main));
        let only = match link {
            Some(l) => {
                args.push(Value::Text(l.word().to_owned()));
                "AND l.link = ?"
            }
            None => "",
        };
        self.db
            .read(move |c| {
                let read = |r: &wms_db::rusqlite::Row<'_>, link: Link| -> wms_db::rusqlite::Result<Attached> {
                    Ok(Attached {
                        id: r.get(0)?,
                        title: r.get(1)?,
                        link,
                        extra_type: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                        label: r.get(4)?,
                        runtime_ms: r.get(5)?,
                        width: r.get(6)?,
                        height: r.get(7)?,
                        size: r.get(8)?,
                    })
                };
                let sql = format!(
                    "SELECT i.id, i.title, l.link, l.extra_type, l.label, i.runtime_ms,
                        json_extract(i.extra, '$.width'), json_extract(i.extra, '$.height'),
                        coalesce((SELECT sum(m.size) FROM media_files m WHERE m.item_id = i.id AND m.missing = 0), 0)
                     FROM item_links l JOIN items i ON i.id = l.item_id
                       LEFT JOIN items p ON p.id = i.parent_id LEFT JOIN items g ON g.id = p.parent_id
                     WHERE ({limits_sql}) AND l.main_id = ? {only} AND i.missing = 0 AND i.hidden = 0
                     ORDER BY l.created_at, i.id"
                );
                let mut stmt = c.prepare(&sql)?;
                let rows = stmt.query_map(params_from_iter(&args), |r| {
                    let word: String = r.get(2)?;
                    read(r, Link::from_word(&word).unwrap_or(Link::Extra))
                })?;
                let mut found = rows.collect::<Result<Vec<_>, _>>()?;
                // Extras the scan found in the title's own folder are held by it, not linked; they are extras too.
                if link != Some(Link::Version) {
                    let sql = format!(
                        "SELECT i.id, i.title, 'extra', json_extract(i.extra, '$.extraType'), '', i.runtime_ms,
                            json_extract(i.extra, '$.width'), json_extract(i.extra, '$.height'),
                            coalesce((SELECT sum(m.size) FROM media_files m WHERE m.item_id = i.id AND m.missing = 0), 0)
                         FROM items i
                           LEFT JOIN items p ON p.id = i.parent_id LEFT JOIN items g ON g.id = p.parent_id
                         WHERE ({limits_sql}) AND i.parent_id = ? AND i.kind = 'extra' AND i.missing = 0 AND i.hidden = 0
                         ORDER BY i.number, i.id"
                    );
                    let mut stmt = c.prepare(&sql)?;
                    let own = &args[..=limits_len];
                    let rows = stmt.query_map(params_from_iter(own), |r| read(r, Link::Extra))?;
                    found.extend(rows.collect::<Result<Vec<_>, _>>()?);
                }
                Ok(found)
            })
            .await
    }

    /// The title this one is attached to, how, and with what label, when the viewer may see that title.
    pub async fn attached_as(&self, viewer: &Viewer, item: i64) -> Result<Option<(i64, Link, String, String)>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let found: Option<(i64, String, String, String)> = c
                    .query_row(
                        "SELECT main_id, link, extra_type, label FROM item_links WHERE item_id = ?1",
                        [item],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                    )
                    .optional()?;
                Ok(found
                    .filter(|(main, ..)| crate::items::get(c, &viewer, *main).is_ok())
                    .and_then(|(main, link, extra, label)| Link::from_word(&link).map(|l| (main, l, extra, label))))
            })
            .await
    }
}
