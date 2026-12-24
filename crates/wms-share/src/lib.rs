// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Share links: an adult makes a link that shows some pictures or a video to someone without an account.
//!
//! The link's secret is the only thing the visitor has. Every question asked with it is checked again: the link still
//! stands, its maker is still there and may still share, and the maker may still see what is asked for. Anything else
//! is the same "nothing there" as a link that never was.

mod clean;
mod of_title;
mod original;
mod public;

use std::path::PathBuf;
use std::time::SystemTime;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};
use wms_core::{Core, Feature, Viewer};
use wms_db::Db;
use wms_library::{Item, ItemKind, Library};
use wms_pictures::Slots;

pub use original::{clean as without_notes, cleaned as without_notes_file};
pub use public::{Clip, ClipFile, Opened, Original, Shared, SharedItem};

/// The most titles one link holds.
pub const MAX_ITEMS: usize = 2000;
/// The most days a link can last. 0 is no end.
pub const MAX_DAYS: i64 = 3650;
/// The longest title of a set of photos, in characters.
pub const MAX_TITLE: usize = 200;
/// The most links one account has at once.
pub const MAX_LINKS: i64 = 1000;

/// What can go wrong.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Not there, or not for this person, or not for this link.
    #[error("there's nothing there")]
    NotFound,
    /// What was asked isn't right.
    #[error("{message}")]
    Invalid {
        /// Which part of the request, as a JSON Pointer.
        field: &'static str,
        /// What's wrong, in plain words.
        message: &'static str,
    },
    /// It clashes with how things are.
    #[error("{0}")]
    Conflict(&'static str),
    /// The server's rules refused.
    #[error(transparent)]
    Core(#[from] wms_core::Error),
    /// The library failed.
    #[error(transparent)]
    Library(wms_library::Error),
    /// The database failed.
    #[error(transparent)]
    Database(#[from] rusqlite::Error),
    /// The database's work was cut off.
    #[error(transparent)]
    Db(#[from] wms_db::Error),
    /// A picture only FFmpeg may be able to read: [`Shares::picture_from`] takes what it makes of it.
    #[error("that picture needs FFmpeg")]
    Foreign(PathBuf, u32),
    /// Something failed that isn't the caller's fault.
    #[error("{0}")]
    Broken(String),
}

impl From<wms_library::Error> for Error {
    fn from(error: wms_library::Error) -> Self {
        match error {
            wms_library::Error::NotFound => Error::NotFound,
            other => Error::Library(other),
        }
    }
}

/// What a link shares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// One picture or video.
    Item,
    /// A set of pictures and videos, under a title.
    Photos,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Kind::Item => "item",
            Kind::Photos => "photos",
        }
    }

    fn from_word(word: &str) -> Kind {
        if word == "photos" { Kind::Photos } else { Kind::Item }
    }
}

/// A link to make.
#[derive(Debug, Clone)]
pub struct Draft {
    /// What it shares.
    pub kind: Kind,
    /// The titles, one for [`Kind::Item`].
    pub items: Vec<i64>,
    /// The name of a set of photos.
    pub title: Option<String>,
    /// How many days it lasts; 0 is no end.
    pub days: i64,
    /// Whether the original picture files may be downloaded.
    pub allow_download: bool,
}

/// A link, as its maker or an administrator sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// Its number.
    pub id: i64,
    /// Who made it.
    pub account: i64,
    /// Their name.
    pub account_name: String,
    /// What it shares.
    pub kind: Kind,
    /// Its title; none when the one title it shares is no longer there for whoever asks.
    pub title: Option<String>,
    /// How many titles it holds.
    pub items: i64,
    /// Whether originals may be downloaded.
    pub allow_download: bool,
    /// When it was made, in seconds since 1970.
    pub created_at: i64,
    /// When it ends. None: never.
    pub expires_at: Option<i64>,
    /// How often its page was opened.
    pub opened: i64,
}

/// A link that was just made. The secret is kept nowhere else.
pub struct Made {
    /// What goes in the address.
    pub secret: String,
    /// The link.
    pub link: Link,
}

impl std::fmt::Debug for Made {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Made").field("link", &self.link).finish_non_exhaustive()
    }
}

/// Share links, over the server's database and library. Cloning it is cheap.
#[derive(Debug, Clone)]
pub struct Shares {
    db: Db,
    core: Core,
    library: Library,
    /// Where the copies of pictures are kept.
    images: PathBuf,
    /// One picture is made at a time, however many visitors ask.
    slots: Slots,
    /// Which video files were found to say nothing about where they were made.
    checked: std::sync::Arc<clean::Checked>,
}

/// The area of the database share links are kept in.
pub fn area() -> wms_db::Area {
    wms_db::Area::new("share", STEPS)
}

/// The steps from no tables to the newest. A released step never changes.
const STEPS: &[&str] = &[include_str!("../migrations/0001_share.sql")];

fn now() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn hash(secret: &str) -> Vec<u8> {
    Sha256::digest(secret).to_vec()
}

fn new_secret() -> Result<String, Error> {
    let mut random = [0; 32];
    getrandom::fill(&mut random).map_err(|e| Error::Broken(e.to_string()))?;
    Ok(URL_SAFE_NO_PAD.encode(random))
}

/// Whether an item is a picture or a video, which is all a link shares.
fn shareable(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::Photo | ItemKind::Video | ItemKind::Movie | ItemKind::Episode | ItemKind::Extra)
}

/// Whether this account may have links at all: an adult whose limits allow sharing.
fn may_share(viewer: &Viewer) -> bool {
    viewer.account.role.is_adult() && viewer.may(Feature::Sharing).is_ok()
}

fn title_of(title: Option<String>) -> Result<String, Error> {
    let wrong = Error::Invalid { field: "/title", message: "Give it a title of one line, up to 200 characters." };
    let title = title.unwrap_or_default().trim().to_owned();
    let one_line = !title.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'));
    if title.is_empty() || title.chars().count() > MAX_TITLE || !one_line { Err(wrong) } else { Ok(title) }
}

impl Shares {
    /// Share links over an open server. Brings the share tables up to date first. Copies of pictures are kept in
    /// `images`, the image cache the server's artwork is in.
    pub async fn start(db: Db, core: Core, library: Library, images: PathBuf) -> Result<Shares, Error> {
        db.area(area()).await?;
        Ok(Shares { db, core, library, images, slots: Slots::new(1), checked: std::sync::Arc::default() })
    }

    /// Makes a link. Adults and administrators only, when their limits and the server's settings allow it, to what
    /// they can see themselves.
    pub async fn create(&self, viewer: &Viewer, draft: Draft) -> Result<Made, Error> {
        if !viewer.account.role.is_adult() {
            return Err(wms_core::Error::NotAllowed("Only adults can make share links.").into());
        }
        viewer.may(Feature::Sharing)?;
        if !self.core.settings().await?.share_links {
            return Err(wms_core::Error::NotAllowed("Share links are turned off on this server.").into());
        }
        // Handing out originals is handing out downloads.
        if draft.allow_download {
            viewer.may(Feature::Downloads)?;
        }
        if !(0..=MAX_DAYS).contains(&draft.days) {
            return Err(Error::Invalid { field: "/days", message: "Choose from 0 (no end) to 3650 days." });
        }
        if draft.items.is_empty() || draft.items.len() > MAX_ITEMS {
            return Err(Error::Invalid { field: "/itemIds", message: "Choose from 1 to 2000 pictures and videos." });
        }
        let mut ids = draft.items;
        let mut there = std::collections::HashSet::new();
        ids.retain(|id| there.insert(*id));
        let title = match draft.kind {
            Kind::Photos => title_of(draft.title)?,
            Kind::Item if ids.len() == 1 && draft.title.is_none() => String::new(),
            Kind::Item => {
                return Err(Error::Invalid {
                    field: "/itemIds",
                    message: "A link to one title takes one id and no title of its own.",
                });
            }
        };
        let seen = self.library.items_among(viewer, ids.clone()).await?;
        // One the viewer may not see is one that doesn't exist.
        if seen.len() != ids.len() {
            return Err(Error::NotFound);
        }
        if !seen.iter().all(|item| shareable(item.kind)) {
            return Err(Error::Invalid { field: "/itemIds", message: "Only pictures and videos can be shared." });
        }
        let secret = new_secret()?;
        let created_at = now();
        let expires_at = (draft.days > 0).then(|| created_at + draft.days * 24 * 60 * 60);
        let (account, kind, allow, hashed) = (viewer.account.id, draft.kind, draft.allow_download, hash(&secret));
        let (kept_title, count) = (title.clone(), ids.len() as i64);
        let id = self
            .db
            .write(move |tx| {
                tx.execute("DELETE FROM share_links WHERE expires_at <= ?1", [created_at])?;
                let made: i64 =
                    tx.query_row("SELECT count(*) FROM share_links WHERE account_id = ?1", [account], |r| r.get(0))?;
                if made >= MAX_LINKS {
                    return Err(Error::Conflict("You have too many share links. End some first."));
                }
                tx.execute(
                    "INSERT INTO share_links (account_id, secret_hash, kind, title, allow_download, created_at, expires_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![account, hashed, kind.word(), kept_title, allow, created_at, expires_at],
                )?;
                let id = tx.last_insert_rowid();
                let mut add = tx.prepare("INSERT INTO share_link_items (link_id, position, item_id) VALUES (?1, ?2, ?3)")?;
                for (position, item) in ids.iter().enumerate() {
                    add.execute(params![id, position as i64, item])?;
                }
                Ok(id)
            })
            .await?;
        tracing::info!(link = id, by = account, items = count, "a share link was made");
        let title = match kind {
            Kind::Photos => Some(title),
            Kind::Item => seen.into_iter().next().map(|item: Item| item.title),
        };
        let link = Link {
            id,
            account,
            account_name: viewer.account.name.clone(),
            kind,
            title,
            items: count,
            allow_download: allow,
            created_at,
            expires_at,
            opened: 0,
        };
        Ok(Made { secret, link })
    }

    /// The links this account has made, newest first; with `all`, everyone's, for administrators. Links that have
    /// ended by date are removed first.
    pub async fn list(&self, viewer: &Viewer, all: bool) -> Result<Vec<Link>, Error> {
        if all && !viewer.is_admin() {
            return Err(wms_core::Error::NotAllowed("Only an administrator sees everyone's links.").into());
        }
        let (account, at) = (viewer.account.id, now());
        self.db
            .write(move |tx| {
                tx.execute("DELETE FROM share_links WHERE expires_at <= ?1", [at])?;
                Ok::<_, Error>(())
            })
            .await?;
        let rows: Vec<(Link, Option<i64>)> = self
            .db
            .read(move |c| {
                let mut query = c.prepare_cached(
                    "SELECT l.id, l.account_id, a.name, l.kind, l.title, l.allow_download, l.created_at, l.expires_at,
                       count(i.item_id), min(i.item_id), l.opened
                     FROM share_links l JOIN accounts a ON a.id = l.account_id
                       LEFT JOIN share_link_items i ON i.link_id = l.id
                     WHERE ?1 OR l.account_id = ?2 GROUP BY l.id ORDER BY l.id DESC",
                )?;
                let rows = query.query_map(params![all, account], |r| {
                    let kind = Kind::from_word(&r.get::<_, String>(3)?);
                    let title: String = r.get(4)?;
                    let link = Link {
                        id: r.get(0)?,
                        account: r.get(1)?,
                        account_name: r.get(2)?,
                        kind,
                        title: (kind == Kind::Photos).then_some(title),
                        items: r.get(8)?,
                        allow_download: r.get(5)?,
                        created_at: r.get(6)?,
                        expires_at: r.get(7)?,
                        opened: r.get(10)?,
                    };
                    Ok((link, r.get(9)?))
                })?;
                Ok::<_, Error>(rows.collect::<Result<_, _>>()?)
            })
            .await?;
        // A single title goes by its name as it is now, and only for someone who may see it.
        let singles = rows.iter().filter(|(l, _)| l.kind == Kind::Item).filter_map(|(_, item)| *item).collect();
        let titles: std::collections::HashMap<i64, String> =
            self.library.items_among(viewer, singles).await?.into_iter().map(|i| (i.id, i.title)).collect();
        Ok(rows
            .into_iter()
            .map(|(mut link, item)| {
                if link.kind == Kind::Item {
                    link.title = item.and_then(|id| titles.get(&id).cloned());
                }
                link
            })
            .collect())
    }

    /// Ends a link: its maker, or an administrator. Anyone else finds nothing.
    pub async fn end(&self, viewer: &Viewer, id: i64) -> Result<(), Error> {
        let (account, admin) = (viewer.account.id, viewer.is_admin());
        self.db
            .write(move |tx| {
                let maker: Option<i64> =
                    tx.query_row("SELECT account_id FROM share_links WHERE id = ?1", [id], |r| r.get(0)).optional()?;
                if maker.is_none_or(|maker| maker != account && !admin) {
                    return Err(Error::NotFound);
                }
                tx.execute("DELETE FROM share_links WHERE id = ?1", [id])?;
                Ok(())
            })
            .await?;
        tracing::info!(link = id, by = account, "a share link was ended");
        Ok(())
    }
}
