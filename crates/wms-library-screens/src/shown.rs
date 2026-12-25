// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A title as a page shows it: the one shape every card style reads. Everything a list needs about the viewer (where they
//! got to, what is on their Watch later list, how many episodes are left) is asked once for the whole list.

use std::collections::{BTreeMap, HashMap};

use witty_screens as ws;
use wms_core::{Core, Feature, LibraryKind, Viewer};
use wms_library::{Counts, Home, Item, ItemKind, ItemSource, Library, Progress};
use wms_screens::Ask;

/// A text made safe to put in a route's query: everything but letters, digits and `-_.~` is written as %XX.
pub fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => char::from(b).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// What the kinds of library hold at the top of their lists.
pub fn kinds_for(kind: LibraryKind) -> Vec<ItemKind> {
    match kind {
        LibraryKind::Shows | LibraryKind::Anime => vec![ItemKind::Show],
        LibraryKind::Music | LibraryKind::Audiobooks | LibraryKind::Podcasts => vec![ItemKind::Album],
        LibraryKind::Books => vec![ItemKind::Book, ItemKind::Comic],
        LibraryKind::Photos => vec![ItemKind::Photo],
        LibraryKind::Movies
        | LibraryKind::Discs
        | LibraryKind::Videos
        | LibraryKind::Commercials
        | LibraryKind::Shorts
        | LibraryKind::MusicVideos => vec![ItemKind::Movie, ItemKind::Video],
        LibraryKind::Channels | LibraryKind::Radio | LibraryKind::Games => Vec::new(),
    }
}

/// What a viewer's pages need to know about them, read once for a list.
pub(crate) struct Shown<'a> {
    pub library: &'a Library,
    pub core: &'a Core,
    pub ask: &'a Ask,
}

/// What is known about a list's titles.
#[derive(Default)]
struct Known {
    /// The creators of the videos that have one.
    creators: HashMap<i64, wms_library::CreatorMark>,
    progress: HashMap<i64, Progress>,
    later: std::collections::HashSet<i64>,
    sources: BTreeMap<i64, ItemSource>,
    homes: HashMap<i64, Home>,
    counts: HashMap<i64, Counts>,
    /// Whose picture shows an artist.
    faces: HashMap<i64, i64>,
    /// The albums that have a cover, for their songs that have no picture of their own.
    covers: std::collections::HashSet<i64>,
    kinds: HashMap<i64, LibraryKind>,
    /// Their screen time is over: nothing offers to play.
    no_play: bool,
    /// An administrator's titles can be sent to the transcode manager that is set up.
    send: bool,
}

impl Shown<'_> {
    fn viewer(&self) -> &Viewer {
        &self.ask.viewer
    }

    /// Whether the viewer's screen time is over.
    pub(crate) async fn no_play(&self) -> bool {
        let id = self.viewer().account.id;
        self.core.screen_time(self.viewer(), id).await.is_ok_and(|v| !v.allowed)
    }

    /// The kinds of the viewer's libraries, by number.
    pub(crate) async fn library_kinds(&self) -> HashMap<i64, LibraryKind> {
        match self.core.libraries(self.viewer()).await {
            Ok(list) => list.into_iter().map(|l| (l.id, l.kind)).collect(),
            Err(_) => HashMap::new(),
        }
    }

    async fn know(&self, list: &[Item]) -> Result<Known, wms_library::Error> {
        let ids: Vec<i64> = list.iter().map(|i| i.id).collect();
        let of_kind = |kinds: &[ItemKind]| -> Vec<i64> {
            list.iter().filter(|i| kinds.contains(&i.kind)).map(|i| i.id).collect()
        };
        let viewer = self.viewer();
        let discs = of_kind(&[ItemKind::Movie, ItemKind::Video]);
        let (episodes, held) =
            (of_kind(&[ItemKind::Episode]), of_kind(&[ItemKind::Show, ItemKind::Season, ItemKind::Album]));
        let mut known = Known {
            progress: self.library.progress_of(viewer, &ids).await?,
            later: self.library.on_watch_later(viewer, &ids).await?,
            sources: self.library.item_sources(&discs).await?,
            homes: self.library.homes_of(&episodes).await?,
            counts: self.library.counts(viewer, &held).await?,
            faces: self.library.artist_pictures(viewer, &of_kind(&[ItemKind::Artist])).await?,
            covers: {
                let bare = |i: &&Item| i.kind == ItemKind::Track && i.pictures.is_empty();
                let albums: Vec<i64> = list.iter().filter(bare).filter_map(|i| i.parent_id).collect();
                if albums.is_empty() {
                    std::collections::HashSet::new()
                } else {
                    self.library.picture_marks(albums).await?.into_keys().collect()
                }
            },
            kinds: self.library_kinds().await,
            no_play: false,
            creators: HashMap::new(),
            send: viewer.is_admin() && self.library.manager_link().await.is_ok_and(|l| l.enabled && !l.url.is_empty()),
        };
        known.creators = self.library.creator_marks(of_kind(&[ItemKind::Movie, ItemKind::Video])).await?;
        if list.iter().any(|i| i.kind.playable()) {
            known.no_play = self.no_play().await;
        }
        Ok(known)
    }

    /// The titles as a page shows them.
    pub(crate) async fn items(&self, list: Vec<Item>) -> Result<Vec<ws::Item>, wms_library::Error> {
        if list.is_empty() {
            return Ok(Vec::new());
        }
        let known = self.know(&list).await?;
        let secret = match list.iter().any(|i| i.kind == ItemKind::Episode) {
            true => self.core.my_preferences(self.viewer()).await.map(|p| p.spoilers).unwrap_or_default(),
            false => wms_core::Spoilers::Shown,
        };
        let one = |mut i: Item| {
            let begun = known.progress.get(&i.id).is_some_and(|p| p.watched || p.position_ms > 0);
            if begun || secret == wms_core::Spoilers::Shown || i.kind != ItemKind::Episode {
                return self.one(&i, &known);
            }
            i.keep_secret(secret);
            let mut shown = self.one(&i, &known);
            // The show's own picture stands in for the episode's.
            if let Some(home) = known.homes.get(&i.id) {
                let url = |role: &str| format!("/api/v2/pictures/{}-{role}", home.show);
                shown.images.insert("backdrop".into(), url("backdrop"));
                shown.images.insert("poster".into(), url("poster"));
            }
            shown
        };
        Ok(list.into_iter().map(one).collect())
    }

    /// One title, with what is known of it.
    pub(crate) async fn item(&self, one: Item) -> Result<ws::Item, wms_library::Error> {
        Ok(self.items(vec![one]).await?.pop().unwrap_or_default())
    }

    fn can(&self, play: bool) -> Vec<String> {
        let limits = &self.viewer().limits;
        let mut can = Vec::new();
        if play {
            can.push("play".to_owned());
        }
        if limits.can(Feature::Downloads) {
            can.push("download".into());
        }
        if limits.can(Feature::Sharing) {
            can.push("share".into());
        }
        if play {
            can.extend(["watchLater".to_owned(), "watched".into()]);
            if limits.can(Feature::RemoteControl) {
                can.push("playOn".into());
            }
            if limits.can(Feature::WatchParties) {
                can.push("watchParty".into());
            }
        } else {
            can.extend(["watchLater".to_owned(), "watched".into()]);
        }
        can
    }

    fn one(&self, i: &Item, known: &Known) -> ws::Item {
        let id = i.id.to_string();
        let library_kind = known.kinds.get(&i.library_id).copied();
        let disc = known.sources.get(&i.id).is_some_and(|s| s.disc_kind.is_some() && s.source != "file");
        // As the limits have it: what a module calls a game, and everything in a games library.
        let game = i.module_kind.as_deref() == Some("game") || library_kind == Some(LibraryKind::Games);
        let kind = match i.kind {
            _ if game => "game",
            ItemKind::Movie if disc => "disc",
            ItemKind::Movie => "movie",
            ItemKind::Video | ItemKind::Extra => "video",
            ItemKind::Show => "show",
            ItemKind::Season => "season",
            ItemKind::Episode => "episode",
            ItemKind::Artist => "artist",
            ItemKind::Album => "album",
            ItemKind::Track => match library_kind {
                Some(LibraryKind::Audiobooks) => "audiobook",
                Some(LibraryKind::Podcasts) => "podcast",
                _ => "track",
            },
            ItemKind::Photo => "photo",
            ItemKind::Book | ItemKind::Comic => "book",
        };
        let mut out = ws::Item {
            id: id.clone(),
            kind: kind.into(),
            title: i.title.clone(),
            overview: i.overview.clone().unwrap_or_default(),
            tagline: i.tagline.clone().filter(|t| !is_licence(t)).unwrap_or_default(),
            content_rating: i.content_rating.clone().unwrap_or_default(),
            runtime_sec: i.runtime_ms.map_or(0.0, |ms| ms as f64 / 1000.0),
            genres: i.genres.clone(),
            studio: i.network.clone().or_else(|| i.studios.first().cloned()).unwrap_or_default(),
            rating: i.rating.unwrap_or(0.0),
            route: format!("/item/{id}"),
            ..ws::Item::default()
        };
        if let Some(year) = i.year.filter(|y| *y > 0) {
            out.year = year;
            out.subtitle = year.to_string();
        }
        self.pictures(i, &mut out);
        match i.kind {
            ItemKind::Show => {
                out.route = format!("/show/{id}");
                let k = known.counts.get(&i.id).copied().unwrap_or_default();
                (out.count, out.unwatched) = (k.total, k.unwatched);
                out.watched = k.total > 0 && k.unwatched == 0;
                out.can = self.can(false);
            }
            ItemKind::Season => {
                if let Some(show) = i.parent_id {
                    out.route = format!("/show/{show}");
                }
                out.season = i.number.unwrap_or(0);
                let k = known.counts.get(&i.id).copied().unwrap_or_default();
                (out.count, out.unwatched) = (k.total, k.unwatched);
            }
            ItemKind::Episode => {
                out.season = known.homes.get(&i.id).map_or(0, |h| h.season);
                out.episode = i.number.unwrap_or(0);
                out.episode_end = i.number_end.filter(|e| *e > out.episode).unwrap_or(0);
                if let Some(home) = known.homes.get(&i.id) {
                    out.show_title = home.show_title.clone();
                    out.show_id = home.show.to_string();
                }
                out.subtitle = format!("S{} E{}", out.season, out.episode);
                if !out.show_title.is_empty() {
                    out.subtitle = format!("{} \u{b7} {}", out.show_title, out.subtitle);
                }
            }
            ItemKind::Artist => {
                let name = i.title.clone();
                out.artist = name.clone();
                out.route = format!("/artist/{}?name={}", i.library_id, encode(&name));
                out.subtitle.clear();
                if let Some(face) = known.faces.get(&i.id) {
                    let url = format!("/api/v2/pictures/{face}-poster");
                    out.images.insert("poster".into(), url.clone());
                    out.images.insert("square".into(), url);
                    out.poster_titled = false;
                }
            }
            ItemKind::Album => {
                let artist = i.album_artist.clone().or_else(|| i.artist.clone()).unwrap_or_default();
                out.route = format!("/album/{}?artist={}&album={}", i.library_id, encode(&artist), encode(&i.title));
                if !artist.is_empty() {
                    out.artist_route = format!("/artist/{}?name={}", i.library_id, encode(&artist));
                    out.subtitle.clone_from(&artist);
                }
                out.artist = artist;
                out.count = known.counts.get(&i.id).map_or(0, |k| k.total);
            }
            ItemKind::Track => {
                let artist = i.artist.clone().or_else(|| i.album_artist.clone()).unwrap_or_default();
                out.subtitle.clone_from(&artist);
                out.artist = artist;
                out.track = i.number.unwrap_or(0);
                out.disc = i.disc_number.unwrap_or(0);
                if let Some(album) = i.parent_id.filter(|a| i.pictures.is_empty() && known.covers.contains(a)) {
                    out.images.insert("poster".into(), format!("/api/v2/pictures/{album}-poster"));
                }
                if let Some(p) = out.images.get("poster").cloned() {
                    out.images.insert("square".into(), p);
                }
            }
            ItemKind::Book | ItemKind::Comic => {
                if let Some(author) = i.album_artist.clone().or_else(|| i.artist.clone()) {
                    out.subtitle = author;
                }
            }
            _ => {}
        }
        if let Some(c) = known.creators.get(&i.id) {
            out.artist = c.creator.clone();
            out.artist_route = format!("/creator/{}", c.creator_id);
            if c.has_avatar {
                out.images.insert("avatar".into(), format!("/api/v2/creators/{}/art/avatar", c.creator_id));
            }
            let views = u64::try_from(c.views).ok().filter(|n| *n > 0);
            let views = views.map(|n| wms_words::counted("{count} view", "{count} views", n));
            let parts =
                [Some(wms_words::isolate(&c.creator)), views, age(&c.upload_date, jiff::ZonedDateTime::now().date())];
            out.subtitle = parts.into_iter().flatten().collect::<Vec<_>>().join(" \u{b7} ");
        }
        if let Some(p) = known.progress.get(&i.id) {
            out.watched = p.watched;
            if !p.watched && p.position_ms > 0 {
                if let Some(runtime) = i.runtime_ms.filter(|r| *r > 0) {
                    out.progress = (p.position_ms as f64 / runtime as f64).min(1.0);
                }
                out.resume_sec = wms_library::resume_at(Some(*p), i.runtime_ms) as f64 / 1000.0;
            }
        }
        if matches!(i.kind, ItemKind::Movie | ItemKind::Episode) {
            let (w, h) = (i.width.unwrap_or(0), i.height.unwrap_or(0));
            if w >= 3800 || h >= 2100 {
                out.badges.push("4K".into());
            } else if w >= 1900 || h >= 1000 {
                out.badges.push("HD".into());
            }
        }
        if i.kind.playable() && !matches!(i.kind, ItemKind::Photo) {
            out.play_id = id;
            out.can = self.can(true);
            // A book is read by one person: there is nothing to keep in step.
            if matches!(i.kind, ItemKind::Book | ItemKind::Comic) {
                out.can.retain(|c| c != "watchParty");
            }
        }
        if known.send && matches!(i.kind, ItemKind::Movie | ItemKind::Episode | ItemKind::Video) {
            out.actions.push(ws::ItemAction {
                id: "sendToTranscodeManager".into(),
                label: "Send to the transcode manager".into(),
                action: Some(ws::Action::command(crate::transcode::SEND, out.id.clone())),
                ..ws::ItemAction::default()
            });
        }
        out.in_watch_later = known.later.contains(&i.id);
        if known.no_play {
            unplayable(&mut out);
        }
        out
    }

    fn pictures(&self, i: &Item, out: &mut ws::Item) {
        // The ids are the ones getPicture takes, as the items API gives them: a title's number and what the picture is for.
        // The picture route serves a cover as the poster and a poster as the backdrop when there is no other.
        let has = |role: &str| i.pictures.iter().any(|r| r == role);
        let url = |role: &str| format!("/api/v2/pictures/{}-{role}", i.id);
        // A photo is its own picture: the picture route draws it from the photo's file, with no picture kept for it.
        let photo = i.kind == ItemKind::Photo;
        if photo || has("poster") || has("cover") {
            out.images.insert("poster".into(), url("poster"));
            out.poster_titled = !photo && i.poster_titled;
            if photo || i.kind.is_music() {
                out.images.insert("square".into(), url("poster"));
            }
        }
        if has("backdrop") {
            out.images.insert("backdrop".into(), url("backdrop"));
        } else if has("thumbnail") {
            out.images.insert("backdrop".into(), url("thumbnail"));
        }
        if has("logo") {
            out.images.insert("logo".into(), url("logo"));
        }
    }
}

/// How long ago a day (`YYYY-MM-DD`) was, in the largest whole unit. None for a day that can't be read or is to come.
fn age(day: &str, today: jiff::civil::Date) -> Option<String> {
    let then: jiff::civil::Date = day.get(..10)?.parse().ok()?;
    let days = u64::try_from(then.until(today).ok()?.get_days()).ok()?;
    Some(match days {
        0 => "Today".to_owned(),
        1..7 => wms_words::counted("{count} day ago", "{count} days ago", days),
        7..30 => wms_words::counted("{count} week ago", "{count} weeks ago", days / 7),
        30..365 => wms_words::counted("{count} month ago", "{count} months ago", (days / 30).min(11)),
        _ => wms_words::counted("{count} year ago", "{count} years ago", days / 365),
    })
}

/// Takes what plays out of an item: the profile's screen time is over.
pub(crate) fn unplayable(item: &mut ws::Item) {
    item.play_id.clear();
    item.next_id.clear();
    item.can.retain(|c| !matches!(c.as_str(), "play" | "playOn" | "watchParty"));
}

/// A person's photo, as the picture ids getPicture takes: `person-{number}`. Nothing when they have none.
pub(crate) fn person_images(id: i64, photo: bool) -> std::collections::BTreeMap<String, String> {
    if !photo {
        return Default::default();
    }
    let url = format!("/api/v2/pictures/person-{id}");
    [("poster".to_owned(), url.clone()), ("square".to_owned(), url)].into()
}

/// Whether a tagline is only the licence a title is given away under, as files of free films often have it. It is a fact
/// about the title, not its line.
pub(crate) fn is_licence(tagline: &str) -> bool {
    let words = tagline.trim().to_lowercase().replace('-', " ");
    let by_name = ["cc by", "cc0", "creative commons", "public domain"]
        .iter()
        .any(|l| words.strip_prefix(l).is_some_and(|rest| !rest.starts_with(char::is_alphabetic)));
    by_name && words.chars().count() <= 60 && !words.ends_with(['!', '?'])
}

#[cfg(test)]
mod tests {
    use super::is_licence;

    #[test]
    fn a_licence_is_no_tagline() {
        for yes in ["CC BY 3.0", "CC-BY-SA 4.0", "CC0", "Creative Commons Attribution", "Public Domain"] {
            assert!(is_licence(yes), "{yes}");
        }
        for no in
            ["", "CC Byron rides again", "Free at last", "The licence to thrill", "Public domain? Not this house!"]
        {
            assert!(!is_licence(no), "{no}");
        }
    }
}
