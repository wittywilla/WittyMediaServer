// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What comes: only of shows the person may open, and a calendar address that opens its owner's calendar and no more.

#![allow(clippy::unwrap_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};

use wms_core::{AgeLimit, Core, Limits, Origin, Viewer};
use wms_db::Db;
use wms_library::{Error, Library};

const HERE: Origin =
    Origin { address: IpAddr::V4(Ipv4Addr::LOCALHOST), here: true, home: true, secure: false, proxied: false };
const BASE: &str = "http://media.test:8096";

struct World {
    _dir: tempfile::TempDir,
    core: Core,
    library: Library,
    owner: i64,
}

impl World {
    async fn viewer(&self, who: i64) -> Viewer {
        self.core.viewer_for(who).await.unwrap().unwrap()
    }

    async fn ages(&self, who: i64, age: u8) {
        let limits = Limits { ages: Some(AgeLimit { age, unrated: true }), ..Limits::default() };
        self.core.set_limits(&self.viewer(self.owner).await, who, limits).await.unwrap();
    }

    async fn secret(&self, who: i64) -> String {
        let viewer = self.viewer(who).await;
        self.library.make_calendar(&viewer, BASE.into()).await.unwrap();
        self.library.calendar_link(&viewer).await.unwrap().unwrap().secret
    }

    async fn shut(&self, secret: &str) -> bool {
        matches!(self.library.calendar(secret).await, Err(Error::NotFound))
    }
}

/// Two shows with an episode each that comes in three days, both liked by accounts 7 (kids), 8 (adult) and 9 (guest).
async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let made = core.create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE).await;
    let owner = made.unwrap().account.id;
    let library = Library::start(db.clone(), core.clone()).await.unwrap();
    let day = jiff::ZonedDateTime::now().date().saturating_add(jiff::Span::new().days(3)).to_string();
    let write = db.write(move |tx| {
        tx.execute_batch(
            "INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Shows', 'shows', 0);
             INSERT INTO accounts (id, name, name_key, password_hash, role, created_at)
               VALUES (7, 'kid', 'kid', '', 'kids', 0), (8, 'friend', 'friend', '', 'adult', 0), (9, 'guest', 'guest', '', 'guest', 0);
             INSERT INTO items (id, library_id, kind, key, title, sort_title, min_age, genres, added_at, updated_at)
               VALUES (1, 1, 'show', 'a', 'Night Harbour', 'a', 18, '[]', 0, 0),
                      (2, 1, 'show', 'b', 'Moon Garden', 'b', 0, '[]', 0, 0);",
        )?;
        for show in [1, 2] {
            tx.execute("INSERT INTO listed_shows (show_id, source, asked_at) VALUES (?1, 'A list', 0)", [show])?;
            tx.execute(
                "INSERT INTO listed_episodes (show_id, season, number, title, aired) VALUES (?1, 1, 1, 'One', ?2)",
                wms_db::rusqlite::params![show, day],
            )?;
            for account in [7, 8, 9] {
                tx.execute(
                    "INSERT INTO item_reactions (account_id, item_id, value, created_at) VALUES (?1, ?2, 1, 0)",
                    [account, show],
                )?;
            }
        }
        Ok::<_, wms_db::Error>(())
    });
    write.await.unwrap();
    let w = World { _dir: dir, core, library, owner };
    w.ages(7, 7).await;
    w
}

#[tokio::test]
async fn a_show_kept_from_someone_is_in_neither_their_list_nor_their_calendar() {
    let w = world().await;
    let kid = w.viewer(7).await;
    for followed in [true, false] {
        let shows: Vec<i64> = w.library.coming(&kid, followed).await.unwrap().iter().map(|e| e.show).collect();
        assert_eq!(shows, [2], "{followed}");
    }
    assert!(matches!(w.library.next_of(&kid, 1).await, Err(Error::NotFound)));
    assert!(w.library.next_of(&kid, 2).await.unwrap().is_some());
    assert!(w.library.missing_episodes(&kid).await.is_err());
    assert!(w.library.listing_state(&kid).await.is_err());
    assert!(w.library.collect_season(&kid, 2, 1, false).await.is_err());
    // What someone follows is listed within their limits too: no wider than what comes.
    let followed: Vec<i64> = w.library.followed_shows(&kid).await.unwrap().into_iter().map(|s| s.0).collect();
    assert_eq!(followed, [2]);
    assert!(w.library.hush_missing(&kid, 2, true).await.is_err());

    let secret = w.secret(7).await;
    let calendar = w.library.calendar(&secret).await.unwrap();
    assert!(calendar.contains("Moon Garden") && !calendar.contains("Night Harbour"), "{calendar}");
    // The limits are those of now, not of when the address was made.
    let friends = w.secret(8).await;
    assert!(w.library.calendar(&friends).await.unwrap().contains("Night Harbour"));
    w.ages(8, 12).await;
    assert!(!w.library.calendar(&friends).await.unwrap().contains("Night Harbour"));
}

#[tokio::test]
async fn an_address_that_was_replaced_or_ended_opens_nothing() {
    let w = world().await;
    let first = w.secret(8).await;
    let second = w.secret(8).await;
    assert!(first != second && w.shut(&first).await && !w.shut(&second).await);
    for guess in ["", "x", &second[1..], &format!("{second}x"), &"A".repeat(43)] {
        assert!(w.shut(guess).await, "{guess}");
    }
    w.library.end_calendar(&w.viewer(8).await).await.unwrap();
    assert!(w.shut(&second).await);

    // A guest's profile is for anyone passing through.
    assert!(w.library.make_calendar(&w.viewer(9).await, BASE.into()).await.is_err());

    let last = w.secret(8).await;
    let ended = Limits { last_day: Some("2020-01-31".into()), ..Limits::default() };
    w.core.set_limits(&w.viewer(w.owner).await, 8, ended).await.unwrap();
    assert!(w.shut(&last).await, "the account has ended");
}
