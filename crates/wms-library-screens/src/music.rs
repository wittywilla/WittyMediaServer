// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the music pages have beside the catalogue's rows: an artist's top songs, singles and albums, an album's other
//! versions, and what a song in a list offers.

use witty_screens::{self as ws, PropsExt};
use wms_core::Role;
use wms_library::{Browse, BrowseSort, ItemKind};
use wms_screens::{Ask, SourceError, SourceResult};

use crate::shown::encode;
use crate::sources::{cut, merged, sort_of};
use crate::{LibrarySources, failed};

/// The source types answered here.
pub(crate) const TYPES: &[&str] = &["server.artistTop", "server.artistAlbums", "server.albumVersions"];

/// The most songs of a single or an EP. A release says nowhere which it is, so its length does.
const EP_SONGS: i64 = 6;
/// How many songs lead an artist's page.
const TOP: usize = 10;

fn action(id: &str, label: &str, icon: &str, does: ws::Action) -> ws::ItemAction {
    ws::ItemAction {
        id: id.into(),
        label: label.into(),
        icon: icon.into(),
        action: Some(does),
        ..ws::ItemAction::default()
    }
}

/// The way to the lists a song can be put in: only for who may make playlists, so not a guest or a child.
pub(crate) fn to_playlist(ask: &Ask, song: &str) -> Option<ws::ItemAction> {
    let open = ws::Action::navigate(format!("/save-to/{song}"));
    ask.viewer.account.role.is_adult().then(|| action("playlist", "Add to a playlist", "list", open))
}

/// The way to the page of whoever a song is by.
pub(crate) fn to_artist(library: i64, name: Option<&str>) -> Option<ws::ItemAction> {
    let name = name.filter(|n| !n.is_empty())?;
    let open = ws::Action::navigate(format!("/artist/{library}?name={}", encode(name)));
    Some(action("artist", "Go to artist", "artist", open))
}

/// An album's name without what only says which version it is: "(Deluxe Edition)", "[Remastered 2011]", "- Live".
fn bare(title: &str) -> String {
    let mut out = String::new();
    let mut depth = 0u32;
    for c in title.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let lower = out.to_lowercase();
    let cut_at = [" - ", " \u{2013} "].iter().filter_map(|dash| lower.rfind(dash)).find(|at| {
        let rest = &lower[*at..];
        ["remaster", "deluxe", "edition", "version", "live", "expanded", "anniversary", "mono", "stereo"]
            .iter()
            .any(|word| rest.contains(word))
    });
    let name = cut_at.map_or(lower.as_str(), |at| &lower[..at]);
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl LibrarySources {
    pub(crate) async fn music_page(&self, ask: &Ask, req: ws::SourceRequest) -> Result<SourceResult, SourceError> {
        let all = merged(&req.source, &req.filter);
        let artist = all.text("artist").to_owned();
        let Some((library, _)) = self.library_of(ask, &all).await else { return Ok(SourceResult::default()) };
        if artist.is_empty() {
            return Ok(SourceResult::default());
        }
        let query = Browse {
            library: Some(library),
            kinds: vec![ItemKind::Album],
            artist: Some(artist.clone()),
            sort: BrowseSort::Newest,
            limit: 500,
            ..Browse::default()
        };
        match req.source.text("type") {
            "server.artistTop" => {
                let query =
                    Browse { kinds: vec![ItemKind::Track], sort: BrowseSort::Plays, played: true, limit: TOP, ..query };
                let found = self.library.browse(&ask.viewer, query).await.map_err(failed)?;
                let mut shown = self.shown(ask).items(found.items).await.map_err(failed)?;
                self.song_actions(ask, &mut shown).await?;
                Ok(cut(shown, &req))
            }
            "server.artistAlbums" => {
                let singles = req.source.text("part") == "singles";
                let sort = all.text_or("sort", "newest");
                let query = Browse {
                    sort: if sort == "newest" { BrowseSort::Newest } else { sort_of(sort) },
                    descending: all.flag("desc", false),
                    ..query
                };
                let found = self.library.browse(&ask.viewer, query).await.map_err(failed)?;
                let mut shown = self.shown(ask).items(found.items).await.map_err(failed)?;
                shown.retain(|a| (a.count > 0 && a.count <= EP_SONGS) == singles);
                Ok(cut(shown, &req))
            }
            _ => {
                let title = all.text("album").to_owned();
                let name = bare(&title);
                let found = self.library.browse(&ask.viewer, query).await.map_err(failed)?;
                let others = found.items.into_iter().filter(|a| a.title != title && bare(&a.title) == name).collect();
                Ok(cut(self.shown(ask).items(others).await.map_err(failed)?, &req))
            }
        }
    }

    /// Gives songs in a list what an album's page offers for them: next, the queue, a heart, a station of songs like it
    /// and the way to its artist and album. A grown-up may add it to a playlist. Nothing that plays is offered once screen time is over.
    pub(crate) async fn song_actions(&self, ask: &Ask, songs: &mut [ws::Item]) -> Result<(), SourceError> {
        if songs.is_empty() {
            return Ok(());
        }
        let ids: Vec<i64> = songs.iter().filter_map(|s| s.id.parse().ok()).collect();
        let guest = ask.viewer.account.role == Role::Guest;
        let liked: Vec<String> = match guest {
            true => Vec::new(),
            false => {
                let known = self.library.reactions(&ask.viewer, ids.clone()).await.map_err(failed)?;
                known.into_iter().filter(|(_, v)| *v > 0).map(|(id, _)| id.to_string()).collect()
            }
        };
        let of = self.library.items_among(&ask.viewer, ids).await.map_err(failed)?;
        for song in songs.iter_mut().filter(|s| s.kind == "track") {
            if song.can.iter().any(|c| c == "play") {
                let id = song.id.clone();
                song.actions.extend([
                    action("next", "Play next", "list", ws::Action::command("queue.next", id.clone())),
                    action("queue", "Add to queue", "plus", ws::Action::command("queue.add", id.clone())),
                    action("station", "Start a station", "radio", ws::Action::play(id).with("radio", true)),
                ]);
            }
            if !guest {
                let on = liked.contains(&song.id);
                let (op, label) = if on { ("song.unlike", "Unlike") } else { ("song.like", "Like") };
                song.actions.push(action("like", label, "heart", ws::Action::command(op, song.id.clone())));
            }
            if let Some(add) = to_playlist(ask, &song.id) {
                song.actions.push(add);
            }
            let Some(own) = of.iter().find(|i| i.id.to_string() == song.id) else { continue };
            let by = own.album_artist.as_deref().or(own.artist.as_deref());
            if let Some(go) = to_artist(own.library_id, by) {
                song.actions.push(go);
            }
            if let Some(album) = own.album.as_deref().filter(|a| !a.is_empty()) {
                let by = own.album_artist.as_deref().or(own.artist.as_deref()).unwrap_or_default();
                let route = format!("/album/{}?artist={}&album={}", own.library_id, encode(by), encode(album));
                song.actions.push(action("album", "Go to album", "album", ws::Action::navigate(route)));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::bare;

    #[test]
    fn versions_of_an_album_have_one_name() {
        for title in
            ["Quiet Rooms", "Quiet Rooms (Deluxe Edition)", "quiet rooms [Remastered 2011]", "Quiet Rooms - Live"]
        {
            assert_eq!(bare(title), "quiet rooms", "{title}");
        }
        assert_ne!(bare("Quiet Rooms II"), "quiet rooms");
        assert_eq!(bare("Quiet - Rooms"), "quiet - rooms");
    }
}
