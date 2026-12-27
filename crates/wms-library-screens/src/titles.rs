// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a title's page is about, a show's seasons and the choices of a library's filters.

use witty_screens as ws;
use wms_library::{BrowseSort, ItemKind, Link, Stage};
use wms_screens::{Ask, Facet, Item, SourceError, Subject, Titles};
use wms_words::counted;

use crate::sources::collection_card;
use crate::{Answer, LibrarySources, failed};

impl LibrarySources {
    async fn subject_of(&self, ask: &Ask) -> Result<Subject, SourceError> {
        let param = |key: &str| ask.params.get(key).map(String::as_str).unwrap_or_default();
        let number =
            |key: &str| param(key).strip_prefix("show-").unwrap_or(param(key)).parse::<i64>().ok().filter(|n| *n > 0);
        let viewer = &ask.viewer;
        let kinds = self.shown(ask).library_kinds().await;
        let word = |library: i64| kinds.get(&library).map(|k| k.word().to_owned()).unwrap_or_default();
        let subject = |item: Item, library: i64| Subject {
            library_kind: word(library),
            media_kind: item.kind.clone(),
            item,
            library,
            ..Subject::default()
        };
        if !param("person").is_empty() {
            let id = number("person").ok_or(SourceError::NotFound)?;
            let p = self.library.person(viewer, id).await.map_err(failed)?;
            let item = Item {
                id: p.id.to_string(),
                kind: "person".into(),
                title: p.name,
                born: p.born,
                died: p.died,
                known_for: p.known_for,
                count: p.titles,
                route: format!("/person/{id}"),
                images: crate::shown::person_images(id, p.photo),
                ..Item::default()
            };
            return Ok(subject(item, 0));
        }
        if !param("collection").is_empty() {
            let id = number("collection").ok_or(SourceError::NotFound)?;
            let c = self.library.collection(viewer, id).await.map_err(failed)?;
            let mut item = collection_card(&c);
            item.overview = c.description.clone();
            item.subtitle.clear();
            if viewer.limits.can(wms_core::Feature::Sharing) {
                item.can = vec!["share".into()];
            }
            // Play and Shuffle: only for a list that holds something this person can play now.
            if self.library.collection_plays(viewer, id).await.map_err(failed)? && !self.shown(ask).no_play().await {
                item.can.insert(0, "play".into());
            }
            if let Some(cover) = c.cover_id {
                item.images.insert("poster".into(), format!("/api/v2/pictures/{cover}-poster"));
            }
            return Ok(subject(item, 0));
        }
        let by_name = |kind: ItemKind, title: &str, artist: Option<&str>| {
            let library = number("library").unwrap_or(0);
            let (title, artist) = (title.to_owned(), artist.map(str::to_owned));
            async move { self.library.named(viewer, library, kind, &title, artist.as_deref()).await.map(|i| (i, library)) }
        };
        if !param("album").is_empty() {
            let (found, library) =
                by_name(ItemKind::Album, param("album"), Some(param("artist"))).await.map_err(failed)?;
            let id = found.id;
            let mut item = self.album(ask, found).await?;
            item.actions.extend(self.title_buttons(ask, id, &item, library).await?);
            return Ok(subject(item, library));
        }
        if !param("artist").is_empty()
            && param("item").is_empty()
            && param("show").is_empty()
            && param("collection").is_empty()
        {
            let (found, library) = by_name(ItemKind::Artist, param("artist"), None).await.map_err(failed)?;
            let first = self
                .library
                .browse(
                    viewer,
                    wms_library::Browse {
                        library: Some(library),
                        kinds: vec![ItemKind::Track],
                        artist: Some(found.title.clone()),
                        limit: 1,
                        ..Default::default()
                    },
                )
                .await
                .map_err(failed)?;
            let artist = found.id;
            let mut item = self.shown(ask).item(found).await.map_err(failed)?;
            if viewer.is_admin() {
                item.actions.extend(add_specials(ask, artist));
            }
            self.about_artist(ask, artist, &mut item).await;
            if let Some(first) = first.items.first() {
                item.play_id = first.id.to_string();
                item.can = vec!["play".into()];
                if self.shown(ask).no_play().await {
                    crate::shown::unplayable(&mut item);
                }
            }
            return Ok(subject(item, library));
        }
        let id = if param("item").is_empty() { number("show") } else { number("item") }.ok_or(SourceError::NotFound)?;
        let mut found = self.library.item(viewer, id).await.map_err(failed)?;
        // The title's own words in the device's language, before the page's rules about spoilers.
        let reads = wms_words::wanted(self.core.ui_language(), &ask.locale);
        self.library.translate_item(&mut found, &reads).await;
        let library = found.library_id;
        // The word of the module that claimed it, which its own buttons and pages are for.
        let claimed = found.module_kind.clone();
        let is_show = found.kind == ItemKind::Show;
        let is_artist = found.kind == ItemKind::Artist;
        let is_episode = found.kind == ItemKind::Episode;
        // The show a season is of.
        let season_of = found.parent_id.filter(|_| found.kind == ItemKind::Season);
        let mut item = match found.kind {
            ItemKind::Album => self.album(ask, found).await?,
            _ => self.shown(ask).item(found).await.map_err(failed)?,
        };
        if is_artist {
            self.about_artist(ask, id, &mut item).await;
        }
        if is_show {
            self.plays_next(ask, id, None, &mut item).await?;
        }
        // Which show it is of, under its own name.
        if is_episode && item.tagline.is_empty() {
            item.tagline.clone_from(&item.show_title);
        }
        if let Some(show) = season_of {
            self.of_its_show(ask, show, &mut item).await?;
            let season = Some(item.season);
            self.plays_next(ask, show, season, &mut item).await?;
        }
        item.actions.extend(self.title_buttons(ask, id, &item, library).await?);
        let mut about = subject(item, library);
        // Modules may be for discs alone, by how they are kept: `dvd-iso`, `bluray-folder`. What a module claimed is
        // known by its word for it too.
        if let Ok(from) = self.library.item_source(id).await
            && let Some(disc) = from.disc_kind
        {
            about.kinds = match from.source {
                "disc-image" if disc == "cd" => vec!["cd-image".into()],
                "disc-image" => vec![format!("{disc}-iso")],
                "disc-folder" => vec![format!("{disc}-folder")],
                _ => Vec::new(),
            };
        }
        if let Some(word) = claimed.filter(|w| !w.is_empty() && *w != about.media_kind && !about.kinds.contains(w)) {
            about.kinds.push(word);
        }
        Ok(about)
    }

    /// Play on a show's or a season's page starts the next episode to watch there, or the first. The episodes are read
    /// under the viewer's limits, and nothing is offered once screen time is over.
    async fn plays_next(&self, ask: &Ask, show: i64, season: Option<i64>, item: &mut Item) -> Result<(), SourceError> {
        let viewer = &ask.viewer;
        // Without a season, the one to watch is picked, as the page's list of episodes does.
        let (episodes, _) = self.library.season_episodes(viewer, show, season, 0, 500).await.map_err(failed)?;
        let ids: Vec<i64> = episodes.items.iter().map(|e| e.id).collect();
        let kept = self.library.progress_of(viewer, &ids).await.map_err(failed)?;
        let next = ids.iter().copied().find(|e| !kept.get(e).is_some_and(|p| p.watched)).or(ids.first().copied());
        if let Some(next) = next {
            item.next_id = next.to_string();
            item.can.insert(0, "play".into());
            // Another device plays that same episode.
            if viewer.limits.can(wms_core::Feature::RemoteControl) {
                item.can.push("playOn".into());
            }
            if self.shown(ask).no_play().await {
                crate::shown::unplayable(item);
            }
        }
        Ok(())
    }

    /// A season's page says whose it is, and has the show's pictures and facts where it has none of its own.
    async fn of_its_show(&self, ask: &Ask, show: i64, item: &mut Item) -> Result<(), SourceError> {
        let found = self.library.item(&ask.viewer, show).await.map_err(failed)?;
        let of = self.shown(ask).item(found).await.map_err(failed)?;
        for (kind, url) in of.images {
            item.images.entry(kind).or_insert(url);
        }
        if item.title.is_empty() {
            item.title = season_title(item.season);
        }
        if item.tagline.is_empty() {
            item.tagline.clone_from(&of.title);
        }
        (item.show_id, item.show_title) = (of.id, of.title);
        if item.year == 0 {
            item.year = of.year;
        }
        if item.content_rating.is_empty() {
            item.content_rating = of.content_rating;
        }
        if item.genres.is_empty() {
            item.genres = of.genres;
        }
        if item.rating <= 0.0 {
            item.rating = of.rating;
        }
        Ok(())
    }

    /// An album for its page: as long as its songs together, and played from the first.
    async fn album(&self, ask: &Ask, found: wms_library::Item) -> Result<Item, SourceError> {
        let (viewer, id, found_library) = (&ask.viewer, found.id, found.library_id);
        let songs = wms_library::Browse {
            parent: Some(id),
            kinds: vec![ItemKind::Track],
            sort: BrowseSort::Number,
            limit: 1,
            ..Default::default()
        };
        let first = self.library.browse(viewer, songs).await.map_err(failed)?;
        let mut item = self.shown(ask).item(found).await.map_err(failed)?;
        if let Some(ms) = self.library.album_runtime(viewer, id).await.map_err(failed)? {
            item.runtime_sec = ms as f64 / 1000.0;
        }
        // A book part way through is resumed at its chapter, and says how far it is.
        let kinds = self.shown(ask).library_kinds().await;
        if kinds.get(&found_library) == Some(&wms_core::LibraryKind::Audiobooks)
            && let Some(place) = self.library.book_place(viewer, id).await.map_err(failed)?
            && !self.shown(ask).no_play().await
        {
            item.play_id = place.track.to_string();
            item.can = vec!["play".into()];
            if viewer.limits.can(wms_core::Feature::RemoteControl) {
                item.can.push("playOn".into());
            }
            item.progress = place.percent;
            item.resume_sec = place.position_ms.max(1000) as f64 / 1000.0;
        }
        // Play starts at the first song; the album page plays on from there.
        if let Some(first) = first.items.first().filter(|_| item.play_id.is_empty()) {
            item.play_id = first.id.to_string();
            item.can = vec!["play".into()];
            if viewer.limits.can(wms_core::Feature::RemoteControl) {
                item.can.push("playOn".into());
            }
            if self.shown(ask).no_play().await {
                crate::shown::unplayable(&mut item);
            }
        }
        Ok(item)
    }

    /// Fills in an artist's life story from what was looked up, when the library's own files tell none.
    async fn about_artist(&self, ask: &Ask, artist: i64, item: &mut Item) {
        if !item.overview.trim().is_empty() {
            return;
        }
        let Some(art) = &self.art else { return };
        if let Some(facts) = art.artist(&ask.viewer, artist).await.filter(|f| !f.bio.trim().is_empty()) {
            // The article is free to use when its source is named.
            item.overview = format!("{}\n\nFrom Wikipedia: {}", facts.bio.trim(), facts.url);
        }
    }

    /// The server's own buttons on a title's page, after those of the header: the trailer (CLI-307,
    /// CLI-342), the way back to the show and the library (CLI-272), and for an administrator the tools for this title
    /// (CLI-267, CLI-283, CLI-287). Extras are read under the viewer's limits; nothing to play is offered once screen
    /// time is over.
    async fn title_buttons(
        &self,
        ask: &Ask,
        id: i64,
        item: &Item,
        library: i64,
    ) -> Result<Vec<ws::ItemAction>, SourceError> {
        let button = |id: &str, icon: &str, label: &str, action: ws::Action| ws::ItemAction {
            id: id.into(),
            icon: icon.into(),
            label: label.into(),
            action: Some(action),
            ..ws::ItemAction::default()
        };
        let viewer = &ask.viewer;
        let mut out = Vec::new();
        let attached = self.library.attached_to(viewer, id, None).await.map_err(failed)?;
        // The trailer is offered by the header; every special feature has its row further down the page.
        if !self.shown(ask).no_play().await
            && let Some(e) = attached.iter().find(|a| a.link == Link::Extra && a.extra_type == "trailer")
        {
            let label = if e.label.is_empty() { "Play trailer".to_owned() } else { e.label.clone() };
            out.push(button(&format!("extra-{}", e.id), "movie", &label, ws::Action::play(e.id.to_string())));
        }
        if attached.iter().any(|a| a.link == Link::Version) {
            out.push(button("versions", "collection", "Versions", ws::Action::navigate(format!("/versions/{id}"))));
        }
        if matches!(item.kind.as_str(), "episode" | "season") && !item.show_id.is_empty() {
            out.push(button("toShow", "tv", "Go to the show", ws::Action::navigate(format!("/show/{}", item.show_id))));
        }
        if item.kind == "episode"
            && let Some(next) = self.episode_after(ask, item).await?
        {
            out.push(button("nextEpisode", "play", "Next episode", ws::Action::navigate(format!("/item/{next}"))));
        }
        if matches!(item.kind.as_str(), "artist" | "album" | "track")
            && let Some(song) = self.leading_song(ask, id, item).await?
        {
            if item.kind != "artist" {
                out.push(button("next", "list", "Play next", ws::Action::command("queue.next", id.to_string())));
            }
            out.push(button("station", "radio", "Start a station", ws::Action::play(song).with("radio", true)));
        }
        if library > 0 {
            out.push(button(
                "toLibrary",
                "library",
                "Go to the library",
                ws::Action::navigate(format!("/library/{library}")),
            ));
        }
        if viewer.account.role.is_adult() && matches!(item.kind.as_str(), "movie" | "video" | "episode") {
            let page = ws::Action::navigate(format!("/page/together%2Fseen%2F{id}"));
            out.push(button("together", "users", "We watched it together", page));
        }
        // The house's list, which a guest only reads. Here, so that every app offers it, TV apps included.
        if matches!(item.kind.as_str(), "movie" | "show") && viewer.account.role != wms_core::Role::Guest {
            let at = self.library.house_state(viewer, id).await.map_err(failed)?;
            let command = |name: &str| ws::Action::command(name, id.to_string());
            if !at.listed {
                out.push(button("house", "plus", "Add to the house's list", command("house.add")));
            } else if !at.voted {
                out.push(button("house", "plus", "Vote for it on the house's list", command("house.vote")));
            }
            if at.listed && at.may_remove {
                out.push(button("houseRemove", "trash", "Take off the house's list", command("house.remove")));
            }
        }
        // When there is someone to leave it for. It shows on their Home.
        if matches!(item.kind.as_str(), "movie" | "video" | "episode" | "show")
            && !self.library.note_people(viewer, id).await.map_err(failed)?.is_empty()
        {
            let page = ws::Action::navigate(format!("/page/note%2F{id}"));
            out.push(button("sendTo", "users", "Send to someone here", page));
        }
        // Administrators may always write it down; other adults see it once it is.
        if matches!(item.kind.as_str(), "movie" | "video" | "show" | "album")
            && (viewer.is_admin() || self.library.disc_place(viewer, id).await.map_err(failed)?.is_some())
        {
            let page = ws::Action::navigate(format!("/page/discs%2F{id}"));
            out.push(button("disc", "disc", "Where the disc is", page));
        }
        if viewer.is_admin() && !matches!(item.kind.as_str(), "track" | "photo") && item.id == id.to_string() {
            out.extend(add_specials(ask, id));
        }
        if viewer.is_admin() {
            let video = matches!(item.kind.as_str(), "movie" | "video" | "episode");
            if matches!(item.kind.as_str(), "movie" | "show" | "episode") {
                let editor = ws::Action::navigate(format!("/page/admin%2Ftitle%2F{id}"));
                out.push(button("edit", "settings", "Edit details", editor));
            }
            if video || item.kind == "show" {
                let which = if item.kind == "show" { format!("show-{id}") } else { id.to_string() };
                out.push(button(
                    "fixMatch",
                    "search",
                    "Fix the match",
                    ws::Action::navigate(format!("/manage/match/{which}")),
                ));
            }
            if item.kind == "show" {
                let find = ws::Action::command("intros.find", id.to_string());
                out.push(button("findIntros", "sparkles", "Find intros and credits", find));
                // Whether its page says which episodes aren't here, when some aren't.
                if let Some(of) = self.library.missing_of(viewer, id).await.map_err(failed)? {
                    let (label, op) = match of.quiet {
                        true => ("Show missing episodes", "missing.tell"),
                        false => ("Hide missing episodes", "missing.hush"),
                    };
                    out.push(button("gaps", "calendar", label, ws::Action::command(op, id.to_string())));
                }
            }
            if video {
                out.push(button(
                    "markers",
                    "clock",
                    "Intros and credits",
                    ws::Action::navigate(format!("/markers/{id}")),
                ));
                out.push(button("canvas", "photo", "Make a canvas", ws::Action::navigate(format!("/canvas/{id}"))));
            }
            if library > 0 {
                out.push(button(
                    "scan",
                    "history",
                    "Scan the library",
                    ws::Action::command("library.scan", library.to_string()),
                ));
            }
        }
        Ok(out)
    }

    /// The episode after this one: the next of its season, or the first of the season that follows.
    async fn episode_after(&self, ask: &Ask, item: &Item) -> Result<Option<i64>, SourceError> {
        let (viewer, Ok(show)) = (&ask.viewer, item.show_id.parse::<i64>()) else { return Ok(None) };
        let (here, _) = self.library.season_episodes(viewer, show, Some(item.season), 0, 5000).await.map_err(failed)?;
        let at = here.items.iter().position(|e| e.id.to_string() == item.id);
        if let Some(next) = at.and_then(|n| here.items.get(n + 1)) {
            return Ok(Some(next.id));
        }
        let seasons = self.library.seasons(viewer, show).await.map_err(failed)?;
        // Nothing follows the specials.
        let after = seasons.iter().filter(|s| item.season > 0 && s.number > item.season).map(|s| s.number).min();
        let Some(after) = after else { return Ok(None) };
        let (there, _) = self.library.season_episodes(viewer, show, Some(after), 0, 1).await.map_err(failed)?;
        Ok(there.items.first().map(|e| e.id))
    }

    /// The song a station of a song, an album or an artist starts from. None once screen time is over, and none for an
    /// audiobook or a podcast.
    async fn leading_song(&self, ask: &Ask, id: i64, item: &Item) -> Result<Option<String>, SourceError> {
        if self.shown(ask).no_play().await {
            return Ok(None);
        }
        let library = self.library.item(&ask.viewer, id).await.map_err(failed)?.library_id;
        if self.shown(ask).library_kinds().await.get(&library) != Some(&wms_core::LibraryKind::Music) {
            return Ok(None);
        }
        if item.kind == "track" {
            return Ok(Some(id.to_string()));
        }
        let query = wms_library::SongQuery {
            album: (item.kind == "album").then_some(id),
            artist: (item.kind == "artist").then_some(id),
            view: wms_library::SongView::MostPlayed,
            limit: Some(1),
            ..Default::default()
        };
        let mut songs = self.library.songs(&ask.viewer, query.clone()).await.map_err(failed)?.rows;
        if songs.is_empty() {
            let any = wms_library::SongQuery { view: wms_library::SongView::All, ..query };
            songs = self.library.songs(&ask.viewer, any).await.map_err(failed)?.rows;
        }
        Ok(songs.first().map(|s| s.id.to_string()))
    }

    async fn seasons_of(&self, ask: &Ask, show: String) -> Result<Vec<Item>, SourceError> {
        let id: i64 = show.strip_prefix("show-").unwrap_or(&show).parse().map_err(|_| SourceError::NotFound)?;
        let rows = match self.library.seasons(&ask.viewer, id).await {
            Ok(rows) => rows,
            // A show that isn't theirs to see has no seasons for them.
            Err(wms_library::Error::NotFound) => return Ok(Vec::new()),
            Err(e) => return Err(failed(e)),
        };
        Ok(rows
            .into_iter()
            .map(|s| {
                let title = if s.title.is_empty() { season_title(s.number) } else { s.title.clone() };
                Item {
                    id: format!("season-{}", s.number),
                    kind: "season".into(),
                    season: s.number,
                    title,
                    count: s.episodes,
                    unwatched: s.unwatched,
                    ..Item::default()
                }
            })
            .collect())
    }

    async fn facets_of(&self, ask: &Ask, library: String, fields: Vec<String>) -> Result<Vec<Facet>, SourceError> {
        let option = |value: &str, label: &str| ws::EnumOption {
            value: value.into(),
            label: label.into(),
            hint: String::new(),
            disabled: false,
        };
        let min_rating = Facet {
            id: "minRating".into(),
            label: "Score".into(),
            options: [9, 8, 7, 6, 5].iter().map(|n| option(&n.to_string(), &format!("{n}+"))).collect(),
        };
        let year_now = i64::from(jiff::ZonedDateTime::now().year());
        if library.is_empty() {
            // A page that isn't a library's: years back from this one, and a score.
            return Ok(fields
                .iter()
                .filter_map(|f| match f.as_str() {
                    "year" => Some(Facet {
                        id: "year".into(),
                        label: "Year".into(),
                        options: (0..60)
                            .map(|n| year_now - n)
                            .map(|y| option(&y.to_string(), &y.to_string()))
                            .collect(),
                    }),
                    "minRating" => Some(min_rating.clone()),
                    _ => None,
                })
                .collect());
        }
        let Ok(id) = library.parse::<i64>() else {
            return Ok(Vec::new());
        };
        let kinds = self.shown(ask).library_kinds().await;
        let Some(kind) = kinds.get(&id) else {
            return Ok(Vec::new());
        };
        let work = self.library.facets(&ask.viewer, Some(id));
        let found = ask.kept.once(format!("filters {id}"), work).await.map_err(failed)?;
        let list = |values: &[wms_library::Facet], most: usize| -> Vec<ws::EnumOption> {
            values.iter().take(most).map(|v| option(&v.value, &v.label)).collect()
        };
        let mut out = Vec::new();
        for field in &fields {
            let facet =
                |label: &str, options: Vec<ws::EnumOption>| Facet { id: field.clone(), label: label.into(), options };
            match field.as_str() {
                "genre" => out.push(facet("Genre", list(&found.genres, 60))),
                "artist" if kind.word() == "music" => {
                    let query = wms_library::Browse {
                        library: Some(id),
                        kinds: vec![ItemKind::Artist],
                        sort: BrowseSort::Title,
                        limit: wms_library::MAX_BROWSE,
                        ..Default::default()
                    };
                    let artists = self.library.browse(&ask.viewer, query).await.map_err(failed)?;
                    out.push(facet("Artist", artists.items.iter().map(|a| option(&a.title, &a.title)).collect()));
                }
                // Only those of games this person can see.
                "platform" if kind.word() == "games" => {
                    let platforms = self.library.platforms(&ask.viewer, id).await.map_err(failed)?;
                    out.push(facet("Platform", list(&platforms, 60)));
                }
                "decade" => out.push(facet("Decade", list(&found.decades, 20))),
                "year" => out.push(facet("Year", list(&found.years, 80))),
                "content" => out.push(facet("Rating", list(&found.contents, 30))),
                "resolution" => out.push(facet("Resolution", list(&found.resolutions, 8))),
                "studio" => out.push(facet("Studio", list(&found.studios, 60))),
                "network" => out.push(facet("Network", list(&found.networks, 60))),
                "tag" => out.push(facet("Tag", list(&found.tags, 60))),
                "service" => out.push(facet("Streaming on", list(&found.services, 60))),
                "audio" => out.push(facet("Spoken language", list(&found.audio, 60))),
                "subtitle" => out.push(facet("Subtitles", list(&found.subtitles, 60))),
                "audioFormat" => out.push(facet("Sound", list(&found.audio_formats, 30))),
                "edition" => out.push(facet("Edition", list(&found.editions, 60))),
                "series" => out.push(facet("Movie series", list(&found.series, 60))),
                // One kind is no choice.
                "kind" if found.kinds.len() > 1 => out.push(facet("Type", list(&found.kinds, 8))),
                "reading" if kind.word() == "books" => out.push(facet(
                    "Reading",
                    vec![option("reading", "Reading"), option("finished", "Finished"), option("unread", "Not started")],
                )),
                "format" if kind.word() == "books" => {
                    out.push(facet(
                        "Format",
                        vec![option("epub", "Books"), option("pdf", "PDFs"), option("cbz", "Comics")],
                    ));
                }
                "minRating" => out.push(min_rating.clone()),
                "within" if matches!(kind.word(), "movies" | "shows" | "videos") => {
                    out.push(facet("Time you have", crate::sofa::LENGTHS.iter().map(|(v, l)| option(v, l)).collect()))
                }
                "watched" => out.push(facet("Watched", vec![option("no", "Unwatched"), option("yes", "Watched")])),
                _ => {}
            }
        }
        Ok(out.into_iter().filter(|f| !f.options.is_empty()).collect())
    }
}

impl LibrarySources {
    async fn each_of(
        &self,
        ask: &Ask,
        over: String,
        kinds: Vec<String>,
        limit: usize,
    ) -> Result<Vec<ws::Each>, SourceError> {
        let viewer = &ask.viewer;
        let each = |key: &str, label: &str| ws::Each { key: key.into(), label: label.into(), ..ws::Each::default() };
        let mut out = match over.as_str() {
            "categories" => {
                let Some(library) = ask.params.get("library").and_then(|l| l.parse().ok()) else {
                    return Ok(Vec::new());
                };
                let found = match self.page_of(ask, library).await {
                    Ok(shelves) => shelves.categories.clone(),
                    Err(wms_library::Error::NotFound) => Vec::new(),
                    Err(e) => return Err(failed(e)),
                };
                // One with nothing this person can open isn't named.
                found.into_iter().filter(|c| c.count > 0).map(|c| each(&c.name, &c.name)).collect()
            }
            "collections" => {
                let list = self.library.collections(viewer).await.map_err(failed)?;
                list.into_iter()
                    .filter(|c| c.system.is_none() && c.count > 0)
                    .map(|c| each(&c.id.to_string(), &c.name))
                    .collect()
            }
            "personParts" => {
                let Some(id) =
                    ask.params.get("person").and_then(|p| p.strip_prefix("person-").unwrap_or(p).parse().ok())
                else {
                    return Ok(Vec::new());
                };
                let parts = match self.library.person_parts(viewer, id).await {
                    Ok(parts) => parts,
                    Err(wms_library::Error::NotFound) => Vec::new(),
                    Err(e) => return Err(failed(e)),
                };
                parts.into_iter().map(|p| each(&p, &part_label(&p))).collect()
            }
            "bookSeries" | "bookAuthors" => {
                let Some(library) = ask.params.get("library").and_then(|l| l.parse().ok()) else {
                    return Ok(Vec::new());
                };
                let names = match self.library.book_groups(viewer, library, over == "bookAuthors").await {
                    Ok(names) => names,
                    Err(wms_library::Error::NotFound) => Vec::new(),
                    Err(e) => return Err(failed(e)),
                };
                names.into_iter().map(|n| each(&n, &n)).collect()
            }
            "pinnedViews" => {
                let views = self.core.saved_views(viewer).await.map_err(|e| SourceError::Failed(e.to_string()))?;
                // A row with a season is there only between its two days.
                let today = jiff::ZonedDateTime::now().date();
                let shown = views.into_iter().filter(|v| v.pinned && v.in_season(today.month(), today.day()));
                shown.map(|v| each(&v.id.to_string(), &v.name)).collect()
            }
            "searchGroups" => self.search_groups(ask, &kinds).await?,
            _ => {
                return Err(SourceError::Failed(format!("This server doesn't answer {over} yet.")));
            }
        };
        if limit > 0 {
            out.truncate(limit);
        }
        Ok(out)
    }

    /// A library's shelves, looked up once for the whole page.
    pub(crate) async fn page_of(
        &self,
        ask: &Ask,
        library: i64,
    ) -> Result<std::sync::Arc<wms_library::Shelves>, wms_library::Error> {
        ask.kept.once(format!("library {library}"), self.library.shelves(&ask.viewer, Some(library), false)).await
    }

    /// Whether a library has categories, studios, networks or services this person can open something of.
    async fn has_shelves(&self, ask: &Ask, library: i64) -> bool {
        self.page_of(ask, library).await.is_ok_and(|s| {
            s.categories.iter().any(|c| c.count > 0)
                || !s.studios.is_empty()
                || !s.networks.is_empty()
                || !s.services.is_empty()
        })
    }

    /// Whether there is a music video this person can open for a music library.
    async fn has_music_videos(&self, ask: &Ask, library: i64) -> bool {
        let mut props = ws::Props::new();
        props.insert("library".into(), library.to_string().into());
        let libraries = self.video_libraries(ask, &props).await;
        if libraries.is_empty() {
            return false;
        }
        let query = wms_library::Browse {
            libraries,
            kinds: crate::kinds_for(wms_core::LibraryKind::MusicVideos),
            limit: 1,
            ..Default::default()
        };
        self.library.browse(&ask.viewer, query).await.is_ok_and(|found| found.total > 0)
    }

    /// The groups of results the page's search has something in.
    async fn search_groups(&self, ask: &Ask, kinds: &[String]) -> Result<Vec<ws::Each>, SourceError> {
        let term: String = ask
            .params
            .get("q")
            .or_else(|| ask.params.get("query"))
            .map(|t| t.trim().chars().take(100).collect())
            .unwrap_or_default();
        if term.chars().count() < 2 {
            return Ok(Vec::new());
        }
        // The groups go by what the page's filters leave of the results, as the rows under them do.
        let chosen: ws::Props = crate::sources::NARROWS
            .iter()
            .chain(&["watched"])
            .filter_map(|k| ask.params.get(*k).map(|v| ((*k).to_owned(), v.clone().into())))
            .collect();
        let libraries = self.shown(ask).library_kinds().await;
        let wanted = |key: &str| kinds.is_empty() || kinds.iter().any(|k| k == key);
        let mut out = Vec::new();
        for (key, label, ..) in crate::sources::GROUPS.iter().filter(|(key, ..)| wanted(key)) {
            let Some((item_kinds, ids)) = crate::sources::group_query(key, &libraries) else {
                continue;
            };
            let query = wms_library::Browse {
                search: Some(term.clone()),
                kinds: item_kinds,
                libraries: ids,
                limit: 1,
                ..Default::default()
            };
            let query = crate::sources::narrowed(&chosen, query);
            if self.library.browse(&ask.viewer, query).await.map_err(failed)?.total > 0 {
                out.push(ws::Each {
                    key: (*key).into(),
                    label: (*label).into(),
                    kind: (*key).into(),
                    ..ws::Each::default()
                });
            }
        }
        if wanted("people") && !self.library.find_people(&ask.viewer, &term, 0, 1).await.map_err(failed)?.is_empty() {
            out.push(ws::Each {
                key: "people".into(),
                label: "People".into(),
                kind: "people".into(),
                ..ws::Each::default()
            });
        }
        // Nothing found: one group with nothing in it, whose row says so. Games are a module's to find.
        if out.is_empty() && !kinds.iter().any(|k| k == "games") {
            let key = crate::sources::GROUPS.iter().find(|(key, ..)| wanted(key)).map_or("people", |(key, ..)| *key);
            out.push(ws::Each { key: key.into(), label: "No results".into(), kind: key.into(), ..ws::Each::default() });
        }
        Ok(out)
    }
}

/// What a season without a name of its own is called.
fn season_title(number: i64) -> String {
    match number {
        0 => "Specials".to_owned(),
        n => format!("Season {n}"),
    }
}

/// What a part of someone's work is called.
fn part_label(part: &str) -> String {
    match part {
        "cast" => "Acting".to_owned(),
        "guests" => "Guest appearances".to_owned(),
        "crew" => "Crew".to_owned(),
        other => {
            let mut chars = other.chars();
            chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
        }
    }
}

impl Titles for LibrarySources {
    fn subject<'a>(&'a self, ask: &'a Ask) -> Answer<'a, Subject> {
        Box::pin(self.subject_of(ask))
    }

    fn seasons<'a>(&'a self, ask: &'a Ask, show: String) -> Answer<'a, Vec<Item>> {
        Box::pin(self.seasons_of(ask, show))
    }

    fn facets<'a>(&'a self, ask: &'a Ask, library: String, fields: Vec<String>) -> Answer<'a, Vec<Facet>> {
        Box::pin(self.facets_of(ask, library, fields))
    }

    fn file_endings<'a>(
        &'a self,
        ask: &'a Ask,
        library: i64,
        of: std::collections::BTreeSet<String>,
    ) -> wms_screens::BoxFuture<'a, Option<std::collections::BTreeSet<String>>> {
        Box::pin(async move { self.library.file_endings(&ask.viewer, library, of).await.ok() })
    }

    fn off_the_menus<'a>(&'a self, ask: &'a Ask) -> wms_screens::BoxFuture<'a, Vec<i64>> {
        Box::pin(async move {
            let mut off = Vec::new();
            for (id, kind) in self.shown(ask).library_kinds().await {
                if kind == wms_core::LibraryKind::Commercials
                    && !self.library.switches(id).await.is_ok_and(|s| s.show_main)
                {
                    off.push(id);
                }
            }
            off
        })
    }

    fn flags<'a>(&'a self, ask: &'a Ask, page: &'a str) -> wms_screens::BoxFuture<'a, Vec<&'static str>> {
        Box::pin(async move {
            let mut flags = Vec::new();
            if let Some(scan) = &self.scanning
                && self.shown(ask).library_kinds().await.keys().any(|id| scan.scanning(*id))
            {
                flags.push("scanning");
            }
            if page == "search" && self.library.recent_searches(&ask.viewer).await.is_ok_and(|r| !r.is_empty()) {
                flags.push("hasRecentSearches");
            }
            if page == "library"
                && let Some(library) = ask.params.get("library").and_then(|l| l.parse::<i64>().ok())
                && let (Some(scan), Some(kind)) = (&self.scanning, self.shown(ask).library_kinds().await.get(&library))
                && scan.waits_for_module(*kind).await
            {
                flags.push(wms_screens::WAITS_FOR_MODULE);
            }
            // What a library's page may draw, worked out for this person. Neither holds when it isn't known.
            if let Some(library) = ask.params.get("library").and_then(|l| l.parse::<i64>().ok()) {
                match self.shown(ask).library_kinds().await.get(&library).map(|k| k.word()) {
                    Some("movies" | "shows" | "anime") if self.has_shelves(ask, library).await => {
                        flags.push("hasShelves");
                    }
                    Some("commercials") if !self.library.switches(library).await.is_ok_and(|s| s.show_main) => {
                        flags.push(wms_screens::KEPT_OFF_MENUS);
                        if self.library.holds_nothing(library).await.is_ok_and(|nothing| nothing) {
                            flags.push(wms_screens::HOLDS_NOTHING);
                        }
                    }
                    Some("books") => match self.library.only_books(&ask.viewer, library).await {
                        Ok(Some(wms_library::OnlyBooks::Comics)) => flags.push("comicsOnly"),
                        Ok(Some(wms_library::OnlyBooks::Documents)) => flags.push("documentsOnly"),
                        _ => {}
                    },
                    Some("music") => {
                        if self.has_music_videos(ask, library).await {
                            flags.push("hasMusicVideos");
                        }
                        // One that can't be told is left as played: the row keeps its usual name.
                        if self.library.music_has_plays(&ask.viewer, Some(library)).await.is_ok_and(|p| !p) {
                            flags.push("noMusicPlays");
                        }
                    }
                    _ => {}
                }
            }
            flags
        })
    }

    fn not_yet<'a>(&'a self, _ask: &'a Ask, library: i64) -> wms_screens::BoxFuture<'a, Option<(String, bool)>> {
        Box::pin(async move {
            if let Some(stage) = self.scanning.as_ref().and_then(|s| s.opened(library)) {
                return Some((stage_words(stage), true));
            }
            let scans = self.library.last_scans().await.ok()?;
            (!scans.contains_key(&library)).then(|| ("This library hasn't been scanned yet.".to_owned(), false))
        })
    }

    fn each<'a>(&'a self, ask: &'a Ask, over: String, kinds: Vec<String>, limit: usize) -> Answer<'a, Vec<ws::Each>> {
        Box::pin(self.each_of(ask, over, kinds, limit))
    }
}
/// Where a scan is, in a sentence.
fn stage_words(stage: Stage) -> String {
    match stage {
        Stage::Waiting { ahead: 0 } => "Waiting for its turn to be scanned.".to_owned(),
        Stage::Waiting { ahead } => counted(
            "Waiting for its turn, behind {count} other library.",
            "Waiting for its turn, behind {count} other libraries.",
            ahead,
        ),
        Stage::Listing { files: 0 } => "Listing its folders.".to_owned(),
        Stage::Listing { files } => {
            counted("Listing its folders: {count} file so far.", "Listing its folders: {count} files so far.", files)
        }
        Stage::Reading { done, total } => format!("Reading file details: {done} of {total}."),
        Stage::Describing { done, total } => format!("Finding out about what's new: {done} of {total}."),
        Stage::Paused => "The scan is paused.".to_owned(),
    }
}

/// The way an administrator adds special features to a title. A television says to do it on a phone.
fn add_specials(ask: &Ask, id: i64) -> Option<ws::ItemAction> {
    let to = if ask.form_factor == "tv" { format!("/page/specials%2F{id}") } else { format!("/specials/{id}") };
    ask.viewer.is_admin().then(|| ws::ItemAction {
        id: "specials".into(),
        icon: "plus".into(),
        label: "Add special features".into(),
        action: Some(ws::Action::navigate(to)),
        ..ws::ItemAction::default()
    })
}
