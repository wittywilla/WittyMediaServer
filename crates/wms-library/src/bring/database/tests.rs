// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Files built here after the public descriptions of each kind, with secrets in them that must never come out.

use super::super::{Brought, Mark, Unread, read_brought};
use super::*;

const SECRET: &str = "s3cret-hash-or-token";

/// A database file with this in it.
fn file(sql: &str) -> tempfile::NamedTempFile {
    let file = tempfile::NamedTempFile::new().unwrap();
    Connection::open(file.path()).unwrap().execute_batch(&sql.replace("SECRET", SECRET)).unwrap();
    file
}

fn mark<'a>(b: &'a Brought, person: &str, title: &str) -> &'a Mark {
    let who = b.people.iter().position(|p| p == person).unwrap();
    let found = b.marks.iter().find(|(p, t, _)| *p == who && b.things[*t].told.title == title);
    &found.unwrap_or_else(|| panic!("nothing of {title}")).2
}

fn thing<'a>(b: &'a Brought, title: &str) -> &'a Thing {
    b.things.iter().find(|t| t.told.title == title).unwrap()
}

fn has_no_secret(b: &Brought) {
    assert!(!format!("{b:?}").contains(SECRET), "a secret was read");
}

const SECTIONS: &str = "
  CREATE TABLE accounts (id INTEGER PRIMARY KEY, name TEXT, hashed_password TEXT, salt TEXT, auth_token TEXT);
  INSERT INTO accounts VALUES (1, 'Ann', 'SECRET', 'SECRET', 'SECRET'), (2, 'Bob', 'SECRET', '', ''), (3, 'Idle', '', '', '');
  CREATE TABLE metadata_items (id INTEGER PRIMARY KEY, parent_id INTEGER, metadata_type INTEGER, guid TEXT, title TEXT,
    title_sort TEXT, year INTEGER, \"index\" INTEGER, user_fields TEXT);
  INSERT INTO metadata_items VALUES
    (1, NULL, 1, 'own://movie/aa', 'Paper Boats', '', 2020, NULL, ''),
    (2, NULL, 1, 'com.example.agents.imdb://tt0000002?lang=en', 'Night Harbour', '', 2021, NULL, ''),
    (3, NULL, 2, 'own://show/bb', 'Moon Garden', '', 2019, NULL, ''),
    (4, 3, 3, 'own://season/cc', 'Season 1', '', NULL, 1, ''),
    (5, 4, 4, 'own://episode/dd', 'First Light', '', NULL, 2, ''),
    (6, NULL, 15, 'x://playlist', 'Rainy days', '', NULL, NULL, ''),
    (7, NULL, 15, 'x://nobodys', 'Whose', '', NULL, NULL, '');
  CREATE TABLE metadata_item_settings (id INTEGER PRIMARY KEY, account_id INTEGER, guid TEXT, rating REAL,
    view_offset INTEGER, view_count INTEGER, last_viewed_at INTEGER);
  INSERT INTO metadata_item_settings VALUES
    (1, 1, 'own://movie/aa', 8.0, NULL, 2, 1700000000),
    (2, 1, 'com.example.agents.imdb://tt0000002?lang=en', 5.0, 600000, 0, 1700000500),
    (3, 2, 'own://episode/dd', NULL, NULL, 1, 1700000900),
    (4, 2, 'own://show/bb', NULL, NULL, 1, 1700000900),
    (5, 2, 'own://movie/not-in-the-library', 9.0, NULL, 1, 1700000900);
  CREATE TABLE metadata_item_views (id INTEGER PRIMARY KEY, account_id INTEGER, guid TEXT, metadata_type INTEGER,
    grandparent_title TEXT, parent_index INTEGER, \"index\" INTEGER, title TEXT, viewed_at INTEGER, device_id INTEGER);
  INSERT INTO metadata_item_views VALUES
    (1, 1, 'own://movie/aa', 1, '', -1, 1, 'Paper Boats', 1690000000, 1),
    (2, 1, 'own://movie/aa', 1, '', -1, 1, 'Paper Boats', 1700000000, 1),
    (3, 1, 'own://episode/gone', 4, 'Old Show', 3, 4, 'An Ending', 1600000000, 1);
  CREATE TABLE tags (id INTEGER PRIMARY KEY, tag TEXT, tag_type INTEGER);
  INSERT INTO tags VALUES (1, 'tmdb://77', 314), (2, 'Boats', 2), (3, 'Drama', 1);
  CREATE TABLE taggings (id INTEGER PRIMARY KEY, metadata_item_id INTEGER, tag_id INTEGER);
  INSERT INTO taggings VALUES (1, 1, 1), (2, 1, 2), (3, 2, 3);
  CREATE TABLE metadata_item_accounts (id INTEGER PRIMARY KEY, account_id INTEGER, metadata_item_id INTEGER);
  INSERT INTO metadata_item_accounts VALUES (1, 2, 6);
  CREATE TABLE play_queue_generators (id INTEGER PRIMARY KEY, playlist_id INTEGER, metadata_item_id INTEGER, uri TEXT);
  INSERT INTO play_queue_generators VALUES (1, 6, 1, 'SECRET'), (2, 6, 5, ''), (3, 7, 1, '');
  CREATE TABLE media_items (id INTEGER PRIMARY KEY, metadata_item_id INTEGER);
  INSERT INTO media_items VALUES (11, 1);
  CREATE TABLE media_parts (id INTEGER PRIMARY KEY, media_item_id INTEGER, file TEXT, extra_data TEXT);
  INSERT INTO media_parts VALUES (1, 11, '/films/Paper Boats (2020)/Paper Boats.mkv', 'SECRET');
  CREATE TABLE preferences (name TEXT, value TEXT);
  INSERT INTO preferences VALUES ('token', 'SECRET');";

#[test]
fn a_server_with_sections_is_read() {
    let f = file(SECTIONS);
    let b = read_brought(&[f.path()]).unwrap();
    has_no_secret(&b);
    assert_eq!(b.source, BringSource::Sections);
    assert_eq!(b.people, ["Ann", "Bob"], "somebody with nothing isn't named");
    let boats = mark(&b, "Ann", "Paper Boats");
    assert!(boats.watched && boats.plays == 2 && boats.reaction() == 1);
    assert_eq!(boats.times, [1_690_000_000, 1_700_000_000]);
    let harbour = mark(&b, "Ann", "Night Harbour");
    assert_eq!((harbour.watched, harbour.position_ms, harbour.reaction()), (false, 600_000, 0));
    assert_eq!(thing(&b, "Night Harbour").told.ids["imdb"], "tt0000002");
    assert_eq!(thing(&b, "Paper Boats").told.ids["tmdb"], "77");
    assert_eq!(thing(&b, "Paper Boats").file.as_deref(), Some("paper boats (2020)/paper boats"));
    let light = &thing(&b, "First Light").told;
    assert_eq!((light.show.as_deref(), light.season, light.number), (Some("Moon Garden"), Some(1), Some(2)));
    assert!(mark(&b, "Bob", "First Light").watched);
    assert!(!b.marks.iter().any(|(_, t, _)| b.things[*t].told.kind == "show"), "a show's count isn't a mark on it");
    let ending = &thing(&b, "An Ending").told;
    assert_eq!((ending.show.as_deref(), ending.season, ending.number), (Some("Old Show"), Some(3), Some(4)));
    let lists: Vec<_> = b.lists.iter().map(|l| (l.name.as_str(), l.person, l.things.len())).collect();
    assert_eq!(lists, [("Boats", None, 1), ("Rainy days", Some(1), 2)], "a playlist of nobody's stays behind");
}

const OLDER: &str = "
  CREATE TABLE TypedBaseItems (guid GUID PRIMARY KEY, type TEXT, data BLOB, Name TEXT, Path TEXT, ProductionYear INT,
    IndexNumber INT, ParentIndexNumber INT, SeriesName TEXT, SeriesId GUID, UserDataKey TEXT, ProviderIds TEXT,
    Album TEXT, Artists TEXT, AlbumArtists TEXT);
  INSERT INTO TypedBaseItems VALUES
    (x'000102030405060708090a0b0c0d0e0f', 'A.B.Movies.Movie', NULL, 'Paper Boats', '/films/Paper Boats/Paper Boats.mkv',
      2020, NULL, NULL, NULL, NULL, '77', 'Tmdb=77|Imdb=tt0000001', NULL, NULL, NULL),
    (x'100102030405060708090a0b0c0d0e0f', 'A.B.TV.Series', NULL, 'Moon Garden', '/tv/Moon Garden', 2019, NULL, NULL, NULL,
      NULL, '88', 'Tvdb=88', NULL, NULL, NULL),
    (x'200102030405060708090a0b0c0d0e0f', 'A.B.TV.Episode', NULL, 'First Light', '/tv/Moon Garden/e.mkv', NULL, 2, 1,
      'Moon Garden', x'100102030405060708090a0b0c0d0e0f', '88001002', '', NULL, NULL, NULL),
    (x'300102030405060708090a0b0c0d0e0f', 'A.B.Movies.BoxSet',
      '{\"LinkedChildren\":[{\"Path\":\"/films/Paper Boats/Paper Boats.mkv\",\"Type\":\"Manual\"}]}', 'Boats', '/sets/Boats',
      NULL, NULL, NULL, NULL, NULL, 'x', '', NULL, NULL, NULL),
    (x'400102030405060708090a0b0c0d0e0f', 'A.B.Playlists.Playlist',
      '{\"OwnerUserId\":\"aaaaaaaabbbbccccddddeeeeeeeeeeee\",\"LinkedChildren\":[{\"LibraryItemId\":\"23222120-2524-2726-2829-2a2b2c2d2e2f\"},{\"LibraryItemId\":\"20010203-0405-0607-0809-0a0b0c0d0e0f\"},{\"ItemId\":\"03020100-0504-0706-0809-0a0b0c0d0e0f\"}]}',
      'Rainy days', '/lists/r', NULL, NULL, NULL, NULL, NULL, 'y', '', NULL, NULL, NULL);
  CREATE TABLE UserDatas (key TEXT, userId INT, rating REAL, played BIT, playCount INT, isFavorite BIT,
    playbackPositionTicks BIGINT, lastPlayedDate DATETIME, AudioStreamIndex INT, SubtitleStreamIndex INT);
  INSERT INTO UserDatas VALUES ('77', 1, NULL, 1, 3, 1, 0, '2023-11-14 22:13:20.0000000Z', NULL, NULL),
    ('88001002', 2, NULL, 0, 0, 0, 6000000000, '2023-11-14 22:13:20Z', NULL, NULL);
  CREATE TABLE AccessTokens (Id INTEGER, AccessToken TEXT);
  INSERT INTO AccessTokens VALUES (1, 'SECRET');";

const NAMES: &str = "
  CREATE TABLE Users (Id TEXT, Username TEXT, Password TEXT, EasyPassword TEXT, InternalId INTEGER);
  INSERT INTO Users VALUES ('AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE', 'Ann', 'SECRET', 'SECRET', 1),
    ('BBBBBBBB-BBBB-CCCC-DDDD-EEEEEEEEEEEE', 'Bob', 'SECRET', NULL, 2);";

#[test]
fn a_server_of_items_is_read_from_its_two_files() {
    let (library, names) = (file(OLDER), file(NAMES));
    let b = read_brought(&[names.path(), library.path()]).unwrap();
    has_no_secret(&b);
    assert_eq!((b.source, b.names_missing), (BringSource::Items, false));
    let boats = mark(&b, "Ann", "Paper Boats");
    assert_eq!((boats.watched, boats.plays, boats.at, boats.reaction()), (true, 3, Some(1_700_000_000), 1));
    assert_eq!(thing(&b, "Paper Boats").told.ids["imdb"], "tt0000001");
    assert_eq!(mark(&b, "Bob", "First Light").position_ms, 600_000);
    assert_eq!(thing(&b, "First Light").told.show_ids["tvdb"], "88");
    let lists: Vec<_> = b.lists.iter().map(|l| (l.name.as_str(), l.person, l.things.len())).collect();
    assert_eq!(lists, [("Boats", None, 1), ("Rainy days", Some(0), 1)]);

    let alone = read_brought(&[library.path()]).unwrap();
    assert!(alone.names_missing);
    assert_eq!(alone.people, ["", ""]);
    assert_eq!(read_brought(&[names.path()]), Err(Unread::OnlyNames));
}

#[test]
fn a_newer_server_of_items_is_read_from_one() {
    let f = file(
        "CREATE TABLE BaseItems (Id TEXT PRIMARY KEY, Type TEXT, Data TEXT, Name TEXT, Path TEXT, ProductionYear INTEGER,
           IndexNumber INTEGER, ParentIndexNumber INTEGER, SeriesName TEXT, SeriesId TEXT, Album TEXT, Artists TEXT, AlbumArtists TEXT);
         INSERT INTO BaseItems VALUES ('00000000-0000-0000-0000-00000000000A', 'A.Movies.Movie', NULL, 'Paper Boats',
           '/films/a.mkv', 2020, NULL, NULL, NULL, NULL, NULL, NULL, NULL);
         CREATE TABLE BaseItemProviders (ItemId TEXT, ProviderId TEXT, ProviderValue TEXT);
         INSERT INTO BaseItemProviders VALUES ('00000000-0000-0000-0000-00000000000A', 'Tmdb', '77');
         CREATE TABLE UserData (ItemId TEXT, UserId TEXT, CustomDataKey TEXT, Played INTEGER, PlayCount INTEGER, Rating REAL,
           Likes INTEGER, IsFavorite INTEGER, PlaybackPositionTicks INTEGER, LastPlayedDate TEXT);
         INSERT INTO UserData VALUES ('00000000-0000-0000-0000-00000000000A', 'AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE', 'k', 1, 1,
           NULL, 0, 0, 0, '2023-11-14 22:13:20');
         CREATE TABLE Users (Id TEXT, Username TEXT, Password TEXT, InternalId INTEGER);
         INSERT INTO Users VALUES ('AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE', 'Ann', 'SECRET', 1);
         CREATE TABLE ApiKeys (AccessToken TEXT); INSERT INTO ApiKeys VALUES ('SECRET');",
    );
    let b = read_brought(&[f.path()]).unwrap();
    has_no_secret(&b);
    let boats = mark(&b, "Ann", "Paper Boats");
    assert_eq!((boats.watched, boats.at, boats.reaction()), (true, Some(1_700_000_000), -1));
    assert_eq!(thing(&b, "Paper Boats").told.ids["tmdb"], "77");
}

#[test]
fn a_players_database_is_one_persons() {
    let f = file(
        "CREATE TABLE path (idPath INTEGER PRIMARY KEY, strPath TEXT);
         INSERT INTO path VALUES (1, 'smb://ann:SECRET@nas/films/Paper Boats/');
         CREATE TABLE files (idFile INTEGER PRIMARY KEY, idPath INTEGER, strFilename TEXT, playCount INTEGER, lastPlayed TEXT);
         INSERT INTO files VALUES (1, 1, 'Paper Boats.mkv', 2, '2023-11-14 20:00:00'), (2, 1, 'e.mkv', NULL, NULL);
         CREATE TABLE movie (idMovie INTEGER PRIMARY KEY, idFile INTEGER, c00 TEXT, c07 TEXT, c09 TEXT, premiered TEXT,
           idSet INTEGER, userrating INTEGER);
         INSERT INTO movie VALUES (1, 1, 'Paper Boats', '', '5', '2020-02-03', 1, 3);
         CREATE TABLE tvshow (idShow INTEGER PRIMARY KEY, c00 TEXT, c05 TEXT, userrating INTEGER);
         INSERT INTO tvshow VALUES (1, 'Moon Garden', '2019-01-01', 9);
         CREATE TABLE episode (idEpisode INTEGER PRIMARY KEY, idFile INTEGER, idShow INTEGER, c00 TEXT, c12 TEXT, c13 TEXT, userrating INTEGER);
         INSERT INTO episode VALUES (1, 2, 1, 'First Light', '1', '2', NULL);
         CREATE TABLE bookmark (idBookmark INTEGER PRIMARY KEY, idFile INTEGER, timeInSeconds REAL, totalTimeInSeconds REAL, type INTEGER);
         INSERT INTO bookmark VALUES (1, 2, 600.5, 1200, 1), (2, 2, 900, 1200, 0);
         CREATE TABLE uniqueid (uniqueid_id INTEGER PRIMARY KEY, media_id INTEGER, media_type TEXT, value TEXT, type TEXT);
         INSERT INTO uniqueid VALUES (1, 1, 'movie', '77', 'tmdb'), (2, 1, 'tvshow', '88', 'tvdb');
         CREATE TABLE sets (idSet INTEGER PRIMARY KEY, strSet TEXT); INSERT INTO sets VALUES (1, 'Boats');
         CREATE VIEW movie_view AS SELECT * FROM movie;",
    );
    let b = read_brought(&[f.path()]).unwrap();
    has_no_secret(&b);
    assert_eq!((b.source, b.people.as_slice()), (BringSource::Player, [String::new()].as_slice()));
    let boats = mark(&b, "", "Paper Boats");
    assert_eq!((boats.watched, boats.plays, boats.reaction()), (true, 2, -1));
    assert_eq!(thing(&b, "Paper Boats").file.as_deref(), Some("paper boats/paper boats"));
    let light = mark(&b, "", "First Light");
    assert_eq!((light.watched, light.position_ms), (false, 600_500));
    assert_eq!(thing(&b, "First Light").told.show_ids["tvdb"], "88");
    assert_eq!(mark(&b, "", "Moon Garden").reaction(), 1);
    assert_eq!((b.lists[0].name.as_str(), b.lists[0].person), ("Boats", None));
}

/// Whatever a statement asks for, the columns that aren't named stay shut, and nothing can be written or attached.
#[test]
fn nothing_but_the_named_columns_can_be_read() {
    let f = file(SECTIONS);
    let open = File::open(f.path()).unwrap();
    assert!(open.c.prepare("SELECT name FROM accounts").is_ok());
    for sql in [
        "SELECT auth_token FROM accounts",
        "SELECT hashed_password FROM accounts",
        "SELECT * FROM accounts",
        "SELECT name FROM accounts WHERE auth_token > 'a'",
        "SELECT name FROM accounts ORDER BY salt",
        "SELECT value FROM preferences",
        "SELECT uri FROM play_queue_generators",
        "SELECT sql FROM sqlite_schema",
        "SELECT load_extension('x')",
        "SELECT readfile('/etc/passwd')",
        "SELECT hex(name) FROM accounts",
        "ATTACH 'other.db' AS other",
        "PRAGMA writable_schema = 1",
        "UPDATE accounts SET name = 'x'",
        "DELETE FROM accounts",
        "CREATE TABLE x (y)",
        "CREATE TEMP TABLE x (y)",
        "VACUUM INTO 'copy.db'",
    ] {
        let done = open.c.prepare(sql).and_then(|mut q| q.query([])?.next().map(|_| ()));
        assert!(done.is_err(), "{sql} was let through");
    }
}

#[test]
fn a_secret_is_named_nowhere_in_what_may_be_read() {
    for (table, columns) in READS {
        for column in *columns {
            let name = column.to_lowercase();
            let bad = ["pass", "token", "salt", "hash", "secret", "auth", "email", "pin", "apikey"];
            assert!(!bad.iter().any(|b| name.contains(b)), "{table}.{column}");
        }
    }
}

/// A view or a virtual table under a known name isn't opened: it could read what it likes.
#[test]
fn only_plain_tables_count() {
    let f = file(
        "CREATE TABLE secrets (guid TEXT, token TEXT); INSERT INTO secrets VALUES ('a', 'SECRET');
         CREATE VIEW metadata_items AS SELECT 1 AS id, NULL AS parent_id, 1 AS metadata_type, guid, token AS title FROM secrets;
         CREATE VIEW metadata_item_settings AS SELECT 1 AS account_id, guid, 9.0 AS rating FROM secrets;",
    );
    assert_eq!(read_brought(&[f.path()]), Err(Unread::Unknown));
}

#[test]
fn a_column_that_computes_what_it_may_not_is_refused() {
    let f = file(
        "CREATE TABLE accounts (id INTEGER, token TEXT, name TEXT AS (token));
         INSERT INTO accounts (id, token) VALUES (1, 'SECRET');
         CREATE TABLE metadata_items (id INTEGER, metadata_type INTEGER, guid TEXT, title TEXT);
         INSERT INTO metadata_items VALUES (1, 1, 'a', 'Paper Boats');
         CREATE TABLE metadata_item_settings (account_id INTEGER, guid TEXT, view_count INTEGER);
         INSERT INTO metadata_item_settings VALUES (1, 'a', 1);",
    );
    match read_brought(&[f.path()]) {
        Ok(b) => has_no_secret(&b),
        Err(e) => assert_eq!(e, Unread::Broken),
    }
}

#[test]
fn damaged_and_foreign_files_are_refused() {
    let other = file("CREATE TABLE recipes (name TEXT)");
    assert_eq!(read_brought(&[other.path()]), Err(Unread::Unknown));

    let whole = file(SECTIONS);
    let bytes = std::fs::read(whole.path()).unwrap();
    let cut = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(cut.path(), &bytes[..bytes.len() / 2]).unwrap();
    assert!(read_brought(&[cut.path()]).is_err(), "half a file is never half taken in");
    let two = file(SECTIONS);
    assert_eq!(read_brought(&[whole.path(), two.path()]), Err(Unread::Mixed));
    // Nothing was made beside it.
    let name = whole.path().file_name().unwrap().to_string_lossy().into_owned();
    let beside = std::fs::read_dir(whole.path().parent().unwrap()).unwrap().flatten();
    assert!(!beside.into_iter().any(|e| {
        let other = e.file_name().to_string_lossy().into_owned();
        other != name && other.starts_with(&name)
    }));
}
