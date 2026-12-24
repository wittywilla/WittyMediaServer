// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The built-in pages as this server shows them: WittyScreens' own, with what this server can do and they don't ask for
//! yet. A page an administrator saved is left as they made it.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use witty_screens as ws;
use witty_screens::catalogue::{PropSpec, SourceSpec};

/// What a search that found nothing says.
const NOTHING_FOUND: &str = "Nothing here matches that.";
/// What to try then.
const NOTHING_HINT: &str = "Check the spelling, or search for fewer words.";

/// Home's greeting. The renderer says `{greeting}` by the time of day, and `{user}` is the profile's name.
const GREETING: &str = "{greeting}, {user}";

/// The row of what the live-TV modules say is on.
const ON_TV_NOW: &str = "On TV now";

/// The orders of a games library that are the server's own.
const LAST_PLAYED: &str = "Last played";
const PLATFORM: &str = "Platform";

/// The rows of a library shown as shelves, after its categories: (which, heading).
const CARD_ROWS: [(&str, &str); 4] =
    [("collections", "Collections"), ("studios", "Studios"), ("networks", "Networks"), ("services", "Streaming on")];

/// The most categories a library shown as shelves has a row for.
const MOST_SHELVES: usize = 24;

/// How a person chose to see a library, kept in their arrangement of the library page under `view`, by
/// `library-<number>`: `shelves` or `grid`.
pub(crate) const SHELVES: &str = "shelves";

/// The page parameters that narrow a library's grid. Shelves can't be narrowed, so any of them shows the grid.
const NARROWING: [&str; 22] = [
    "sort",
    "desc",
    "genre",
    "decade",
    "year",
    "content",
    "resolution",
    "watched",
    "studio",
    "network",
    "tag",
    "service",
    "series",
    "kind",
    "disc",
    "minRating",
    "audio",
    "subtitle",
    "audioFormat",
    "format",
    "edition",
    "search",
];

/// The words of the music library's own tabs.
const PLAYLISTS: &str = "Playlists";
const MUSIC_VIDEOS: &str = "Music videos";
const FIND_ALBUM: &str = "Find an album";
const FIND_ARTIST: &str = "Find an artist";
const FIND_PLAYLIST: &str = "Find a playlist";
const FIND_VIDEO: &str = "Find a music video";
const NO_PLAYLISTS: &str = "No playlists with music from here yet.";
const NO_VIDEOS: &str = "No music videos here.";
const BY_ARTIST: &str = "Artist";
const BY_ADDED: &str = "Date added";

/// The rows of the music library's front page.
const QUICK: &str = "Jump back in";
const MADE_FOR_YOU: &str = "Made for you";
const NEW_MUSIC: &str = "New in your library";
const MOST_PLAYED: &str = "Most played";
const PLAYED_LATELY: &str = "Played lately";
const LIKED_SONGS: &str = "Liked songs";
const YOUR_ARTISTS: &str = "Your artists";
/// What that row is called for someone who has played nothing yet.
pub(crate) const ARTISTS: &str = "Artists";
const MIXES: &str = "Mixes";
const REDISCOVER: &str = "Rediscover";
const HOME_TAB: &str = "Home";
/// What a song's card offers besides playing it.
const GO_TO_SONG: &str = "Go to song";
const GO_TO_ALBUM: &str = "Go to album";
const NO_MUSIC: &str = "No albums here.";

/// The server's words this file puts on pages that a page's own texts don't show the words' scanner.
pub(crate) const WORDS: &[&str] = &[
    ON_TV_NOW,
    LAST_PLAYED,
    PLATFORM,
    CARD_ROWS[0].1,
    CARD_ROWS[1].1,
    CARD_ROWS[2].1,
    CARD_ROWS[3].1,
    PLAYLISTS,
    MUSIC_VIDEOS,
    FIND_ALBUM,
    FIND_ARTIST,
    FIND_PLAYLIST,
    FIND_VIDEO,
    NO_PLAYLISTS,
    NO_VIDEOS,
    BY_ARTIST,
    BY_ADDED,
    QUICK,
    MADE_FOR_YOU,
    NEW_MUSIC,
    MOST_PLAYED,
    PLAYED_LATELY,
    LIKED_SONGS,
    YOUR_ARTISTS,
    ARTISTS,
    MIXES,
    REDISCOVER,
    HOME_TAB,
    GO_TO_SONG,
    GO_TO_ALBUM,
    NO_MUSIC,
];

const NEWEST_VIDEOS: &str = "Newest music videos";

/// The data sources the server's own additions to the built-in pages name, declared as a module's screens file would.
pub(crate) fn declaration() -> ws::ModuleUi {
    let source = |name: &str, label: &str, gives: &str, card: &str, params: &[&str]| SourceSpec {
        kind: format!("{}.{name}", crate::SERVER),
        label: label.into(),
        yields: vec![gives.into()],
        card_style: card.into(),
        params: params
            .iter()
            .map(|p| PropSpec {
                name: (*p).into(),
                kind: match *p {
                    "filterable" | "desc" => "bool",
                    "limit" => "int",
                    _ => "string",
                }
                .into(),
                label: (*p).into(),
                ..PropSpec::default()
            })
            .collect(),
        paged: true,
        ..SourceSpec::default()
    };
    ws::ModuleUi {
        sdui: ws::VERSION,
        module: crate::SERVER.into(),
        sources: vec![
            source("libraryCards", "A library's groups", "genre", "tile", &["library", "part"]),
            source("musicPlaylists", PLAYLISTS, "collection", "tile", &["library", "filterable"]),
            source("musicVideos", MUSIC_VIDEOS, "video", "landscape", &["filterable", "sort", "desc", "limit"]),
            source("musicQuick", QUICK, "album", "tile", &["library"]),
            source("musicMixes", MADE_FOR_YOU, "track", "square", &["library"]),
            source("musicGenreMixes", MIXES, "track", "square", &["library"]),
            SourceSpec {
                see_all: "/library/{library}?tab=albums&sort=added".into(),
                ..source("musicNewest", NEW_MUSIC, "album", "album", &["library", "limit"])
            },
            SourceSpec {
                see_all: "/library/{library}?tab={tab}".into(),
                ..source("musicSongs", LIKED_SONGS, "track", "square", &["library", "view", "limit", "tab"])
            },
            SourceSpec {
                see_all: "/library/{library}?tab=artists".into(),
                ..source("musicYourArtists", YOUR_ARTISTS, "artist", "circle", &["library"])
            },
            source("musicRediscover", REDISCOVER, "album", "album", &["library"]),
            source("titleLinks", "Where a title leads", "view", "tile", &["item"]),
        ],
        ..ws::ModuleUi::default()
    }
}

/// Whether this person chose to see this library as shelves and nothing in the page's address asks for its grid.
pub(crate) fn wants_shelves(chosen: Option<&ws::Personal>, params: &BTreeMap<String, String>, library: i64) -> bool {
    chosen.and_then(|p| p.view.get(&format!("library-{library}"))).is_some_and(|v| v == SHELVES)
        && !NARROWING.iter().any(|n| params.get(*n).is_some_and(|v| !v.is_empty()))
}

/// An arrangement as the renderer's checker knows it: the choice of shelves for a library is this server's own, which
/// is checked as a grid.
pub(crate) fn checkable(page: &str, personal: &ws::Personal) -> ws::Personal {
    let mut out = personal.clone();
    if page == "library" {
        for (key, way) in &mut out.view {
            if key.starts_with("library-") && way == SHELVES {
                *way = "grid".into();
            }
        }
    }
    out
}

/// Shows a library's page as shelves in place of its grid: a row for each category, then its collections, studios,
/// networks and streaming services. Each row is asked for within the person's limits, and one with nothing is left out.
/// Nothing changes for a page without the grid, or a library without categories.
pub(crate) fn as_shelves(page: &mut ws::Page, library: i64, categories: &[String]) {
    let is_grid =
        |s: &ws::Section| s.id == "all" && s.component == "Grid" && s.source.get("type").is_some_and(|t| t == "browse");
    // A name that starts with `$` would be read as one of the page's variables.
    let names: Vec<&String> = categories.iter().filter(|n| !n.starts_with('$')).take(MOST_SHELVES).collect();
    if names.is_empty() || !page.sections.iter().any(is_grid) {
        return;
    }
    let bar = |s: &ws::Section| s.component == "FilterBar" && s.props.get("target").is_some_and(|t| t == "all");
    page.sections.retain(|s| !is_grid(s) && !bar(s));
    for (n, name) in names.iter().enumerate() {
        let shows = json!({"type": "genre", "genre": name, "library": library.to_string()});
        page.sections.push(section(&format!("shelf-{n}"), "Shelf", json!({"title": "{genre}"}), shows));
    }
    for (part, title) in CARD_ROWS {
        let shows = json!({"type": "server.libraryCards", "library": library.to_string(), "part": part});
        page.sections.push(section(&format!("shelf-{part}"), "Shelf", json!({"title": title}), shows));
    }
}

/// Whether a page or one of its sections already shows this source.
fn shows(sections: &[ws::Section], kind: &str) -> bool {
    sections.iter().any(|s| s.source.get("type").is_some_and(|t| t == kind) || shows(&s.children, kind))
}

/// Puts what is on TV on a built-in Home: a row for every module source offered for home screens (`topShelf`) that
/// gives channels, after what the person was in the middle of. No module is named; with none there is no row. Whoever
/// is kept from a module has none of its sources in `ui`, and each row is answered within the profile's limits.
pub(crate) fn on_tv_now(page: &mut ws::Page, ui: &ws::ModuleSet) {
    if page.id != "home" {
        return;
    }
    let live: Vec<_> = ui.top_shelf().filter(|s| s.yields.iter().any(|y| y == "channel")).collect();
    let lists = std::iter::once(&mut page.sections).chain(page.variants.iter_mut().map(|v| &mut v.sections));
    for sections in lists {
        let found = |id: &str| sections.iter().position(|s| s.id == id);
        let mut at = found("jump").map(|n| n + 1).or_else(|| found("recent")).unwrap_or(sections.len());
        for (n, source) in live.iter().enumerate() {
            if shows(sections, &source.kind) {
                continue;
            }
            // Only the first is called "On TV now"; a second module's row has its own name.
            let title = if n == 0 { ON_TV_NOW } else { &source.label };
            let id = format!("tv-now-{}", source.kind.replace('.', "-"));
            let mut row = section(&id, "Shelf", json!({"title": title}), json!({"type": source.kind}));
            row.scope = source.kind.split_once('.').map(|(module, _)| module.to_owned()).unwrap_or_default();
            sections.insert(at, row);
            at += 1;
        }
    }
}

/// A section made here: a component with its properties and, when it has one, what it shows.
fn section(id: &str, component: &str, props: Value, source: Value) -> ws::Section {
    let object = |v: Value| match v {
        Value::Object(o) => o,
        _ => ws::Props::default(),
    };
    ws::Section {
        id: id.into(),
        component: component.into(),
        props: object(props),
        source: object(source),
        ..ws::Section::default()
    }
}

/// Whether a page already has a section with this ID, at its top level.
fn has(page: &ws::Page, id: &str) -> bool {
    page.sections.iter().any(|s| s.id == id)
}

/// Puts the greeting at the top of Home, and of each of its variants.
fn greets(page: &mut ws::Page) {
    if has(page, "greeting") {
        return;
    }
    let hello = section("greeting", "Text", json!({"text": GREETING, "role": "pageTitle"}), Value::Null);
    for variant in &mut page.variants {
        variant.sections.insert(0, hello.clone());
    }
    page.sections.insert(0, hello);
}

/// Gives a games library its orders: its grid follows a bar that sorts by name, year, when added, when last played
/// and platform.
fn games_in_order(page: &mut ws::Page) {
    let Some(at) = page.sections.iter().position(|s| s.id == "all" && s.component == "Grid") else { return };
    if has(page, "filters") {
        return;
    }
    let source = &mut page.sections[at].source;
    for (name, value) in [("type", json!("browse")), ("filterable", json!(true)), ("sort", json!("title"))] {
        source.insert(name.into(), value);
    }
    let orders = json!({
        "fields": [],
        "sorts": ["title", "year", "added"],
        "ownSorts": [
            {"value": "played", "label": LAST_PLAYED, "descFirst": true},
            {"value": "platform", "label": PLATFORM},
        ],
        "target": "all",
    });
    page.sections.insert(at, section("filters", "FilterBar", orders, Value::Null));
}

/// A box that searches the grid or list `target` in place.
fn search_box(target: &str, placeholder: &str) -> ws::Section {
    let props = json!({"placeholder": placeholder, "target": target});
    section(&format!("{target}-find"), "SearchBox", props, Value::Null)
}

/// A tab of the music library with its parts.
fn tab(id: &str, label: &str, icon: &str, children: Vec<ws::Section>) -> ws::Section {
    ws::Section { children, ..section(id, "Tab", json!({"label": label, "icon": icon}), Value::Null) }
}

/// Gives the Songs tab's views of the most played and the played lately IDs of their own, as its other views have:
/// the Home tab's rows are called `most-played` and `played-lately`, and a page's sections each have one ID.
fn songs_views_apart(sections: &mut [ws::Section]) {
    for s in sections {
        if s.component == "Tab" && matches!(s.id.as_str(), "most-played" | "played-lately") {
            s.id.push_str("-songs");
        }
        songs_views_apart(&mut s.children);
    }
}

/// Puts a Home tab first among a music library's tabs, with the rows of a front page: quick tiles (the section `quick`,
/// drawn as tiles), mixes, what is new, what the person plays and likes, their artists and albums to come back to. A row
/// with nothing is left out. It is the tab a page opens on when its address names none.
fn music_rows(page: &mut ws::Page) {
    let Some(views) = page.sections.iter_mut().find(|s| s.id == "views" && s.component == "Tabs") else { return };
    if views.children.iter().any(|t| t.id == "home") {
        return;
    }
    let row = |id: &str, title: &str, card: &str, source: Value| {
        section(id, "Shelf", json!({"title": title, "cardStyle": card, "empty": "hide"}), source)
    };
    let own = |name: &str| json!({"type": format!("{}.{name}", crate::SERVER), "library": "$library"});
    let songs = |view: &str, tab: &str| {
        let mut source = own("musicSongs");
        source["view"] = view.into();
        source["tab"] = tab.into();
        source["limit"] = 24.into();
        source
    };
    let mut newest = own("musicNewest");
    newest["limit"] = 30.into();
    let mut rows = vec![
        row("quick", QUICK, "tile", own("musicQuick")),
        row("made-for-you", MADE_FOR_YOU, "square", own("musicMixes")),
        row("mixes", MIXES, "square", own("musicGenreMixes")),
        row("newest", NEW_MUSIC, "album", newest),
        row("most-played", MOST_PLAYED, "square", songs("played", "most-played-songs")),
        row("played-lately", PLAYED_LATELY, "square", songs("recent", "played-lately-songs")),
        row("liked", LIKED_SONGS, "square", songs("liked", "liked-songs")),
        row("your-artists", YOUR_ARTISTS, "circle", own("musicYourArtists")),
        row("rediscover", REDISCOVER, "album", own("musicRediscover")),
    ];
    // A library with nothing in it says so.
    rows[0].props.insert("empty".into(), "message".into());
    rows[0].props.insert("emptyText".into(), NO_MUSIC.into());
    // These two lead on even when everything they have fits the row.
    for row in rows.iter_mut().filter(|r| r.id == "newest" || r.id == "your-artists") {
        row.props.insert("seeAll".into(), "always".into());
    }
    views.children.insert(0, tab("home", HOME_TAB, "home", rows));
    // The Home tab takes the place of the catalogue's one row of what was played.
    page.sections.retain(|s| s.id != "played");
}

/// One row of a music library's Home tab, as a person arranged it.
pub(crate) struct HomeRow {
    pub id: String,
    pub title: String,
    pub pinned: bool,
    pub hidden: bool,
}

/// Arranges the rows of a music library's Home tab as the person chose: the renderer moves and hides only the sections
/// a page has at its top, not what is inside a tab. Hidden ones are taken out, so nothing is asked for them. Gives every
/// row in its order, for the page's list of what can be customised.
pub(crate) fn arrange_home(page: &mut ws::Page, personal: Option<&ws::Personal>) -> Vec<HomeRow> {
    let policy = page.personal.clone();
    let open = |what: &str| policy.as_ref().is_none_or(|p| p.allow.iter().any(|a| a == what));
    let Some(home) = page
        .sections
        .iter_mut()
        .find(|s| s.id == "views" && s.component == "Tabs")
        .and_then(|views| views.children.iter_mut().find(|t| t.id == "home"))
    else {
        return Vec::new();
    };
    let none = ws::Personal::default();
    let p = personal.unwrap_or(&none);
    let listed = |what: &str, list: &[String], id: &str| list.iter().position(|x| x == id).filter(|_| open(what));
    let mut rows: Vec<_> = std::mem::take(&mut home.children).into_iter().enumerate().collect();
    // Pinned first, then as the person ordered them, then the rest as the page has them. A locked row stays put.
    let rank = |(n, s): &(usize, ws::Section)| {
        if let Some(at) = listed("pin", &p.pinned, &s.id) {
            (0, at)
        } else if let Some(at) = listed("reorder", &p.order, &s.id) {
            (1, at)
        } else {
            (2, *n)
        }
    };
    let mut free: Vec<_> = rows.iter().filter(|(_, s)| !s.locked).cloned().collect();
    free.sort_by_key(rank);
    let mut free = free.into_iter();
    for row in rows.iter_mut().filter(|(_, s)| !s.locked) {
        if let Some(next) = free.next() {
            *row = next;
        }
    }
    let mut all = Vec::new();
    for (_, s) in rows {
        let hidden = !s.locked && listed("hide", &p.hidden, &s.id).is_some();
        all.push(HomeRow {
            id: s.id.clone(),
            title: s.props.get("title").and_then(Value::as_str).unwrap_or_default().to_owned(),
            pinned: !s.locked && listed("pin", &p.pinned, &s.id).is_some(),
            hidden,
        });
        if !hidden {
            home.children.push(s);
        }
    }
    all
}

/// Calls the row of artists just "Artists": they are not yet anybody's own.
pub(crate) fn nobodys_artists(page: &mut ws::Page) {
    fn find(sections: &mut [ws::Section]) {
        for s in sections {
            if s.id == "your-artists" && s.props.get("title").is_some_and(|t| t == YOUR_ARTISTS) {
                s.props.insert("title".into(), ARTISTS.into());
            }
            find(&mut s.children);
        }
    }
    find(&mut page.sections);
}

/// Has every tab of the music library searched in place (its songs' views are so already), and adds its tabs of
/// playlists and music videos, each with a search of its own. The videos are those of
/// the music-video libraries, and without one there is no tab.
fn more_music(page: &mut ws::Page) {
    let Some(views) = page.sections.iter_mut().find(|s| s.id == "views" && s.component == "Tabs") else { return };
    // Artists are round, as their pictures are everywhere else.
    for tab in &mut views.children {
        for artists in tab.children.iter_mut().filter(|s| s.id == "artists-grid") {
            artists.props.insert("cardStyle".into(), "circle".into());
        }
    }
    if views.children.iter().any(|t| t.id == "playlists") {
        return;
    }
    for (id, grid, placeholder) in [("albums", "albums-grid", FIND_ALBUM), ("artists", "artists-grid", FIND_ARTIST)] {
        if let Some(found) = views.children.iter_mut().find(|t| t.id == id) {
            found.children.insert(0, search_box(grid, placeholder));
        }
    }
    let grid = |id: &str, style: &str, empty: &str, source: Value| {
        section(id, "Grid", json!({"cardStyle": style, "empty": "message", "emptyText": empty}), source)
    };
    let lists = json!({"type": "server.musicPlaylists", "library": "$library", "filterable": true});
    views.children.push(tab(
        "playlists",
        PLAYLISTS,
        "list",
        vec![search_box("playlists-grid", FIND_PLAYLIST), grid("playlists-grid", "tile", NO_PLAYLISTS, lists)],
    ));
    let orders = json!({
        "fields": [],
        "sorts": [],
        "ownSorts": [
            {"value": "artist", "label": BY_ARTIST},
            {"value": "added", "label": BY_ADDED, "descFirst": true},
        ],
        "target": "videos-grid",
    });
    let videos = json!({"type": "server.musicVideos", "filterable": true});
    let mut tab = tab(
        "music-videos",
        MUSIC_VIDEOS,
        "video",
        vec![
            search_box("videos-grid", FIND_VIDEO),
            section("videos-filters", "FilterBar", orders, Value::Null),
            grid("videos-grid", "landscape", NO_VIDEOS, videos),
        ],
    );
    tab.when = serde_json::from_value(json!({"hasLibrary": "musicvideos"})).ok();
    views.children.push(tab);
}

/// Puts a way to the page of every music video above what is on a music library's page.
pub(crate) fn to_music_videos(page: &mut ws::Page) {
    let props = json!({"label": MUSIC_VIDEOS, "to": "/music/videos"});
    page.sections.insert(0, section("music-videos-link", "Button", props, Value::Null));
}

/// The buttons of a title that plays. Each is drawn only when the title and the profile may use it.
const PLAYABLE_ACTIONS: [&str; 8] =
    ["play", "restart", "watchLater", "watched", "download", "share", "playOn", "watchParty"];

/// Adds, under a title's header, the places it leads: the song of a music video, and for an administrator the editor.
/// The list shows nothing when there is none.
fn title_links(page: &mut ws::Page, item: &str) {
    if page.sections.iter().any(|s| s.id == "links") {
        return;
    }
    let at = page.sections.iter().position(|s| s.component == "DetailHeader").map_or(0, |n| n + 1);
    let props = json!({"empty": "hide", "headingStyle": "plain"});
    let source = json!({"type": "server.titleLinks", "item": item});
    page.sections.insert(at, section("links", "List", props, source));
}

/// Home ends with the newest music videos, when there are any.
fn newest_music_videos(page: &mut ws::Page) {
    if page.sections.iter().any(|s| s.id == "new-music-videos") {
        return;
    }
    let props = json!({"title": NEWEST_VIDEOS, "seeAll": "never", "cardStyle": "landscape"});
    let source = json!({"type": "server.musicVideos", "sort": "added", "desc": true, "limit": 20});
    let row = section("new-music-videos", "Shelf", props, source);
    for variant in &mut page.variants {
        variant.sections.push(row.clone());
    }
    page.sections.push(row);
}

/// Has a show's list of episodes open on the season the page is about, when it is about one (a season's own page is
/// this page too). Without one the list picks the season to watch.
fn opens_on_the_season(page: &mut ws::Page) {
    let episodes = |s: &&mut ws::Section| s.component == "SeasonList";
    for list in page.sections.iter_mut().filter(episodes) {
        list.source.entry("season").or_insert_with(|| "$season".into());
    }
}

/// A built-in page, by its ID.
pub(crate) fn stock_page(id: &str) -> Option<ws::Page> {
    ws::catalogue::stock_page(id).cloned().map(finished)
}

/// A built-in page with this server's additions.
pub(crate) fn finished(mut page: ws::Page) -> ws::Page {
    match page.id.as_str() {
        "detail" | "detail-episode" => title_links(&mut page, "$item"),
        "detail-show" => {
            title_links(&mut page, "$show");
            opens_on_the_season(&mut page);
        }
        _ => {}
    }
    match page.id.as_str() {
        "home" => {
            greets(&mut page);
            newest_music_videos(&mut page);
        }
        "library-games" => games_in_order(&mut page),
        "library-music" => {
            more_music(&mut page);
            songs_views_apart(&mut page.sections);
            music_rows(&mut page);
        }
        // A film, and whatever else plays, can be sent to another device and watched together, as an episode can.
        "detail" => {
            for header in page.sections.iter_mut().filter(|s| s.component == "DetailHeader") {
                header.props.entry("actions").or_insert_with(|| json!(PLAYABLE_ACTIONS));
            }
        }
        // A show can be sent to another device, as a film and an episode can: its next episode plays there.
        "detail-show" => {
            for header in page.sections.iter_mut().filter(|s| s.component == "DetailHeader") {
                if let Some(Value::Array(actions)) = header.props.get_mut("actions")
                    && !actions.iter().any(|a| a == "playOn")
                {
                    actions.push("playOn".into());
                }
            }
        }
        "search" => page.sections.iter_mut().for_each(says_nothing_found),
        _ => {}
    }
    page
}

/// Has the rows of what was found say so when there is nothing in them.
fn says_nothing_found(section: &mut ws::Section) {
    let searches = section.source.get("type").is_some_and(|t| t == "search");
    if searches && !section.props.contains_key("empty") {
        for (name, value) in [("empty", "message"), ("emptyText", NOTHING_FOUND), ("emptyHint", NOTHING_HINT)] {
            section.props.insert(name.into(), value.into());
        }
    }
    section.children.iter_mut().for_each(says_nothing_found);
}

/// Has the parts of a library's page that say it is empty say `text` in its place, with nothing to press while a scan
/// is under way.
pub(crate) fn says_not_yet(sections: &mut [ws::Section], text: &str, scanning: bool) {
    for s in sections {
        if s.props.contains_key("emptyText") && s.source.get("library").is_some_and(|l| l == "$library") {
            s.props.insert("emptyText".into(), text.into());
            s.props.remove("emptyHint");
            if scanning {
                s.props.remove("emptyAction");
            }
        }
        says_not_yet(&mut s.children, text, scanning);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shows_page_offers_another_device_once() {
        let page = finished(stock_page("detail-show").expect("a show has a page"));
        let header = page.sections.iter().find(|s| s.component == "DetailHeader").expect("a header");
        let actions = header.props["actions"].as_array().expect("actions");
        assert_eq!(actions.iter().filter(|a| *a == "playOn").count(), 1);
    }

    #[test]
    fn a_shows_episodes_open_on_the_pages_season() {
        let page = stock_page("detail-show").expect("a show has a page");
        let list = page.sections.iter().find(|s| s.component == "SeasonList").expect("episodes");
        assert_eq!(list.source["season"], "$season");
    }

    #[test]
    fn the_artists_grid_is_of_circles() {
        let page = finished(stock_page("library-music").expect("music has a page"));
        let views = page.sections.iter().find(|s| s.id == "views").expect("tabs");
        let artists = views.children.iter().flat_map(|t| &t.children).find(|s| s.id == "artists-grid");
        assert_eq!(artists.expect("a grid").props["cardStyle"], "circle");
    }

    /// Modules that offer these sources, as (module, name, what it gives, whether for home screens).
    fn modules(sources: &[(&str, &str, &str, bool)]) -> ws::ModuleSet {
        ws::ModuleSet::new(
            sources
                .iter()
                .map(|(module, name, gives, offered)| {
                    serde_json::from_value(json!({"sdui": ws::VERSION, "module": module, "sources": [{
                        "type": format!("{module}.{name}"), "label": name, "yields": [gives], "cardStyle": "channel",
                        "topShelf": offered}]}))
                    .expect("a module's screens")
                })
                .collect(),
        )
    }

    #[test]
    fn home_has_what_is_on_tv_only_when_a_module_offers_it() {
        let home = || finished(stock_page("home").expect("home"));
        let none = modules(&[("shelf", "new", "movie", true), ("quiet", "channels", "channel", false)]);
        let mut page = home();
        on_tv_now(&mut page, &none);
        assert_eq!(page.sections, home().sections);
        on_tv_now(&mut page, &modules(&[("aerial", "now", "channel", true)]));
        let at = page.sections.iter().position(|s| s.id == "tv-now-aerial-now").expect("a row");
        assert_eq!(page.sections[at - 1].id, "jump");
        assert_eq!(page.sections[at].props["title"], ON_TV_NOW);
        on_tv_now(&mut page, &modules(&[("aerial", "now", "channel", true)]));
        assert_eq!(page.sections.iter().filter(|s| s.id.starts_with("tv-now-")).count(), 1);
    }

    #[test]
    fn a_library_is_shelves_only_when_chosen_and_not_narrowed() {
        let chosen: ws::Personal =
            serde_json::from_value(json!({"view": {"library-3": "shelves"}})).expect("an arrangement");
        let mut params = BTreeMap::new();
        assert!(wants_shelves(Some(&chosen), &params, 3));
        assert!(!wants_shelves(Some(&chosen), &params, 4) && !wants_shelves(None, &params, 3));
        params.insert("genre".into(), "Drama".into());
        assert!(!wants_shelves(Some(&chosen), &params, 3));
        assert_eq!(checkable("library", &chosen).view["library-3"], "grid");
        assert_eq!(checkable("home", &chosen).view["library-3"], SHELVES);

        let mut page = finished(stock_page("library-movies").expect("films"));
        as_shelves(&mut page, 3, &[]);
        assert!(page.sections.iter().any(|s| s.id == "all"), "no categories, the grid stays");
        as_shelves(&mut page, 3, &["Drama".into()]);
        assert!(page.sections.iter().all(|s| s.id != "all" && s.component != "FilterBar"));
        let ui = ws::ModuleSet::new(vec![declaration()]);
        let wrong: Vec<_> =
            ws::validate_page(&page, &ui).into_iter().filter(|i| i.severity == ws::Severity::Error).collect();
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    #[test]
    fn home_greets_once() {
        let page = finished(stock_page("home").expect("home"));
        assert_eq!(page.sections.iter().filter(|s| s.id == "greeting").count(), 1);
        let at = |id: &str| page.sections.iter().position(|s| s.id == id);
        assert!(at("greeting") < at("libraries"));
    }

    #[test]
    fn the_pages_stay_ones_the_checker_takes() {
        let ui = ws::ModuleSet::new(vec![declaration()]);
        for id in ["home", "library-games", "library-music", "detail-show", "search"] {
            let page = stock_page(id).expect("a built-in page");
            let wrong: Vec<_> =
                ws::validate_page(&page, &ui).into_iter().filter(|i| i.severity == ws::Severity::Error).collect();
            assert!(wrong.is_empty(), "{id}: {wrong:?}");
        }
    }
}
