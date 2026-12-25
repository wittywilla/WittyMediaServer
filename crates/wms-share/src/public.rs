// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What someone with a link's secret gets. Nothing here takes an account: the maker's is looked up each time, and
//! everything is read the way the maker would see it now.

use std::net::IpAddr;
use std::path::PathBuf;

use rusqlite::{OptionalExtension, params};
use wms_core::{Feature, Viewer};
use wms_library::{Item, ItemKind};
use wms_media::MediaInfo;
use wms_pictures::{PictureError, shared_copy_from, shared_width};

use crate::{Error, Kind, Shares, hash, may_share, now, shareable};

/// A link that stands, opened with its secret.
#[derive(Debug, Clone)]
pub struct Opened {
    /// The link's number.
    pub id: i64,
    /// The maker as things are now: everything is read as they may see it.
    maker: Viewer,
    kind: Kind,
    title: String,
    allow_download: bool,
    expires_at: Option<i64>,
    items: Vec<i64>,
}

/// What a link holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shared {
    /// What it shares.
    pub kind: Kind,
    /// Its title.
    pub title: String,
    /// Whether the originals of its pictures may be downloaded.
    pub allow_download: bool,
    /// When it ends. None: never.
    pub expires_at: Option<i64>,
    /// What is in it, in the maker's order.
    pub items: Vec<SharedItem>,
}

/// One picture or video of a link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedItem {
    /// Its number.
    pub id: i64,
    /// Whether it is a video; else a picture.
    pub video: bool,
    /// Its name.
    pub title: String,
    /// Whether there is a picture to show for it.
    pub picture: bool,
}

/// A picture's own file, cleaned of what the camera noted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Original {
    /// Where it is.
    pub path: PathBuf,
    /// Its size.
    pub size: u64,
    /// What it is, as a browser is told.
    pub content_type: &'static str,
    /// What to save it as: made from its number, so no folder or file name of the server's goes out.
    pub file_name: String,
}

/// A shared video's file, before it is judged.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    path: PathBuf,
    size: u64,
    /// Whether the video is split over several files.
    split: bool,
    /// What was read from the file; fill it in when it is missing and there is something to read it with.
    pub info: Option<MediaInfo>,
}

impl Clip {
    /// Where the file is, to probe it.
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }
}

/// A shared video's file that may be sent as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipFile {
    /// Where it is.
    pub path: PathBuf,
    /// Its size.
    pub size: u64,
    /// What it is, as a browser is told.
    pub content_type: &'static str,
}

/// The type a picture file is downloaded as, by its ending.
fn picture_type(ending: &str) -> &'static str {
    match ending {
        "jpg" | "jpeg" | "jpe" | "jfif" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "heic" | "heif" | "hif" => "image/heic",
        "avif" => "image/avif",
        "tif" | "tiff" => "image/tiff",
        _ => "application/octet-stream",
    }
}

impl Shares {
    /// Opens a link by its secret, for a visitor at `address`. An unknown or ended link, and one whose maker is gone or
    /// may no longer share, is [`Error::NotFound`]; an address that keeps trying secrets that lead nowhere has to
    /// wait.
    pub async fn open(&self, address: IpAddr, secret: &str) -> Result<Opened, Error> {
        self.core.link_try(address)?;
        match self.standing(secret).await {
            Err(Error::NotFound) => {
                self.core.link_miss(address)?;
                Err(Error::NotFound)
            }
            other => other,
        }
    }

    /// Counts that a link's page was opened, for its maker to see.
    pub async fn count(&self, link: &Opened) -> Result<(), Error> {
        let id = link.id;
        self.db
            .write(move |tx| {
                tx.execute("UPDATE share_links SET opened = opened + 1 WHERE id = ?1", [id])?;
                Ok(())
            })
            .await
    }

    async fn standing(&self, secret: &str) -> Result<Opened, Error> {
        // Only the length a secret has: nothing longer is hashed.
        if secret.len() != 43 {
            return Err(Error::NotFound);
        }
        let (hashed, at) = (hash(secret), now());
        // Looked up by the hash, so how long it takes says nothing about the secret.
        let found = self
            .db
            .read(move |c| {
                let link = c
                    .query_row(
                        "SELECT id, account_id, kind, title, allow_download, expires_at FROM share_links
                         WHERE secret_hash = ?1 AND (expires_at IS NULL OR expires_at > ?2)",
                        params![hashed, at],
                        |r| {
                            Ok((
                                r.get::<_, i64>(0)?,
                                r.get::<_, i64>(1)?,
                                r.get::<_, String>(2)?,
                                r.get::<_, String>(3)?,
                                r.get::<_, bool>(4)?,
                                r.get::<_, Option<i64>>(5)?,
                            ))
                        },
                    )
                    .optional()?;
                let Some(link) = link else { return Ok(None) };
                let mut query =
                    c.prepare_cached("SELECT item_id FROM share_link_items WHERE link_id = ?1 ORDER BY position")?;
                let items = query.query_map([link.0], |r| r.get(0))?.collect::<Result<Vec<i64>, _>>()?;
                Ok::<_, Error>(Some((link, items)))
            })
            .await?;
        let Some(((id, account, kind, title, allow_download, expires_at), items)) = found else {
            return Err(Error::NotFound);
        };
        // Turned off for the whole server: every link rests until it is turned on again.
        if !self.core.settings().await?.share_links {
            return Err(Error::NotFound);
        }
        let maker = self.core.viewer_for(account).await?.filter(may_share).ok_or(Error::NotFound)?;
        Ok(Opened { id, maker, kind: Kind::from_word(&kind), title, allow_download, expires_at, items })
    }

    /// What the link holds now. A title its maker can no longer see isn't in it; a link with nothing left is nothing.
    pub async fn contents(&self, link: &Opened) -> Result<Shared, Error> {
        let seen = self.library.items_among(&link.maker, link.items.clone()).await?;
        let mut items = Vec::with_capacity(seen.len());
        for item in seen.into_iter().filter(|i| shareable(i.kind)) {
            let video = item.kind != ItemKind::Photo;
            let picture = !video
                || ["poster", "cover", "thumbnail", "backdrop"].iter().any(|r| item.pictures.iter().any(|p| p == r));
            items.push(SharedItem { id: item.id, video, title: item.title, picture });
        }
        let Some(first) = items.first() else { return Err(Error::NotFound) };
        let title = match link.kind {
            Kind::Photos => link.title.clone(),
            Kind::Item => first.title.clone(),
        };
        let allow_download = self.downloads(link);
        Ok(Shared { kind: link.kind, title, allow_download, expires_at: link.expires_at, items })
    }

    fn downloads(&self, link: &Opened) -> bool {
        link.allow_download && link.maker.may(Feature::Downloads).is_ok()
    }

    /// One title of the link, if it is in it and the maker still sees it.
    async fn item(&self, link: &Opened, id: i64) -> Result<Item, Error> {
        if !link.items.contains(&id) {
            return Err(Error::NotFound);
        }
        let item = self.library.item(&link.maker, id).await?;
        if shareable(item.kind) { Ok(item) } else { Err(Error::NotFound) }
    }

    /// The picture of a title of the link, always written again without what the camera noted, at most 1920 wide. For
    /// a video it is its poster, thumbnail or backdrop. [`Error::Foreign`] when only FFmpeg may be able to read it.
    pub async fn picture(&self, link: &Opened, id: i64, width: Option<i64>) -> Result<PathBuf, Error> {
        let item = self.item(link, id).await?;
        let turn = self.library.photo_rotation(&link.maker, id).await?.unwrap_or(0);
        let source = if item.kind == ItemKind::Photo {
            let file = self.library.item_file(&link.maker, id).await?.ok_or(Error::NotFound)?;
            PathBuf::from(file.path)
        } else {
            let mut found = None;
            for role in ["poster", "thumbnail", "backdrop"] {
                found = self.library.item_picture(&link.maker, id, role).await?;
                if found.is_some() {
                    break;
                }
            }
            let found = found.ok_or(Error::NotFound)?;
            let cache = wms_pictures::ImageCache::new(&self.images);
            let mut location = found.location;
            // A cover inside the file is taken out first.
            if found.embedded {
                let (cache, file) = (cache.clone(), PathBuf::from(location));
                let taken = tokio::task::spawn_blocking(move || wms_library::song_cover(&cache, &file, None));
                location = taken.await.map_err(|e| Error::Broken(e.to_string()))?.ok_or(Error::NotFound)?;
            }
            wms_library::picture_path(&cache, &location).ok_or(Error::NotFound)?
        };
        self.copy(source.clone(), source, width, turn).await
    }

    /// The same for a `source` of [`Error::Foreign`], with the pixels read from what FFmpeg made of it.
    pub async fn picture_from(
        &self,
        source: PathBuf,
        made: PathBuf,
        width: Option<i64>,
        turn: u32,
    ) -> Result<PathBuf, Error> {
        match self.copy(source, made, width, turn).await {
            Err(Error::Foreign(..)) => Err(Error::NotFound),
            other => other,
        }
    }

    async fn copy(&self, source: PathBuf, readable: PathBuf, width: Option<i64>, turn: u32) -> Result<PathBuf, Error> {
        let (images, slots, width) = (self.images.clone(), self.slots.clone(), shared_width(width));
        let from = source.clone();
        tokio::task::spawn_blocking(move || shared_copy_from(&from, &readable, &images, width, turn, &slots))
            .await
            .map_err(|e| Error::Broken(e.to_string()))?
            .map_err(|error| match error {
                // Nothing this crate can read. The original is never sent in its place.
                PictureError::NotAPicture | PictureError::Decode(_) | PictureError::TooManyPixels(_) => {
                    Error::Foreign(source, turn)
                }
                PictureError::Io(e) if e.kind() == std::io::ErrorKind::NotFound => Error::NotFound,
                other => Error::Broken(other.to_string()),
            })
    }

    /// The original of a shared picture without the camera's notes, when the link allows downloads and its maker still may download.
    pub async fn original(&self, link: &Opened, id: i64) -> Result<Original, Error> {
        if !self.downloads(link) || self.item(link, id).await?.kind != ItemKind::Photo {
            return Err(Error::NotFound);
        }
        let file = self.library.item_file(&link.maker, id).await?.ok_or(Error::NotFound)?;
        let path = PathBuf::from(file.path);
        let ending = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
        let content_type = picture_type(&ending);
        let ending = if !ending.is_empty() && ending.len() <= 5 && ending.chars().all(|c| c.is_ascii_alphanumeric()) {
            ending
        } else {
            "bin".into()
        };
        // Never the file itself: the camera notes where it was taken, and that is no stranger's business.
        let (images, slots) = (self.images.clone(), self.slots.clone());
        let made = tokio::task::spawn_blocking(move || crate::original::cleaned(&path, &images, &slots));
        let (path, size) = made.await.map_err(|e| Error::Broken(e.to_string()))??;
        Ok(Original { path, size, content_type, file_name: format!("picture-{id}.{ending}") })
    }

    /// The file of a shared video, to be judged by [`Shares::as_it_is`].
    pub async fn clip(&self, link: &Opened, id: i64) -> Result<Clip, Error> {
        if self.item(link, id).await?.kind == ItemKind::Photo {
            return Err(Error::NotFound);
        }
        let file = self.library.item_file(&link.maker, id).await?.ok_or(Error::NotFound)?;
        let split = self.library.item_file_at(&link.maker, id, 1).await?.is_some();
        let path = PathBuf::from(file.path);
        let size = std::fs::metadata(&path).map_err(|_| Error::NotFound)?.len();
        Ok(Clip { path, size, split, info: file.info })
    }

    /// Every file of a shared video, in order, for a stream made from them.
    pub async fn files(&self, link: &Opened, id: i64) -> Result<Vec<wms_library::MediaFile>, Error> {
        if self.item(link, id).await?.kind == ItemKind::Photo {
            return Err(Error::NotFound);
        }
        Ok(self.library.media_files(&link.maker, id).await?)
    }

    /// The clip's file, when a browser plays it unchanged and it says nothing about where it was made. None when it
    /// would have to be converted first, or when that can't be told.
    pub async fn as_it_is(&self, clip: Clip) -> Result<Option<ClipFile>, Error> {
        let checked = self.checked.clone();
        tokio::task::spawn_blocking(move || {
            let Clip { path, size, split, info } = clip;
            let mut info = info.filter(|_| !split)?;
            wms_media::webm::settle(&mut info, &path);
            if !plays_in_a_browser(&info) {
                return None;
            }
            let content_type = checked.content_type(&path)?;
            Some(ClipFile { path, size, content_type })
        })
        .await
        .map_err(|e| Error::Broken(e.to_string()))
    }
}

fn plays_in_a_browser(info: &MediaInfo) -> bool {
    use wms_play::plan::{Method, PlanRequest, SubtitleWish, plan, web_browser};
    let request = PlanRequest { subtitle: SubtitleWish::Off, ..PlanRequest::default() };
    plan(info, &web_browser(), &request).method == Method::Direct
}
