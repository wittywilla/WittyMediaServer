// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How fast Home, search and the big lists are with a large library: about 100,000 made-up titles, people, pictures and
//! the history of two accounts, put straight into the tables, then asked for through the API as an administrator and as
//! a child. Not part of the ordinary run:
//!
//! `CARGO_PROFILE_DEV_OPT_LEVEL=2 cargo test -p wms-http --test large_library -- --ignored --nocapture`
//!
//! `BIG_KEEP=<file>` also keeps a copy of the database there, to look at query plans.

#![allow(clippy::unwrap_used, missing_docs)]

mod support;

use std::time::Instant;

use serde_json::{Value, json};
use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::types::{NewAccount, Role};
use wms_db::rusqlite::{Transaction, params};

const FILMS: i64 = 8_000;
const SHOWS: i64 = 1_500;
const EPISODES: i64 = 45_000;
const SONGS: i64 = 45_000;
const ALBUMS: i64 = 4_500;
const ARTISTS: i64 = 900;
const PEOPLE: i64 = 12_000;

const WEB: (&str, &str, i64, i64) = ("web", "web", 1280, 800);

/// Numbers that look random and are the same every time.
struct Dice(u64);

impl Dice {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % below
    }

    fn of<'a>(&mut self, words: &[&'a str]) -> &'a str {
        words[self.next(words.len() as u64) as usize]
    }
}

const FIRST: [&str; 24] = [
    "Amber", "Brisk", "Copper", "Dapple", "Ember", "Fallow", "Gentle", "Hollow", "Indigo", "Juniper", "Kindly",
    "Lumen", "Mossy", "Nimble", "Ochre", "Pewter", "Quiet", "Russet", "Sallow", "Tawny", "Umber", "Velvet", "Wistful",
    "Yonder",
];
const SECOND: [&str; 24] = [
    "Anchor",
    "Bramble",
    "Cinder",
    "Dovecote",
    "Estuary",
    "Ferryman",
    "Gable",
    "Harbour",
    "Inkwell",
    "Jetty",
    "Kettle",
    "Lantern",
    "Meadow",
    "Nettle",
    "Orchard",
    "Pinnace",
    "Quarry",
    "Rookery",
    "Spindle",
    "Thimble",
    "Upland",
    "Viaduct",
    "Weathercock",
    "Yarrow",
];
const GENRES: [&str; 14] = [
    "Action",
    "Adventure",
    "Animation",
    "Comedy",
    "Crime",
    "Documentary",
    "Drama",
    "Family",
    "Fantasy",
    "Horror",
    "Mystery",
    "Romance",
    "Science Fiction",
    "Thriller",
];
const RATINGS: [(Option<i64>, &str); 6] =
    [(Some(0), "U"), (Some(6), "6"), (Some(12), "12"), (Some(16), "16"), (Some(18), "18"), (None, "")];

fn name(d: &mut Dice, n: i64) -> String {
    format!("{} {} {n}", d.of(&FIRST), d.of(&SECOND))
}

struct Add<'a> {
    tx: &'a Transaction<'a>,
    d: Dice,
    files: i64,
}

struct Title<'a> {
    library: i64,
    parent: Option<i64>,
    kind: &'a str,
    title: String,
    number: Option<i64>,
    age: Option<i64>,
    content: &'a str,
    artist: Option<&'a str>,
    album: Option<&'a str>,
}

impl<'a> Title<'a> {
    fn new(library: i64, kind: &'a str, title: String) -> Self {
        let (parent, number, age, content, artist, album) = (None, None, None, "", None, None);
        Title { library, parent, kind, title, number, age, content, artist, album }
    }
}

impl Add<'_> {
    fn title(&mut self, t: &Title<'_>) -> i64 {
        let d = &mut self.d;
        let mut genres = vec![d.of(&GENRES)];
        let other = d.of(&GENRES);
        if other != genres[0] {
            genres.push(other);
        }
        let genres = if matches!(t.kind, "season" | "episode") { "[]".to_owned() } else { json!(genres).to_string() };
        let year = 1960 + d.next(66) as i64;
        let added = 1_600_000_000 + d.next(150_000_000) as i64;
        let rating = d.next(100) as f64 / 10.0;
        let runtime = 120_000 + d.next(7_000_000) as i64;
        let extra = match t.kind {
            "movie" | "episode" => {
                let (w, h) = [(1920, 1080), (3840, 2160), (1280, 720), (720, 576)][d.next(4) as usize];
                json!({"width": w, "height": h, "audioLangs": ["en"], "subLangs": ["en"]}).to_string()
            }
            _ => "{}".to_owned(),
        };
        let overview = "A made-up title for measuring. ".repeat(4);
        let lower = t.title.to_lowercase();
        let insert = "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, number, year, overview, genres,
                studios, tags, rating, content_rating, min_age, runtime_ms, artist, album_artist, album, extra, added_at,
                updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, '[\"Small Pictures\"]', '[]', ?11, ?12, ?13, ?14, ?15, ?15,
                ?16, ?17, ?18, ?18)";
        self.files += 1;
        let key = format!("{}-{}", t.kind, self.files);
        self.tx
            .prepare_cached(insert)
            .unwrap()
            .execute(params![
                t.library, t.parent, t.kind, key, t.title, lower, t.number, year, overview, genres, rating, t.content,
                t.age, runtime, t.artist, t.album, extra, added
            ])
            .unwrap();
        let id = self.tx.last_insert_rowid();
        if matches!(t.kind, "movie" | "episode" | "track") {
            let probe = json!({"container": "mp4", "streams": [{"kind": "video", "codec": "h264"}]}).to_string();
            self.tx
                .prepare_cached(
                    "INSERT INTO media_files (item_id, part, path, size, modified, probe, read_at)
                     VALUES (?1, 0, ?2, 1000000, 0, ?3, 1)",
                )
                .unwrap()
                .execute(params![id, format!("/nowhere/{}/{id}.mkv", t.kind), probe])
                .unwrap();
        }
        let roles: &[&str] = match t.kind {
            "movie" | "show" => &["poster", "backdrop"],
            "season" | "album" => &["poster"],
            "episode" => &["thumbnail"],
            _ => &[],
        };
        for role in roles {
            self.tx
                .prepare_cached(
                    "INSERT INTO item_pictures (item_id, role, source, location) VALUES (?1, ?2, 'beside', ?3)",
                )
                .unwrap()
                .execute(params![id, role, format!("/nowhere/{id}-{role}.jpg")])
                .unwrap();
        }
        let cast = match t.kind {
            "movie" | "show" => 10,
            "episode" => 2,
            _ => 0,
        };
        let mut people = Vec::new();
        for position in 0..cast {
            let person = 1 + self.d.next(PEOPLE as u64) as i64;
            let role = if t.kind == "episode" { "guest" } else { "cast" };
            self.tx
                .prepare_cached(
                    "INSERT OR IGNORE INTO credits (item_id, person_id, source, role, character, position)
                     VALUES (?1, ?2, 'made', ?3, 'Someone', ?4)",
                )
                .unwrap()
                .execute(params![id, person, role, position])
                .unwrap();
            people.push(format!("{} {person}", SECOND[person as usize % SECOND.len()]));
        }
        if let Some(artist) = t.artist {
            people.push(artist.to_owned());
        }
        self.tx
            .prepare_cached("INSERT INTO items_search (rowid, title, original_title, people) VALUES (?1, ?2, '', ?3)")
            .unwrap()
            .execute(params![id, t.title, people.join(" ")])
            .unwrap();
        id
    }
}

/// Fills the library. The playable titles come back by kind.
fn fill(tx: &Transaction<'_>) {
    for (id, name, kind) in [(1, "Films", "movies"), (2, "Series", "shows"), (3, "Music", "music")] {
        tx.execute(
            "INSERT INTO libraries (id, name, kind, created_at) VALUES (?1, ?2, ?3, 0)",
            params![id, name, kind],
        )
        .unwrap();
    }
    let mut add = Add { tx, d: Dice(1), files: 0 };
    for n in 1..=PEOPLE {
        let full = name(&mut add.d, n);
        tx.prepare_cached("INSERT INTO people (id, name, key, sort_name) VALUES (?1, ?2, ?3, ?3)")
            .unwrap()
            .execute(params![n, full, full.to_lowercase()])
            .unwrap();
    }
    for n in 0..FILMS {
        let (age, content) = RATINGS[add.d.next(6) as usize];
        let title = name(&mut add.d, n);
        add.title(&Title { age, content, ..Title::new(1, "movie", title) });
    }
    let seasons = 3;
    let each = EPISODES / SHOWS / seasons;
    for n in 0..SHOWS {
        let (age, content) = RATINGS[add.d.next(6) as usize];
        let title = name(&mut add.d, n);
        let show = add.title(&Title { age, content, ..Title::new(2, "show", title) });
        for s in 1..=seasons {
            let season = add.title(&Title {
                parent: Some(show),
                number: Some(s),
                ..Title::new(2, "season", format!("Season {s}"))
            });
            for e in 1..=each {
                let title = name(&mut add.d, n * 100 + s * 20 + e);
                add.title(&Title { parent: Some(season), number: Some(e), ..Title::new(2, "episode", title) });
            }
        }
    }
    let artists: Vec<(i64, String)> = (0..ARTISTS)
        .map(|n| {
            let title = name(&mut add.d, n);
            (add.title(&Title::new(3, "artist", title.clone())), title)
        })
        .collect();
    for n in 0..ALBUMS {
        let (artist_id, artist) = &artists[(n % ARTISTS) as usize];
        let title = name(&mut add.d, n);
        let album = add.title(&Title {
            parent: Some(*artist_id),
            artist: Some(artist),
            ..Title::new(3, "album", title.clone())
        });
        for t in 1..=SONGS / ALBUMS {
            let song = name(&mut add.d, n * 20 + t);
            add.title(&Title {
                parent: Some(album),
                number: Some(t),
                artist: Some(artist),
                album: Some(&title),
                ..Title::new(3, "track", song)
            });
        }
    }
}

/// What two accounts watched, liked, listened to and put aside.
fn history(tx: &Transaction<'_>, accounts: [i64; 2]) {
    let mut d = Dice(7);
    let now = 1_750_000_000_i64;
    for account in accounts {
        for (kind, many) in [("movie", 600), ("episode", 3_000), ("track", 3_000)] {
            let ids: Vec<i64> = tx
                .prepare("SELECT id FROM items WHERE kind = ?1 ORDER BY id")
                .unwrap()
                .query_map([kind], |r| r.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            for n in 0..many {
                // Episodes are watched in runs, as people watch them.
                let at = if kind == "episode" { (n / 20) * 90 + n % 20 } else { d.next(ids.len() as u64) as usize };
                let item = ids[at % ids.len()];
                let watched = d.next(4) != 0;
                let when = now - d.next(30_000_000) as i64;
                tx.prepare_cached(
                    "INSERT OR IGNORE INTO progress (account_id, item_id, position_ms, runtime_ms, watched, play_count, updated_at)
                     VALUES (?1, ?2, ?3, 6000000, ?4, ?5, ?6)",
                )
                .unwrap()
                .execute(params![account, item, if watched { 0 } else { 900_000 }, watched, i64::from(watched), when])
                .unwrap();
                if n % 10 == 0 {
                    tx.prepare_cached(
                        "INSERT OR IGNORE INTO item_reactions (account_id, item_id, value, created_at) VALUES (?1, ?2, 1, ?3)",
                    )
                    .unwrap()
                    .execute(params![account, item, when])
                    .unwrap();
                }
                tx.prepare_cached(
                    "INSERT OR IGNORE INTO play_log (account_id, item_id, day, seconds) VALUES (?1, ?2, ?3, 600)",
                )
                .unwrap()
                .execute(params![account, item, when / 86_400])
                .unwrap();
            }
        }
    }
}

/// A line of the process's memory figures, in MB.
fn memory(line: &str) -> i64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let kb = status.lines().find_map(|l| l.strip_prefix(line)).and_then(|l| l.split_whitespace().next());
    kb.and_then(|k| k.parse::<i64>().ok()).unwrap_or(0) / 1024
}

struct Asker<'a> {
    server: &'a Server,
    token: String,
    who: &'static str,
}

impl Asker<'_> {
    /// Asks three times (once when it takes seconds), and notes the middle time.
    async fn timed(&self, what: &str, method: &str, path: &str, body: Option<&Value>) -> Value {
        let mut times = Vec::new();
        let mut last = Value::Null;
        for _ in 0..3 {
            let start = Instant::now();
            eprintln!("BEGIN {} {what}", self.who);
            let auth = [("authorization", self.token.as_str())];
            let (status, text) = match body {
                Some(body) => {
                    let (status, _, text) = self.server.json(path, &auth, &body.to_string()).await;
                    (status, text)
                }
                None => {
                    let (status, _, text) = self.server.send(method, path, &auth).await;
                    (status, text)
                }
            };
            eprintln!("END {} {what}", self.who);
            times.push(start.elapsed().as_secs_f64() * 1000.0);
            assert!(status.is_success(), "{what} {path}: {status} {text}");
            last = serde_json::from_str(&text).unwrap_or(Value::Null);
            if times[0] > 2_000.0 {
                break;
            }
        }
        times.sort_by(f64::total_cmp);
        eprintln!("TIME\t{}\t{what}\t{:.1}", self.who, times[times.len() / 2]);
        last
    }

    /// A page as a browser asks for it, then each of its sections' items.
    async fn page(&self, what: &str, screen: &str, params: Value) {
        let (platform, form, width, height) = WEB;
        let body = json!({"platform": platform, "formFactor": form, "width": width, "height": height,
                          "scalePercent": 100, "locale": "en-GB", "params": params});
        let page = self.timed(&format!("{what} page"), "POST", &format!("/api/v2/screens/{screen}"), Some(&body)).await;
        let mut sections = Vec::new();
        find_sections(&page, &mut sections);
        let query: String = params
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, v)| format!("&{k}={}", v.as_str().unwrap_or_default().replace(' ', "%20")))
            .collect();
        for section in sections {
            let path = format!("/api/v2/screens/{screen}/sections/{section}/items?platform=web{query}");
            self.timed(&format!("{what} section {section}"), "GET", &path, None).await;
        }
    }

    /// The first and the tenth page of a list that goes on by a cursor.
    async fn by_cursor(&self, what: &str, path: &str) {
        let first = self.timed(&format!("{what} p1"), "GET", path, None).await;
        let mut cursor = first["nextCursor"].as_str().map(str::to_owned);
        for _ in 0..8 {
            let Some(at) = &cursor else { return };
            let (_, _, text) = self
                .server
                .send("GET", &format!("{path}&cursor={}", encode(at)), &[("authorization", self.token.as_str())])
                .await;
            cursor = serde_json::from_str::<Value>(&text).unwrap()["nextCursor"].as_str().map(str::to_owned);
        }
        if let Some(at) = cursor {
            self.timed(&format!("{what} p10"), "GET", &format!("{path}&cursor={}", encode(&at)), None).await;
        }
    }
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' => char::from(b).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The ids of the sections of a page that have items of their own.
fn find_sections(at: &Value, found: &mut Vec<String>) {
    match at {
        Value::Object(map) => {
            if let (Some(Value::String(id)), true) = (map.get("id"), map.contains_key("component"))
                && (map.contains_key("items") || map.contains_key("more"))
                && !found.contains(id)
            {
                found.push(id.clone());
            }
            map.values().for_each(|v| find_sections(v, found));
        }
        Value::Array(list) => list.iter().for_each(|v| find_sections(v, found)),
        _ => {}
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "measures a library of 100,000 titles, which takes minutes"]
async fn a_large_library() {
    let (server, _app) = Server::start_admin(false, true).await;
    let owner = server.owner().await;
    let new =
        NewAccount { name: "kid".into(), password: Some(PASSWORD.into_secret()), role: Role::Kids, picture: None };
    owner.create_account(&new).await.unwrap();

    let start = Instant::now();
    server
        .db
        .write(|tx| {
            fill(tx);
            let id = |name: &str| tx.query_row("SELECT id FROM accounts WHERE name = ?1", [name], |r| r.get(0));
            history(tx, [id("owner")?, id("kid")?]);
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    let (items, show, season, film): (i64, i64, i64, i64) = server
        .db
        .read(|c| {
            let one = |sql: &str| c.query_row(sql, [], |r| r.get(0));
            Ok::<_, wms_db::Error>((
                one("SELECT count(*) FROM items")?,
                // Ones a child may see.
                one("SELECT id FROM items WHERE kind = 'show' AND min_age = 0 LIMIT 1")?,
                one("SELECT s.id FROM items s JOIN items h ON h.id = s.parent_id WHERE h.kind = 'show' AND h.min_age = 0 LIMIT 1")?,
                one("SELECT id FROM items WHERE kind = 'movie' AND min_age = 0 LIMIT 1")?,
            ))
        })
        .await
        .unwrap();
    eprintln!("filled {items} titles in {:.0} s", start.elapsed().as_secs_f64());
    if let Ok(keep) = std::env::var("BIG_KEEP") {
        let _ = std::fs::remove_file(&keep);
        server.db.read(move |c| c.execute("VACUUM INTO ?1", [keep]).map_err(wms_db::Error::from)).await.unwrap();
    }

    // Peak memory from here on.
    let _ = std::fs::write("/proc/self/clear_refs", "5");
    eprintln!("MEMORY before: {} MB", memory("VmRSS:"));
    for (who, name) in [("admin", "owner"), ("child", "kid")] {
        let asker = Asker { server: &server, token: format!("Bearer {}", server.token(name).await.expose()), who };
        asker.page("home", "home", json!({})).await;
        for words in ["a", "amb", "amber la"] {
            let q = encode(words);
            asker.page(&format!("search '{words}'"), "search", json!({"q": words})).await;
            asker.timed(&format!("search api '{words}'"), "GET", &format!("/api/v2/search?q={q}"), None).await;
        }
        for sort in ["title", "added", "newest", "oldest", "rating", "quality", "shuffle"] {
            for (what, more) in [("films", "library=1"), ("shows", "library=2&titles=show")] {
                let path = format!("/api/v2/browse?{more}&sort={sort}&limit=120");
                asker.timed(&format!("{what} browse {sort} p1"), "GET", &path, None).await;
                asker.timed(&format!("{what} browse {sort} p10"), "GET", &format!("{path}&offset=1080"), None).await;
            }
        }
        for sort in ["title", "added", "released", "rating", "runtime"] {
            asker.by_cursor(&format!("films items {sort}"), &format!("/api/v2/items?library=1&sort={sort}")).await;
            asker
                .by_cursor(
                    &format!("episodes search {sort}"),
                    &format!("/api/v2/items?kind=episode&search=a&sort={sort}"),
                )
                .await;
        }
        for sort in ["title", "artist", "album", "year", "added", "runtime", "released", "random"] {
            asker.by_cursor(&format!("songs {sort}"), &format!("/api/v2/music/songs?sort={sort}")).await;
        }
        asker.by_cursor("albums", "/api/v2/music/albums?sort=title").await;
        asker.by_cursor("artists", "/api/v2/music/artists?limit=100").await;
        asker.timed("season episodes", "GET", &format!("/api/v2/items?parent={season}"), None).await;
        asker.page("show", "detail", json!({"show": show.to_string()})).await;
        asker.page("film", "detail", json!({"item": film.to_string()})).await;
        for (what, library) in [("films", "1"), ("shows", "2"), ("music", "3")] {
            asker.page(&format!("library {what}"), "library", json!({"library": library})).await;
        }
    }
    eprintln!("MEMORY after: {} MB, peak {} MB", memory("VmRSS:"), memory("VmHWM:"));
}
