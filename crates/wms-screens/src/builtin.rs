// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The built-in pages as this server shows them: WittyScreens' own, with what this server can do and they don't ask for
//! yet. A page an administrator saved is left as they made it.

use serde_json::{Value, json};
use witty_screens as ws;
use witty_screens::catalogue::{CommandSpec, PropSpec, SourceSpec};

/// What a search that found nothing says.
const SPECIALS: &str = "Special features";
const PHOTO_PEOPLE: &str = "People";
const THIS_WEEK_THEN: &str = "This week in past years";
const NOTHING_FOUND: &str = "Nothing here matches that.";
/// What to try then.
const NOTHING_HINT: &str = "Check the spelling, or search for fewer words.";

/// The headings of a smart playlist's ticks.
const RULE_KINDS: &str = "Kinds of library";
const RULE_GENRES: &str = "Genres, any of these";

/// The lists a smart playlist's genres are drawn in, one after another.
const GENRE_LISTS: usize = 10;

/// Home's greeting. The renderer says `{greeting}` by the time of day, and `{user}` is the profile's name.
const GREETING: &str = "{greeting}, {user}";

/// What Home says when there is no library to see.
const ADD_LIBRARY: &str = "Say which folders your movies, shows, music or photos are in, and they appear here.";
const FINISH_SETUP: &str =
    "Until then only administrators can sign in. Open this server's address in a web browser and setup carries on.";
const ADD_LIBRARY_BUTTON: &str = "Add a library";
const NOTHING_SHARED: &str =
    "There is nothing here for you yet. Ask whoever looks after this server to open a library for you.";

/// Said of a library no module looks after, to an administrator and to everyone else.
const NEEDS_MODULE: &str = "This library needs a module";
const NEEDS_MODULE_ADMIN: &str =
    "The module that looks through it and plays it isn't installed or is turned off. What was in the library is kept.";
const NEEDS_MODULE_ASK: &str = "It is turned off or not installed. Ask whoever looks after this server.";
const OPEN_MODULES: &str = "Open Modules";

/// The row of what the live-TV modules say is on.
const ON_TV_NOW: &str = "On TV now";

/// The orders of a games library that are the server's own.
const LAST_PLAYED: &str = "Last played";
const PLATFORM: &str = "Platform";

/// How a person chose to see a library, kept in their arrangement of the library page under `view`, by
/// `library-<number>`: `shelves` or `grid`, the tab its page opens on.
pub(crate) const SHELVES: &str = "shelves";

/// The words of the music library's own tabs.
const PLAYLISTS: &str = "Playlists";
const MUSIC_VIDEOS: &str = "Music videos";
const VIDEOS_AND_SONGS: &str = "Tie videos to their songs";
const FIND_ALBUM: &str = "Find an album";
const FIND_ARTIST: &str = "Find an artist";
const FIND_PLAYLIST: &str = "Find a playlist";
/// Making a playlist from the Playlists tab.
const NEW_PLAYLIST: &str = "A new playlist";
const MAKE_PLAYLIST: &str = "Make a playlist";
const MAKE_SMART_PLAYLIST: &str = "Make a smart playlist";
const BUILT_IN_LISTS: &str = "Built-in lists";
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
/// How many albums the row of the newest ones has on a music library's front page.
pub const NEWEST_ALBUMS: u32 = 30;
const REDISCOVER: &str = "Rediscover";
const MORE_BY: &str = "More by artists you play";
const HOME_TAB: &str = "Home";
/// What a song's card offers besides playing it.
const GO_TO_SONG: &str = "Go to song";
const GO_TO_ALBUM: &str = "Go to album";
/// The page of new episodes.
const COMING_UP: &str = "Coming up";
const NOT_HERE: &str = "Not in your library";
/// The row of what others here left for this person.
const LEFT_FOR_YOU: &str = "Left for you";
/// Asking for a title the search didn't find.
const ASK_FOR_IT: &str = "Not here? Ask for it";
/// The button on the Collections page that leads to the list the whole house shares.
const HOUSE_LIST: &str = "The house's list";
/// What Home's greeting is called where its sections are arranged.
pub(crate) const GREETING_NAME: &str = "Greeting";
/// Finding something for everyone on the sofa.
pub(crate) const WHAT_TO_WATCH: &str = "What shall we watch?";
const EMPTY_MUSIC: &str = "No music yet.";
const EMPTY_BOOKS: &str = "No audiobooks yet.";
const EMPTY_PODCASTS: &str = "Your podcasts will live here.";
const FILL_AND_SCAN: &str = "Add files to this library's folders. They appear after a scan.";
const JUST_FINISHED: &str = "Finished lately";
const FILL_PODCASTS: &str = "Whoever looks after this server can follow podcasts here.";
const FOLLOW_OR_ADD: &str = "Follow one by its name, or add episodes to this library's folders and scan it.";
const FOLLOW_A_PODCAST: &str = "Follow a podcast";
const PODCASTS_FOLLOWED: &str = "Podcasts you follow";
const SCAN: &str = "Scan for changes";
/// The rows and buttons this server adds to the pages of titles, songs and audiobooks.
const WHERE_TO_WATCH: &str = "Where to watch";
const TOP_SONGS: &str = "Top songs";
const SINGLES: &str = "Singles and EPs";
const OTHER_VERSIONS: &str = "Other versions";
const PLAY_ALL: &str = "Play all";
const SHUFFLE_ALL: &str = "Shuffle";
const BOOKS: &str = "Books";
const AUTHORS: &str = "Authors";
const CONTINUE_LISTENING: &str = "Continue listening";
const NEW_BOOKS: &str = "New audiobooks";
const FIND_BOOK: &str = "Find an audiobook";
const FIND_AUTHOR: &str = "Find an author";
const NO_BOOKS: &str = "No audiobooks here.";
const NO_AUTHORS: &str = "No authors here.";
const BY_PLAYS: &str = "Most played";

const IN_BREAKS: &str = "These play in the breaks of your channels. They aren't shown anywhere else.";
const FIND_COMMERCIAL: &str = "Find a commercial";
const NO_COMMERCIALS: &str = "No commercials here yet. Put video files into this library's folders, then scan it.";
const NO_COMMERCIAL_FOUND: &str = "No commercial here is called that.";
const ITS_FOLDERS: &str = "Check its folders";
const NOTHING_TO_WATCH: &str = "Nothing to watch here";
const ONLY_IN_BREAKS: &str = "What this library holds plays between the programs of the channels.";

/// The server's words this file puts on pages that a page's own texts don't show the words' scanner.
pub(crate) const WORDS: &[&str] = &[
    ADD_LIBRARY,
    ADD_LIBRARY_BUTTON,
    FINISH_SETUP,
    NOTHING_SHARED,
    IN_BREAKS,
    FIND_COMMERCIAL,
    NO_COMMERCIALS,
    NO_COMMERCIAL_FOUND,
    ITS_FOLDERS,
    NOTHING_TO_WATCH,
    ONLY_IN_BREAKS,
    NEEDS_MODULE,
    NEEDS_MODULE_ADMIN,
    NEEDS_MODULE_ASK,
    OPEN_MODULES,
    ON_TV_NOW,
    LAST_PLAYED,
    PLATFORM,
    RULE_KINDS,
    RULE_GENRES,
    PLAYLISTS,
    MUSIC_VIDEOS,
    VIDEOS_AND_SONGS,
    FIND_ALBUM,
    FIND_ARTIST,
    FIND_PLAYLIST,
    NEW_PLAYLIST,
    MAKE_PLAYLIST,
    MAKE_SMART_PLAYLIST,
    BUILT_IN_LISTS,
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
    MORE_BY,
    HOME_TAB,
    GO_TO_SONG,
    GO_TO_ALBUM,
    GREETING_NAME,
    WHAT_TO_WATCH,
    ASK_FOR_IT,
    HOUSE_LIST,
    COMING_UP,
    NOT_HERE,
    THIS_WEEK_THEN,
    PHOTO_PEOPLE,
    EMPTY_MUSIC,
    EMPTY_BOOKS,
    EMPTY_PODCASTS,
    FILL_AND_SCAN,
    JUST_FINISHED,
    FILL_PODCASTS,
    FOLLOW_OR_ADD,
    FOLLOW_A_PODCAST,
    PODCASTS_FOLLOWED,
    SCAN,
    WHERE_TO_WATCH,
    TOP_SONGS,
    SINGLES,
    OTHER_VERSIONS,
    PLAY_ALL,
    SHUFFLE_ALL,
    BOOKS,
    AUTHORS,
    CONTINUE_LISTENING,
    NEW_BOOKS,
    FIND_BOOK,
    FIND_AUTHOR,
    NO_BOOKS,
    NO_AUTHORS,
    BY_PLAYS,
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
                    "limit" | "page" => "int",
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
        commands: canvas_commands(),
        sources: vec![
            source("ruleChoices", "A smart playlist's choices", "view", "tile", &["part", "page"]),
            source("photos", "Photos by the day they were taken", "photo", "photo", &["library", "part"]),
            source("photoPeople", "People named in photos", "view", "circle", &["library"]),
            source("musicPlaylists", PLAYLISTS, "collection", "tile", &["library", "filterable"]),
            source("continueListening", CONTINUE_LISTENING, "album", "square", &["library", "limit"]),
            source("musicBuiltInLists", BUILT_IN_LISTS, "collection", "tile", &["library"]),
            source("newPlaylistName", NEW_PLAYLIST, "view", "tile", &[]),
            source(
                "musicVideos",
                MUSIC_VIDEOS,
                "video",
                "landscape",
                &["library", "filterable", "sort", "desc", "limit"],
            ),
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
            source("musicMoreBy", MORE_BY, "album", "album", &["library"]),
            source("artistTop", TOP_SONGS, "track", "square", &["library", "artist"]),
            source(
                "artistAlbums",
                "An artist's albums",
                "album",
                "album",
                &["library", "artist", "part", "filterable"],
            ),
            source("albumVersions", OTHER_VERSIONS, "album", "album", &["library", "artist", "album"]),
            source("titleLinks", "Where a title leads", "view", "tile", &["item"]),
            source(
                "specials",
                SPECIALS,
                "video",
                "landscape",
                &["item", "show", "season", "library", "album", "artist", "group"],
            ),
            source("commercials", "Commercials", "video", "landscape", &["library", "filterable"]),
            source("notesForMe", LEFT_FOR_YOU, "view", "tile", &[]),
        ],
        ..ws::ModuleUi::default()
    }
}

/// What the buttons of a title's canvas page do.
fn canvas_commands() -> Vec<CommandSpec> {
    let command = |op: &str, label: &str, what: &str| CommandSpec {
        op: op.into(),
        label: label.into(),
        description: what.into(),
        ..CommandSpec::default()
    };
    vec![
        command("canvas.make", "Make a canvas", "Cuts a canvas from a title's own video (item). Administrators."),
        command("canvas.remove", "Remove the canvas", "Removes the canvas the server keeps (item). Administrators."),
    ]
}

/// Whether there is anything on a page for a person to arrange. A page that states what may be changed is taken at its
/// word; Home and a library's page are the person's own; any other needs two rows of what it shows, as a form and the
/// words around it stay where they are.
pub(crate) fn arrangeable(page: &ws::Page) -> bool {
    if let Some(policy) = &page.personal {
        return !policy.allow.is_empty();
    }
    let shown = page.sections.iter().filter(|s| !s.locked && !s.source.is_empty());
    let rows: usize = shown.map(|s| if s.repeat.is_some() { 2 } else { 1 }).sum();
    matches!(page.kind.as_str(), "home" | "library") || rows > 1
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

/// Opens a library's page on the tab this person chose for the library: its shelves, or all its titles. A tab named in
/// the address comes first, and a filter or an order shows the titles it narrows.
pub(crate) fn opens_as_chosen(page: &mut ws::Page, chosen: Option<&ws::Personal>, library: i64) {
    let way = chosen.and_then(|p| p.view.get(&format!("library-{library}")));
    let tab = match way.map(String::as_str) {
        Some(SHELVES) => SHELVES,
        Some("grid") => "titles",
        _ => return,
    };
    if let Some(views) = page.sections.iter_mut().find(|s| s.id == "views" && s.component == "Tabs") {
        views.props.insert("default".into(), tab.into());
    }
}

/// Whether a page or one of its sections already shows this source.
fn shows(sections: &[ws::Section], kind: &str) -> bool {
    sections.iter().any(|s| s.source.get("type").is_some_and(|t| t == kind) || shows(&s.children, kind))
}

/// Puts what is on TV on a built-in Home: a row for every module source offered for home screens (`topShelf`) that
/// gives channels; [`to_watch_first`] gives them their place. No module is named; with none there is no row. Whoever
/// is kept from a module has none of its sources in `ui`, and each row is answered within the profile's limits.
pub(crate) fn on_tv_now(page: &mut ws::Page, ui: &ws::ModuleSet) {
    if page.id != "home" {
        return;
    }
    let live: Vec<_> = ui.top_shelf().filter(|s| s.yields.iter().any(|y| y == "channel")).collect();
    let lists = std::iter::once(&mut page.sections).chain(page.variants.iter_mut().map(|v| &mut v.sections));
    for sections in lists {
        for (n, source) in live.iter().enumerate() {
            if shows(sections, &source.kind) {
                continue;
            }
            // Only the first is called "On TV now"; a second module's row has its own name.
            let title = if n == 0 { ON_TV_NOW } else { &source.label };
            let id = format!("tv-now-{}", source.kind.replace('.', "-"));
            let mut row = section(&id, "Shelf", json!({"title": title}), json!({"type": source.kind}));
            row.scope = source.kind.split_once('.').map(|(module, _)| module.to_owned()).unwrap_or_default();
            sections.push(row);
        }
    }
}

/// Says at the top of a library's page that a module is missing, and to an administrator where to get it.
pub(crate) fn needs_module(page: &mut ws::Page, admin: bool) {
    let mut props = json!({"tone": "warning", "icon": "modules", "title": NEEDS_MODULE});
    if admin {
        props["text"] = NEEDS_MODULE_ADMIN.into();
        props["buttonLabel"] = OPEN_MODULES.into();
        props["to"] = "/settings/modules".into();
    } else {
        props["text"] = NEEDS_MODULE_ASK.into();
    }
    for sections in std::iter::once(&mut page.sections).chain(page.variants.iter_mut().map(|v| &mut v.sections)) {
        sections.insert(0, section("needs-module", "Notice", props.clone(), Value::Null));
    }
}

/// Draws a library of commercials that is kept off the menus: to an administrator what is in it, as a plain list, and
/// to anyone else nothing. The usual page would say that nothing was found in its folders.
pub(crate) fn commercials(page: &mut ws::Page, admin: bool, nothing: bool) {
    page.variants.clear();
    page.sections.clear();
    // There is nothing on it for a person to arrange.
    page.personal = Some(ws::PersonalPolicy::default());
    if admin && nothing {
        let button = |id: &str, props: Value| section(id, "Button", props, Value::Null);
        page.sections = vec![
            section("none-yet", "Text", json!({"text": NO_COMMERCIALS}), Value::Null),
            ws::Section {
                children: vec![
                    button(
                        "scan",
                        json!({"label": SCAN, "icon": "refresh", "variant": "primary", "op": "library.scan", "item": "$library"}),
                    ),
                    button(
                        "folders",
                        json!({"label": ITS_FOLDERS, "variant": "secondary", "to": "/settings/libraries"}),
                    ),
                ],
                ..section("fill-it", "Stack", json!({"direction": "row", "gap": "s", "wrap": true}), Value::Null)
            },
        ];
    } else if admin {
        let source = json!({"type": "server.commercials", "library": "$library", "filterable": true});
        let list = json!({"empty": "message", "emptyText": NO_COMMERCIAL_FOUND});
        page.sections = vec![search_box("commercials", FIND_COMMERCIAL), section("commercials", "List", list, source)];
    }
}

/// Says above it where they play.
pub(crate) fn about_commercials(page: &mut ws::Page, admin: bool) {
    let about = if admin {
        section("in-breaks", "Text", json!({"text": IN_BREAKS}), Value::Null)
    } else {
        let notice = json!({"tone": "info", "title": NOTHING_TO_WATCH, "text": ONLY_IN_BREAKS});
        section("in-breaks", "Notice", notice, Value::Null)
    };
    page.sections.insert(0, about);
}

/// Text as it goes into an address.
fn in_address(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => char::from(b).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The address of the wishes page with its form filled in: the page `wishes/mine/<kind>/<year>/<title>`, the title
/// encoded once inside the page's ID and the ID once more in the address. A year of 0 is none.
pub fn wish_address(kind: &str, year: i32, title: &str) -> String {
    let title: String = title.chars().take(200).collect();
    let id = format!("wishes/mine/{kind}/{year}/{}", in_address(&title));
    format!("/page/{}", in_address(&id))
}

/// Ends the search with a way to ask for what isn't here, carrying the words searched for into the form.
pub(crate) fn ask_for_it(page: &mut ws::Page, words: &str) {
    let to = match words.trim() {
        "" => "/page/wishes%2Fmine".to_owned(),
        words => wish_address("any", 0, words),
    };
    let props = json!({"label": ASK_FOR_IT, "icon": "star", "variant": "secondary", "to": to});
    page.sections.push(section("ask-for-it", "Button", props, Value::Null));
}

/// Adds what comes when to a library of shows, as a third view beside its shelves and all its titles.
fn coming_up(page: &mut ws::Page) {
    let list = json!({"headingStyle": "plain", "empty": "message",
        "emptyText": "No new episodes are known of the shows you watch or like."});
    let source = json!({"type": format!("{}.comingUp", crate::SERVER), "part": "all"});
    let more = json!({"label": "Calendar and every show", "icon": "calendar", "variant": "secondary", "to": "/page/coming%2Fup"});
    let rows = vec![section("coming-list", "List", list, source), section("coming-more", "Button", more, Value::Null)];
    for sections in std::iter::once(&mut page.sections).chain(page.variants.iter_mut().map(|v| &mut v.sections)) {
        if let Some(views) = sections.iter_mut().find(|s| s.id == "views" && s.component == "Tabs") {
            views.children.push(tab("coming", COMING_UP, "calendar", rows.clone()));
        }
    }
}

/// Puts the way to something to watch together on Home, on the greeting's line.
pub(crate) fn what_to_watch(page: &mut ws::Page) {
    if page.id != "home" {
        return;
    }
    let props = json!({"label": WHAT_TO_WATCH, "icon": "users", "variant": "secondary", "to": "/page/together%2Fpick"});
    for sections in std::iter::once(&mut page.sections).chain(page.variants.iter_mut().map(|v| &mut v.sections)) {
        let button = section("what-to-watch", "Button", props.clone(), Value::Null);
        let Some(line) = sections.iter_mut().find(|s| s.id == "greeting" && s.component == "Text") else {
            sections.push(button);
            continue;
        };
        let across = json!({"direction": "row", "gap": "l", "align": "center", "wrap": true});
        let mut hello = std::mem::replace(line, section("greeting", "Stack", across, Value::Null));
        hello.id = "greeting-text".into();
        line.children = vec![hello, button];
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

/// Under Home's greeting, what others here left for this person. Nothing is shown when there is nothing.
fn left_for_you(page: &mut ws::Page) {
    if has(page, "left-for-you") {
        return;
    }
    let props = json!({"title": LEFT_FOR_YOU, "headingStyle": "plain", "empty": "hide"});
    let source = json!({"type": "server.notesForMe"});
    let row = section("left-for-you", "List", props, source);
    for sections in std::iter::once(&mut page.sections).chain(page.variants.iter_mut().map(|v| &mut v.sections)) {
        let at = sections.iter().position(|s| s.id == "greeting").map_or(0, |n| n + 1);
        sections.insert(at, row.clone());
    }
}

/// A row of the photos taken this week in past years, on Home and on top of a photo library. The library itself goes by
/// the day a photo was taken.
fn photos_then(page: &mut ws::Page) {
    let kind = format!("{}.photos", crate::SERVER);
    let props = json!({"title": THIS_WEEK_THEN, "cardStyle": "square", "empty": "hide", "seeAll": "never"});
    let home = page.id == "home";
    let library = json!(if home { "" } else { "$library" });
    let mut source = json!({"type": kind.clone(), "part": "then"});
    if !home {
        source["library"] = library.clone();
    }
    let row = section("photos-then", "Shelf", props, source);
    for sections in std::iter::once(&mut page.sections).chain(page.variants.iter_mut().map(|v| &mut v.sections)) {
        for all in sections.iter_mut().filter(|s| !home && s.id == "all" && s.source_type() == "recentlyAdded") {
            all.source = section("all", "Grid", json!({}), json!({"type": kind.clone(), "library": library})).source;
            // The row above it is of photos too, so this one says what it is.
            all.props.entry("title").or_insert_with(|| json!("All photos"));
        }
        let at =
            if home { sections.iter().position(|s| s.id == "recent").map_or(sections.len(), |n| n + 1) } else { 0 };
        sections.insert(at, row.clone());
        if !home {
            let props = json!({"title": PHOTO_PEOPLE, "cardStyle": "circle", "empty": "hide", "seeAll": "never"});
            let source = json!({"type": format!("{}.photoPeople", crate::SERVER), "library": "$library"});
            sections.insert(at + 1, section("photo-people", "Shelf", props, source));
        }
    }
}

/// A photo library with only the photos of one person, by the name in their files.
pub(crate) fn only_pictured(page: &mut ws::Page, name: &str) {
    let kind = format!("{}.photos", crate::SERVER);
    for sections in std::iter::once(&mut page.sections).chain(page.variants.iter_mut().map(|v| &mut v.sections)) {
        if !sections.iter().any(|s| s.id == "all" && s.source_type() == kind) {
            continue;
        }
        sections.retain(|s| !matches!(s.id.as_str(), "photos-then" | "photo-people"));
        for all in sections.iter_mut().filter(|s| s.id == "all") {
            all.props.insert("title".into(), wms_words::isolate(name).into());
            all.source.insert("pictured".into(), name.into());
        }
    }
}

/// Puts Home in order: the big picture, the greeting, what the person was in the middle of, the next episodes and what is
/// new, then what modules have, such as what is on TV now, and only then the libraries, which the menu has too, and what
/// else there is. What a module has to say, in a notice or a banner, stays by the greeting.
pub(crate) fn to_watch_first(page: &mut ws::Page) {
    if page.id != "home" {
        return;
    }
    const ORDER: [&str; 11] = [
        "setup",
        "welcome",
        "welcome-guest",
        "hero",
        "greeting",
        "left-for-you",
        "jump",
        "nextup",
        "recent",
        "new-music-videos",
        "photos-then",
    ];
    for sections in std::iter::once(&mut page.sections).chain(page.variants.iter_mut().map(|v| &mut v.sections)) {
        let greeting = ORDER.iter().position(|id| *id == "greeting").unwrap_or_default();
        sections.sort_by_key(|s| match ORDER.iter().position(|id| *id == s.id) {
            Some(at) => at,
            None if s.scope.is_empty() && s.id != "modules" => ORDER.len() + 1,
            None if matches!(s.component.as_str(), "Notice" | "Banner") => greeting,
            None => ORDER.len(),
        });
    }
}

/// Home as a child has it: a few rows of large pictures. What is read rather than looked at, such as notes and offers of
/// something to press, isn't there; what modules offer a child stays, below what is new.
pub(crate) fn for_a_child(page: &mut ws::Page) {
    if page.id != "home" {
        return;
    }
    const GONE: [&str; 6] = ["left-for-you", "photos-then", "foryou", "shuffle", "view", "new-music-videos"];
    for sections in std::iter::once(&mut page.sections).chain(page.variants.iter_mut().map(|v| &mut v.sections)) {
        sections.retain(|s| !GONE.contains(&s.id.as_str()) && !(s.component == "List" && !s.source.is_empty()));
        for row in sections.iter_mut().filter(|s| s.component == "Shelf") {
            row.props.insert("cardSize".into(), "l".into());
            // The way to a whole library is its own large card.
            row.props.insert("seeAll".into(), "never".into());
        }
    }
}

/// Home with no library: an administrator is taken to where one is added, and anyone else is told whom to ask.
fn welcomes(page: &mut ws::Page) {
    for sections in std::iter::once(&mut page.sections).chain(page.variants.iter_mut().map(|v| &mut v.sections)) {
        // The web app opens an unfinished setup by itself; anywhere else this says where it is.
        if let Some(setup) = sections.iter_mut().find(|s| s.id == "setup" && s.component == "Notice") {
            setup.props.remove("native");
            setup.props.remove("buttonLabel");
            setup.props.insert("text".into(), FINISH_SETUP.into());
        }
        let Some(at) = sections.iter().position(|s| s.id == "welcome" && s.component == "Notice") else { continue };
        let mut other = sections[at].clone();
        let mine = &mut sections[at];
        mine.when = serde_json::from_value(json!({"admin": true, "flag": "librariesEmpty"})).ok();
        mine.props.remove("native");
        for (name, value) in [("text", ADD_LIBRARY), ("buttonLabel", ADD_LIBRARY_BUTTON), ("to", "/settings/libraries")]
        {
            mine.props.insert(name.into(), value.into());
        }
        other.id = "welcome-guest".into();
        other.when = serde_json::from_value(json!({"flag": "librariesEmpty", "not": {"admin": true}})).ok();
        other.props.remove("native");
        other.props.remove("buttonLabel");
        other.props.insert("text".into(), NOTHING_SHARED.into());
        sections.insert(at + 1, other);
    }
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
    newest["limit"] = NEWEST_ALBUMS.into();
    let mut videos = own("musicVideos");
    videos["sort"] = "added".into();
    videos["desc"] = true.into();
    videos["limit"] = 20.into();
    let mut begun = own("continueListening");
    begun["limit"] = 20.into();
    let mut rows = vec![
        row("quick", QUICK, "tile", own("musicQuick")),
        // Albums, audiobooks and long tracks part way through, each with how far it got.
        row("continue", CONTINUE_LISTENING, "square", begun),
        row("made-for-you", MADE_FOR_YOU, "square", own("musicMixes")),
        row("mixes", MIXES, "square", own("musicGenreMixes")),
        row("newest", NEW_MUSIC, "album", newest),
        row("latest-videos", NEWEST_VIDEOS, "landscape", videos),
        row("most-played", MOST_PLAYED, "square", songs("played", "most-played-songs")),
        row("played-lately", PLAYED_LATELY, "square", songs("recent", "played-lately-songs")),
        row("liked", LIKED_SONGS, "square", songs("liked", "liked-songs")),
        row("your-artists", YOUR_ARTISTS, "circle", own("musicYourArtists")),
        row("rediscover", REDISCOVER, "album", own("musicRediscover")),
        row("more-by", MORE_BY, "album", own("musicMoreBy")),
    ];
    // A library with nothing in it says so.
    says_when_empty(&mut rows[0], EMPTY_MUSIC, FILL_AND_SCAN);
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

/// Puts on the Playlists tab the built-in lists above the person's own, and after them, for whoever may make one, a
/// form for a new playlist and the way to a smart one.
fn playlist_tools(page: &mut ws::Page) {
    let Some(views) = page.sections.iter_mut().find(|s| s.id == "views" && s.component == "Tabs") else { return };
    let Some(tab) = views.children.iter_mut().find(|t| t.id == "playlists") else { return };
    if tab.children.iter().any(|s| s.id == "built-in-lists") {
        return;
    }
    let at = tab.children.iter().position(|s| s.id == "playlists-grid").unwrap_or(tab.children.len());
    let props = json!({"cardStyle": "tile", "empty": "hide"});
    let source = json!({"type": format!("{}.musicBuiltInLists", crate::SERVER), "library": "$library"});
    tab.children.insert(at, section("built-in-lists", "Grid", props, source));
    let makers = serde_json::from_value(json!({"not": {"profileKind": ["kids", "guest"]}})).ok();
    let props = json!({"op": "collection.create", "submitLabel": MAKE_PLAYLIST, "title": NEW_PLAYLIST});
    let mut form = section("new-playlist", "Form", props, Value::Null);
    form.children = vec![section(
        "new-playlist-name",
        "List",
        json!({}),
        json!({"type": format!("{}.newPlaylistName", crate::SERVER)}),
    )];
    let props = json!({"label": MAKE_SMART_PLAYLIST, "icon": "filter", "variant": "secondary", "to": "/smart-list"});
    let smart = section("new-smart-playlist", "Button", props, Value::Null);
    for mut made in [form, smart] {
        made.when.clone_from(&makers);
        tab.children.push(made);
    }
}

/// Lets a music library's albums be narrowed to one artist. Added as a page is drawn, not to the page itself: the
/// catalogue has no such field, so a page an administrator saves must not name it.
pub(crate) fn artists_to_choose(page: &mut ws::Page) {
    fn find(sections: &mut [ws::Section]) {
        for s in sections {
            if s.id == "albums-filters"
                && let Some(Value::Array(fields)) = s.props.get_mut("fields")
                && !fields.iter().any(|f| f == "artist")
            {
                fields.push("artist".into());
            }
            find(&mut s.children);
        }
    }
    find(&mut page.sections);
}

/// Puts, on the tab of a music library's videos, a way to the page that ties each video to its song.
pub(crate) fn to_music_videos(page: &mut ws::Page) {
    let props = json!({"label": VIDEOS_AND_SONGS, "icon": "music", "variant": "secondary", "to": "/music/videos"});
    let views = page.sections.iter_mut().find(|s| s.id == "views" && s.component == "Tabs");
    if let Some(tab) = views.and_then(|v| v.children.iter_mut().find(|t| t.id == "music-videos")) {
        tab.children.insert(0, section("music-videos-link", "Button", props, Value::Null));
    }
}

/// The buttons of a title that plays. Each is drawn only when the title and the profile may use it.
const PLAYABLE_ACTIONS: [&str; 8] =
    ["play", "restart", "watchLater", "watched", "download", "share", "playOn", "watchParty"];

/// Adds, under a title's header, where it leads: the song of a music video.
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

/// The groups of a title's special features, with what each row is called.
const SPECIAL_ROWS: [(&str, &str); 8] = [
    ("trailers", "Special features: trailers"),
    ("making-of", "Special features: making of"),
    ("interviews", "Special features: interviews"),
    ("deleted-scenes", "Special features: deleted scenes"),
    ("commentaries", "Special features: commentaries"),
    ("shorts", "Special features: shorts"),
    ("galleries", "Special features: galleries"),
    ("other", "Special features: other"),
];

/// Adds a title's special features, a row for each group, before what is like it. A group with none isn't there.
fn special_features(page: &mut ws::Page, of: Value) {
    if page.sections.iter().any(|s| s.id.starts_with("specials-")) {
        return;
    }
    let at = page
        .sections
        .iter()
        .position(|s| matches!(s.id.as_str(), "facts" | "similar" | "more"))
        .unwrap_or(page.sections.len());
    let rows = SPECIAL_ROWS.map(|(group, title)| {
        let mut source = of.clone();
        source["type"] = format!("{}.specials", crate::SERVER).into();
        source["group"] = group.into();
        let props = json!({"title": title, "cardStyle": "landscape", "seeAll": "never", "empty": "hide"});
        section(&format!("specials-{group}"), "Shelf", props, source)
    });
    page.sections.splice(at..at, rows);
}

/// Says right under a show's episodes which come next, and to administrators which came out and aren't here. Neither
/// is there when there is nothing to say.
fn comes_and_lacks(page: &mut ws::Page) {
    if page.sections.iter().any(|s| s.id == "gaps") {
        return;
    }
    let at = page
        .sections
        .iter()
        .position(|s| matches!(s.id.as_str(), "facts" | "similar" | "more"))
        .unwrap_or(page.sections.len());
    let row =
        |id: &str, title: &str, source: Value| section(id, "List", json!({"title": title, "empty": "hide"}), source);
    let coming = json!({"type": format!("{}.comingUp", crate::SERVER), "show": "$show"});
    let gaps = json!({"type": format!("{}.showGaps", crate::SERVER), "show": "$show", "season": "$season"});
    page.sections.splice(at..at, [row("coming", COMING_UP, coming), row("gaps", NOT_HERE, gaps)]);
}

/// Says under a film or a show which services have it, before what is like it. Left out when none is known.
fn where_to_watch(page: &mut ws::Page, item: &str) {
    if shows(&page.sections, "watchOptions") {
        return;
    }
    let at = page.sections.iter().position(|s| s.id == "facts" || s.id == "similar").unwrap_or(page.sections.len());
    let props = json!({"title": WHERE_TO_WATCH, "cardStyle": "logo", "seeAll": "never", "empty": "hide"});
    page.sections.insert(at, section("watch-options", "Shelf", props, json!({"type": "watchOptions", "item": item})));
}

/// Leads an artist's page with their most played songs, and keeps albums apart from singles and EPs, in an order the
/// person chooses.
fn artist_rows(page: &mut ws::Page) {
    let Some(at) = page.sections.iter().position(|s| s.id == "albums" && s.component == "Shelf") else { return };
    let own = |name: &str, more: Value| {
        let mut source =
            json!({"type": format!("{}.{name}", crate::SERVER), "library": "$library", "artist": "$artist"});
        if let (Some(source), Value::Object(more)) = (source.as_object_mut(), more) {
            source.extend(more);
        }
        source
    };
    let title = page.sections[at].props.get("title").cloned().unwrap_or_else(|| "Albums".into());
    let orders = json!({
        "fields": [],
        "sorts": ["year", "title", "added"],
        "ownSorts": [{"value": "plays", "label": BY_PLAYS, "descFirst": true}],
        "target": "albums",
    });
    let albums = own("artistAlbums", json!({"part": "albums", "filterable": true}));
    let singles = json!({"title": SINGLES, "cardStyle": "album", "seeAll": "never", "empty": "hide"});
    let top = json!({"title": TOP_SONGS, "empty": "hide"});
    page.sections.splice(
        at..=at,
        [
            section("top-songs", "List", top, own("artistTop", json!({}))),
            section("albums-orders", "FilterBar", orders, Value::Null),
            section("albums", "Grid", json!({"title": title, "cardStyle": "album", "empty": "hide"}), albums),
            section("singles", "Shelf", singles, own("artistAlbums", json!({"part": "singles"}))),
        ],
    );
}

/// Has an album's page offer to play it on another device, and show its other versions.
fn album_rows(page: &mut ws::Page) {
    for header in page.sections.iter_mut().filter(|s| s.component == "DetailHeader") {
        if let Some(Value::Array(actions)) = header.props.get_mut("actions")
            && !actions.iter().any(|a| a == "playOn")
        {
            actions.push("playOn".into());
        }
    }
    let at = page.sections.iter().position(|s| s.id == "more").unwrap_or(page.sections.len());
    let props = json!({"title": OTHER_VERSIONS, "cardStyle": "album", "seeAll": "never", "empty": "hide"});
    let source = json!({"type": format!("{}.albumVersions", crate::SERVER), "library": "$library", "artist": "$artist", "album": "$album"});
    page.sections.insert(at, section("versions", "Shelf", props, source));
}

/// Puts Play and Shuffle above each of a music library's lists of songs, for what that list holds.
fn play_the_songs(sections: &mut [ws::Section]) {
    for s in sections {
        let songs =
            s.children.iter().find(|c| c.component == "List" && c.source.get("type").is_some_and(|t| t == "songs"));
        let view = songs.and_then(|c| c.source.get("view")).and_then(Value::as_str).map(str::to_owned);
        if let Some(view) = view {
            let button = |name: &str, label: &str, icon: &str, shuffle: bool| {
                let params = json!({"view": view, "shuffle": shuffle});
                let props =
                    json!({"label": label, "icon": icon, "op": "queue.play", "item": "$library", "params": params});
                section(&format!("{}-{name}", s.id), "Button", props, Value::Null)
            };
            let row = ws::Section {
                children: vec![
                    button("play", PLAY_ALL, "play", false),
                    button("shuffle", SHUFFLE_ALL, "shuffle", true),
                ],
                ..section(
                    &format!("{}-buttons", s.id),
                    "Stack",
                    json!({"direction": "row", "gap": "s", "wrap": true}),
                    Value::Null,
                )
            };
            s.children.insert(0, row);
        }
        play_the_songs(&mut s.children);
    }
}

/// An audiobook library opens on what is being listened to and what is new, with its books and its authors beside it.
fn audiobook_tabs(page: &mut ws::Page) {
    if page.sections.iter().any(|s| s.component == "Tabs") {
        return;
    }
    let source = |kind: &str| json!({"type": kind, "library": "$library", "sort": "title", "filterable": true});
    let grid = |id: &str, style: &str, empty: &str, source: Value| {
        section(id, "Grid", json!({"cardStyle": style, "empty": "message", "emptyText": empty}), source)
    };
    let orders = |target: &str, sorts: Value, own: Value| {
        let props = json!({"fields": [], "sorts": sorts, "ownSorts": own, "target": target});
        section(&format!("{target}-orders"), "FilterBar", props, Value::Null)
    };
    let shelf = |id: &str, title: &str, source: Value| {
        section(id, "Shelf", json!({"title": title, "cardStyle": "square", "empty": "hide"}), source)
    };
    let mut home = vec![
        shelf(
            "listening",
            CONTINUE_LISTENING,
            json!({"type": format!("{}.continueListening", crate::SERVER), "library": "$library", "limit": 20}),
        ),
        shelf("new-books", NEW_BOOKS, json!({"type": "albums", "library": "$library", "sort": "added", "limit": 30})),
    ];
    says_when_empty(&mut home[1], EMPTY_BOOKS, FILL_AND_SCAN);
    let author = json!([{"value": "artist", "label": AUTHORS}]);
    let books = vec![
        search_box("books-grid", FIND_BOOK),
        orders("books-grid", json!(["title", "year", "added"]), author),
        grid("books-grid", "square", NO_BOOKS, source("albums")),
    ];
    let authors =
        vec![search_box("authors-grid", FIND_AUTHOR), grid("authors-grid", "circle", NO_AUTHORS, source("artists"))];
    let tabs = ws::Section {
        children: vec![
            tab("home", HOME_TAB, "home", home),
            tab("books", BOOKS, "audiobook", books),
            tab("authors", AUTHORS, "artist", authors),
        ],
        ..section("views", "Tabs", json!({"style": "segments"}), Value::Null)
    };
    page.sections.retain(|s| s.id != "listening" && s.id != "all");
    page.sections.push(tabs);
}

/// What the first row of a library says when nothing is in it, and a scan for whoever may start one.
fn says_when_empty(row: &mut ws::Section, text: &str, hint: &str) {
    let scan = json!({"label": SCAN, "op": "library.scan", "item": "$library", "when": {"admin": true}});
    row.props.insert("empty".into(), "message".into());
    row.props.insert("emptyText".into(), text.into());
    row.props.insert("emptyHint".into(), hint.into());
    row.props.insert("emptyAction".into(), scan);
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

/// Under what is running stands what was done last, so that a quiet server's page isn't an empty one.
fn what_was_done(page: &mut ws::Page) {
    let tabs = page.sections.iter_mut().filter(|s| s.component == "Tabs").flat_map(|s| &mut s.children);
    for now in tabs.filter(|t| t.id == "now" && t.children.iter().all(|s| s.id != "lately")) {
        let source = json!({"type": "activity", "part": "history", "limit": 8});
        now.children.push(section("lately", "List", json!({"title": JUST_FINISHED, "empty": "hide"}), source));
    }
}

/// Gives whoever looks after the server the way to the podcasts this library follows, from its page and from where it is
/// empty.
pub(crate) fn to_podcasts(page: &mut ws::Page, library: i64) {
    let to = format!("/page/podcasts%2F{library}");
    let props = json!({"label": PODCASTS_FOLLOWED, "icon": "podcast", "variant": "secondary", "to": to});
    page.actions.push(section("podcasts", "Button", props, Value::Null));
    for shows in page.sections.iter_mut().filter(|s| s.id == "all") {
        shows.props.insert("emptyHint".into(), FOLLOW_OR_ADD.into());
        shows.props.insert("emptyAction".into(), json!({"label": FOLLOW_A_PODCAST, "to": to}));
    }
}

/// The button that clears the recent searches is there only with their list, never among what a search found.
fn clearing_goes_with_the_list(page: &mut ws::Page) {
    for button in page.sections.iter_mut().filter(|s| s.id == "forget") {
        button.when =
            serde_json::from_value(json!({"all": [{"flag": "hasRecentSearches"}, {"not": {"flag": "hasQuery"}}]})).ok();
    }
}

/// A built-in page, by its ID.
pub(crate) fn stock_page(id: &str) -> Option<ws::Page> {
    ws::catalogue::stock_page(id).cloned().map(finished)
}

/// Adds to a smart playlist's form the ticks for its kinds of library and its genres.
fn ticks_the_rule(page: &mut ws::Page) {
    let Some(form) = page.sections.iter_mut().find(|s| s.id == "rule" && s.component == "Form") else { return };
    let choices = format!("{}.ruleChoices", crate::SERVER);
    let shows = json!({"type": choices, "part": "kinds"});
    form.children.push(section("kinds", "List", json!({"title": RULE_KINDS}), shows));
    for n in 0..GENRE_LISTS {
        let props = if n == 0 { json!({"title": RULE_GENRES, "empty": "hide"}) } else { json!({"empty": "hide"}) };
        let shows = json!({"type": choices, "part": "genres", "page": n});
        form.children.push(section(&format!("genres-{n}"), "List", props, shows));
    }
}

/// Puts, beside the lists of one's own, the way to the list the whole house shares.
fn to_house_list(page: &mut ws::Page) {
    if page.actions.iter().any(|s| s.id == "house-list") {
        return;
    }
    let props = json!({"label": HOUSE_LIST, "icon": "users", "variant": "secondary", "to": "/page/house%2Flist"});
    page.actions.push(section("house-list", "Button", props, Value::Null));
}

/// A built-in page with this server's additions.
pub(crate) fn finished(mut page: ws::Page) -> ws::Page {
    match page.id.as_str() {
        "detail" => {
            title_links(&mut page, "$item");
            where_to_watch(&mut page, "$item");
            special_features(&mut page, json!({"item": "$item"}));
        }
        "collections" => to_house_list(&mut page),
        "detail-artist" => {
            artist_rows(&mut page);
            special_features(&mut page, json!({"library": "$library", "artist": "$artist"}));
        }
        "detail-album" => {
            album_rows(&mut page);
            special_features(&mut page, json!({"library": "$library", "artist": "$artist", "album": "$album"}));
        }
        "library-audiobooks" => audiobook_tabs(&mut page),
        "search" => clearing_goes_with_the_list(&mut page),
        "activity" => what_was_done(&mut page),
        "library-podcasts" => {
            for shows in page.sections.iter_mut().filter(|s| s.id == "all") {
                says_when_empty(shows, EMPTY_PODCASTS, FILL_PODCASTS);
            }
        }
        "detail-show" => {
            title_links(&mut page, "$show");
            comes_and_lacks(&mut page);
            where_to_watch(&mut page, "$show");
            special_features(&mut page, json!({"show": "$show", "season": "$season"}));
            opens_on_the_season(&mut page);
        }
        _ => {}
    }
    match page.id.as_str() {
        "home" => {
            greets(&mut page);
            welcomes(&mut page);
            newest_music_videos(&mut page);
            left_for_you(&mut page);
            photos_then(&mut page);
        }
        "library-photos" => photos_then(&mut page),
        "library-shows" | "library-anime" => coming_up(&mut page),
        "library-games" => games_in_order(&mut page),
        "library-music" => {
            more_music(&mut page);
            playlist_tools(&mut page);
            songs_views_apart(&mut page.sections);
            play_the_songs(&mut page.sections);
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
        "smart-list" => ticks_the_rule(&mut page),
        _ => {}
    }
    page
}

/// The page's filters that narrow a list: a search, or a choice in its filter bar. The order it is in doesn't.
const NARROWS: [&str; 23] = [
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
    "within",
    "audio",
    "subtitle",
    "audioFormat",
    "platform",
    "format",
    "reading",
    "edition",
    "search",
];

/// With a search or a filter set, has the lists that follow it say that nothing matches, not that they are empty.
pub(crate) fn says_no_match(page: &mut ws::Page, params: &std::collections::BTreeMap<String, String>) {
    fn say(section: &mut ws::Section) {
        let follows = section.source.get("filterable").and_then(Value::as_bool) == Some(true);
        if follows && section.props.get("empty").is_some_and(|e| e == "message") {
            section.props.insert("emptyText".into(), NOTHING_FOUND.into());
            section.props.insert("emptyHint".into(), NOTHING_HINT.into());
            section.props.remove("emptyAction");
        }
        section.children.iter_mut().for_each(say);
    }
    if NARROWS.iter().any(|name| params.get(*name).is_some_and(|v| !v.is_empty())) {
        page.sections.iter_mut().for_each(say);
        page.variants.iter_mut().flat_map(|v| v.sections.iter_mut()).for_each(say);
    }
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
    fn a_searched_list_says_that_nothing_matches() {
        fn songs(page: &ws::Page) -> String {
            fn find(sections: &[ws::Section]) -> Option<&ws::Section> {
                sections.iter().find_map(|s| if s.id == "all-songs-list" { Some(s) } else { find(&s.children) })
            }
            find(&page.sections).expect("the songs").props["emptyText"].as_str().unwrap_or_default().to_owned()
        }
        let mut page = stock_page("library-music").expect("the page");
        says_no_match(&mut page, &[("sort".to_owned(), "title".to_owned())].into());
        assert_eq!(songs(&page), "No songs here.");
        says_no_match(&mut page, &[("search".to_owned(), "zzz".to_owned())].into());
        assert_eq!(songs(&page), NOTHING_FOUND);
    }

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
        to_watch_first(&mut page);
        let at = page.sections.iter().position(|s| s.id == "tv-now-aerial-now").expect("a row");
        assert!(page.sections.iter().position(|s| s.id == "new-music-videos") < Some(at));
        assert!(page.sections.iter().position(|s| s.id == "libraries") > Some(at));
        assert_eq!(page.sections[at].props["title"], ON_TV_NOW);
        on_tv_now(&mut page, &modules(&[("aerial", "now", "channel", true)]));
        assert_eq!(page.sections.iter().filter(|s| s.id.starts_with("tv-now-")).count(), 1);
    }

    #[test]
    fn a_library_opens_on_the_tab_chosen_for_it() {
        let chosen: ws::Personal =
            serde_json::from_value(json!({"view": {"library-3": "grid", "library-4": "shelves"}}))
                .expect("an arrangement");
        assert_eq!(checkable("library", &chosen).view["library-4"], "grid");
        assert_eq!(checkable("home", &chosen).view["library-4"], SHELVES);

        let ui = ws::ModuleSet::new(vec![declaration()]);
        for (library, tab) in [(3, Some("titles")), (4, Some("shelves")), (5, None)] {
            let mut page = finished(stock_page("library-movies").expect("films"));
            opens_as_chosen(&mut page, Some(&chosen), library);
            let views = page.sections.iter().find(|s| s.id == "views").expect("tabs");
            assert_eq!(views.props.get("default").and_then(|d| d.as_str()), tab, "{library}");
            assert!(tab.is_none_or(|t| views.children.iter().any(|c| c.id == t)), "{library}");
            let wrong: Vec<_> =
                ws::validate_page(&page, &ui).into_iter().filter(|i| i.severity == ws::Severity::Error).collect();
            assert!(wrong.is_empty(), "{wrong:?}");
        }
    }

    #[test]
    fn only_a_page_with_something_to_arrange_offers_it() {
        let page = |id: &str| finished(stock_page(id).expect("a built-in page"));
        for id in ["smart-list", "devices", "creators"] {
            assert!(!arrangeable(&page(id)), "{id}");
        }
        for id in ["home", "library-movies"] {
            assert!(arrangeable(&page(id)), "{id}");
        }
        let mut two = page("smart-list");
        let row = |id: &str| section(id, "Shelf", json!({}), json!({"type": "collections"}));
        two.sections = vec![row("one"), row("two")];
        assert!(arrangeable(&two));
    }

    #[test]
    fn home_greets_once() {
        let mut page = finished(stock_page("home").expect("home"));
        to_watch_first(&mut page);
        assert_eq!(page.sections.iter().filter(|s| s.id == "greeting").count(), 1);
        let at = |id: &str| page.sections.iter().position(|s| s.id == id);
        let order = ["hero", "greeting", "jump", "nextup", "recent", "libraries"].map(at);
        assert!(order[0].is_some() && order.is_sorted(), "{order:?}");
        what_to_watch(&mut page);
        let line = page.sections.iter().find(|s| s.id == "greeting").expect("the greeting");
        assert_eq!(line.children.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["greeting-text", "what-to-watch"]);
        assert!(!page.sections.iter().any(|s| s.id == "what-to-watch"));
    }

    #[test]
    fn the_pages_stay_ones_the_checker_takes() {
        let ui = ws::ModuleSet::new(vec![declaration()]);
        for id in [
            "home",
            "library-games",
            "library-music",
            "library-audiobooks",
            "library-podcasts",
            "detail-show",
            "search",
            "smart-list",
        ] {
            let page = stock_page(id).expect("a built-in page");
            let wrong: Vec<_> =
                ws::validate_page(&page, &ui).into_iter().filter(|i| i.severity == ws::Severity::Error).collect();
            assert!(wrong.is_empty(), "{id}: {wrong:?}");
        }
    }
}
