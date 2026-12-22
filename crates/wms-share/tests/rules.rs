// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The rules of share links, over a real database and library.

#![allow(clippy::unwrap_used)]

use std::net::{IpAddr, Ipv4Addr};

use wms_core::{Core, Db, Feature, Limits, Origin, Role, Viewer};
use wms_library::Library;
use wms_share::{Draft, Error, Kind, Shares};

const PASSWORD: &str = "correct-horse-battery";
const HOME: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 7));
const HERE: Origin = Origin { address: HOME, here: true, home: true, secure: true, proxied: false };

struct World {
    db: Db,
    core: Core,
    shares: Shares,
    owner: Viewer,
    /// A picture for everyone, a video for adults, a song.
    open: i64,
    grown: i64,
    song: i64,
    _folder: tempfile::TempDir,
}

async fn viewer(core: &Core, name: &str) -> Viewer {
    let made = core.sign_in(name, Some(PASSWORD.into()), None, "test".into(), HERE).await.unwrap();
    core.viewer(&made.token).await.unwrap().unwrap()
}

impl World {
    async fn new() -> World {
        let folder = tempfile::tempdir().unwrap();
        let db = Db::open(folder.path()).unwrap();
        let core = Core::new(db.clone()).await.unwrap();
        let library = Library::start(db.clone(), core.clone()).await.unwrap();
        let shares = Shares::start(db.clone(), core.clone(), library, folder.path().join("images")).await.unwrap();
        core.create_first_account("owner", PASSWORD.into(), "test".into(), None, HERE).await.unwrap();
        core.finish_first_run("0.10.0").await.unwrap();
        let owner = viewer(&core, "owner").await;
        let ids = db
            .write(|tx| {
                tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'P', 'photos', 0)", [])?;
                let mut ids = Vec::new();
                for (title, kind, age) in [("Open", "photo", 0), ("Grown", "video", 18), ("Song", "track", 0)] {
                    tx.execute(
                        "INSERT INTO items (library_id, kind, key, title, sort_title, min_age, added_at, updated_at)
                         VALUES (1, ?1, ?2, ?2, lower(?2), ?3, 0, 0)",
                        wms_db::rusqlite::params![kind, title, age],
                    )?;
                    ids.push(tx.last_insert_rowid());
                }
                Ok::<_, wms_db::Error>(ids)
            })
            .await
            .unwrap();
        World { db, core, shares, owner, open: ids[0], grown: ids[1], song: ids[2], _folder: folder }
    }

    async fn account(&self, name: &str, role: Role) -> Viewer {
        self.core.create_account(&self.owner, name, role, Some(PASSWORD.into()), None).await.unwrap();
        viewer(&self.core, name).await
    }

    async fn run(&self, sql: &'static str) {
        self.db.write(move |tx| tx.execute_batch(sql).map_err(wms_db::Error::from)).await.unwrap();
    }
}

fn one(item: i64) -> Draft {
    Draft { kind: Kind::Item, items: vec![item], title: None, days: 7, allow_download: false }
}

fn set(items: Vec<i64>, title: &str) -> Draft {
    Draft { kind: Kind::Photos, items, title: Some(title.into()), days: 0, allow_download: false }
}

fn invalid(result: Result<wms_share::Made, Error>) -> &'static str {
    match result {
        Err(Error::Invalid { field, .. }) => field,
        other => panic!("expected a wrong field, not {other:?}"),
    }
}

#[tokio::test]
async fn who_may_make_a_link_and_of_what() {
    let w = World::new().await;
    let adult = w.account("Ada", Role::Adult).await;
    for role in [Role::Kids, Role::Guest] {
        let name = if role == Role::Kids { "Kit" } else { "Gus" };
        let other = w.account(name, role).await;
        let refused = w.shares.create(&other, one(w.open)).await;
        assert!(matches!(refused, Err(Error::Core(wms_core::Error::NotAllowed(_)))), "{refused:?}");
    }
    w.shares.create(&adult, one(w.open)).await.unwrap();

    // The account limit.
    let off = Limits { off: [Feature::Sharing].into(), ..Limits::default() };
    w.core.set_limits(&w.owner, adult.account.id, off).await.unwrap();
    let limited = viewer(&w.core, "Ada").await;
    let refused = w.shares.create(&limited, one(w.open)).await;
    assert!(matches!(refused, Err(Error::Core(wms_core::Error::FeatureOff(Feature::Sharing)))), "{refused:?}");

    // Originals are downloads, so they take that too.
    let no_downloads = Limits { off: [Feature::Downloads].into(), ..Limits::default() };
    w.core.set_limits(&w.owner, adult.account.id, no_downloads).await.unwrap();
    let limited = viewer(&w.core, "Ada").await;
    let refused = w.shares.create(&limited, Draft { allow_download: true, ..one(w.open) }).await;
    assert!(matches!(refused, Err(Error::Core(wms_core::Error::FeatureOff(Feature::Downloads)))), "{refused:?}");

    // What the maker can't see doesn't exist.
    let ages = Limits { ages: Some(wms_core::AgeLimit { age: 7, unrated: true }), ..Limits::default() };
    w.core.set_limits(&w.owner, adult.account.id, ages).await.unwrap();
    let limited = viewer(&w.core, "Ada").await;
    assert!(matches!(w.shares.create(&limited, one(w.grown)).await, Err(Error::NotFound)));
    let mixed = w.shares.create(&limited, set(vec![w.open, w.grown], "Both")).await;
    assert!(matches!(mixed, Err(Error::NotFound)), "{mixed:?}");
    assert!(matches!(w.shares.create(&limited, one(999_999)).await, Err(Error::NotFound)));

    // Every limit on what goes in.
    let owner = &w.owner;
    assert_eq!(invalid(w.shares.create(owner, one(w.song)).await), "/itemIds");
    assert_eq!(invalid(w.shares.create(owner, set(vec![], "None")).await), "/itemIds");
    assert_eq!(invalid(w.shares.create(owner, set(vec![w.open; 2001], "Many")).await), "/itemIds");
    assert_eq!(
        invalid(w.shares.create(owner, Draft { items: vec![w.open, w.grown], ..one(w.open) }).await),
        "/itemIds"
    );
    for title in ["", "  ", "two\nlines", &"x".repeat(201)] {
        assert_eq!(invalid(w.shares.create(owner, set(vec![w.open], title)).await), "/title", "{title:?}");
    }
    for days in [-1, 3651] {
        assert_eq!(invalid(w.shares.create(owner, Draft { days, ..one(w.open) }).await), "/days");
    }
    let longest = Draft { days: 3650, ..set(vec![w.open, w.open, w.grown], &"é".repeat(200)) };
    let made = w.shares.create(owner, longest).await.unwrap();
    assert_eq!(made.link.items, 2, "the same title once");

    // The server's setting stops new links.
    w.run("INSERT INTO settings (key, value) VALUES ('shareLinks', '0')").await;
    let refused = w.shares.create(owner, one(w.open)).await;
    assert!(matches!(refused, Err(Error::Core(wms_core::Error::NotAllowed(_)))), "{refused:?}");
    // Links already made rest while it's off, and work again when it's on.
    assert!(matches!(w.shares.open(HOME, &made.secret).await, Err(Error::NotFound)));
    w.run("UPDATE settings SET value = '1' WHERE key = 'shareLinks'").await;
    let link = w.shares.open(HOME, &made.secret).await.unwrap();
    assert_eq!(w.shares.contents(&link).await.unwrap().items.len(), 2);
}

#[tokio::test]
async fn the_secret_is_kept_only_as_a_hash() {
    let w = World::new().await;
    let made = w.shares.create(&w.owner, one(w.open)).await.unwrap();
    assert_eq!(made.secret.len(), 43);
    let kept: Vec<u8> = w
        .db
        .read(|c| c.query_row("SELECT secret_hash FROM share_links", [], |r| r.get(0)).map_err(wms_db::Error::from))
        .await
        .unwrap();
    assert_eq!(kept.len(), 32);
    assert!(!kept.windows(8).any(|p| made.secret.as_bytes().windows(8).any(|s| s == p)));
    assert!(!format!("{made:?}").contains(&made.secret));
}

#[tokio::test]
async fn a_link_stops_when_it_or_its_maker_no_longer_stands() {
    let w = World::new().await;
    let adult = w.account("Ada", Role::Adult).await;
    let made = w.shares.create(&adult, set(vec![w.open, w.grown], "Summer")).await.unwrap();
    let opened = || async { w.shares.open(HOME, &made.secret).await };

    // The maker loses sight of one title, then of everything.
    let link = opened().await.unwrap();
    assert_eq!(w.shares.contents(&link).await.unwrap().items.len(), 2);
    let ages = Limits { ages: Some(wms_core::AgeLimit { age: 7, unrated: true }), ..Limits::default() };
    w.core.set_limits(&w.owner, adult.account.id, ages).await.unwrap();
    let link = opened().await.unwrap();
    let held = w.shares.contents(&link).await.unwrap();
    assert_eq!(held.items.iter().map(|i| i.id).collect::<Vec<_>>(), [w.open]);
    assert!(matches!(w.shares.clip(&link, w.grown).await, Err(Error::NotFound)));
    w.core
        .set_limits(&w.owner, adult.account.id, Limits { libraries: Some([].into()), ..Limits::default() })
        .await
        .unwrap();
    let link = opened().await.unwrap();
    assert!(matches!(w.shares.contents(&link).await, Err(Error::NotFound)));

    // Sharing taken away, and the maker made a child.
    let off = Limits { off: [Feature::Sharing].into(), ..Limits::default() };
    w.core.set_limits(&w.owner, adult.account.id, off).await.unwrap();
    assert!(matches!(opened().await, Err(Error::NotFound)));
    w.core.set_limits(&w.owner, adult.account.id, Limits::default()).await.unwrap();
    opened().await.unwrap();
    w.run("UPDATE accounts SET role = 'kids' WHERE name = 'Ada'").await;
    assert!(matches!(opened().await, Err(Error::NotFound)));
    w.run("UPDATE accounts SET role = 'adult' WHERE name = 'Ada'").await;

    // Past its date.
    w.run("UPDATE share_links SET expires_at = unixepoch() + 60").await;
    opened().await.unwrap();
    w.run("UPDATE share_links SET expires_at = unixepoch()").await;
    assert!(matches!(opened().await, Err(Error::NotFound)));
    assert!(w.shares.list(&w.owner, true).await.unwrap().is_empty(), "listing removes what has ended");

    // The account deleted.
    let made = w.shares.create(&adult, one(w.open)).await.unwrap();
    w.core.delete_account(&w.owner, adult.account.id).await.unwrap();
    assert!(matches!(w.shares.open(HOME, &made.secret).await, Err(Error::NotFound)));
    assert!(w.shares.list(&w.owner, true).await.unwrap().is_empty());

    // The title gone from the library.
    let made = w.shares.create(&w.owner, one(w.open)).await.unwrap();
    w.run("DELETE FROM items WHERE title = 'Open'").await;
    let link = w.shares.open(HOME, &made.secret).await.unwrap();
    assert!(matches!(w.shares.contents(&link).await, Err(Error::NotFound)));
}

#[tokio::test]
async fn only_the_maker_or_an_administrator_ends_and_lists_links() {
    let w = World::new().await;
    let (ada, bo) = (w.account("Ada", Role::Adult).await, w.account("Bo", Role::Adult).await);
    let made = w.shares.create(&ada, one(w.grown)).await.unwrap();
    assert!(w.shares.list(&bo, false).await.unwrap().is_empty());
    let all = w.shares.list(&bo, true).await;
    assert!(matches!(all, Err(Error::Core(wms_core::Error::NotAllowed(_)))), "{all:?}");
    let everyone = w.shares.list(&w.owner, true).await.unwrap();
    assert_eq!((everyone.len(), everyone[0].account_name.as_str()), (1, "Ada"));
    assert_eq!(everyone[0].title.as_deref(), Some("Grown"));
    assert!(w.shares.list(&w.owner, false).await.unwrap().is_empty());

    // A maker who can no longer see the title isn't told its name.
    let ages = Limits { ages: Some(wms_core::AgeLimit { age: 7, unrated: true }), ..Limits::default() };
    w.core.set_limits(&w.owner, ada.account.id, ages).await.unwrap();
    let limited = viewer(&w.core, "Ada").await;
    assert_eq!(w.shares.list(&limited, false).await.unwrap()[0].title, None);

    assert!(matches!(w.shares.end(&bo, made.link.id).await, Err(Error::NotFound)));
    w.shares.end(&limited, made.link.id).await.unwrap();
    assert!(matches!(w.shares.end(&limited, made.link.id).await, Err(Error::NotFound)));
    assert!(matches!(w.shares.open(HOME, &made.secret).await, Err(Error::NotFound)));
    let made = w.shares.create(&bo, one(w.open)).await.unwrap();
    w.shares.end(&w.owner, made.link.id).await.unwrap();
}

#[tokio::test]
async fn guessing_secrets_is_slowed_down_and_right_ones_are_not() {
    let w = World::new().await;
    let made = w.shares.create(&w.owner, one(w.open)).await.unwrap();
    for _ in 0..100 {
        w.shares.open(HOME, &made.secret).await.unwrap();
    }
    for n in 0..5 {
        let wrong = format!("{n:0>43}");
        assert!(matches!(w.shares.open(HOME, &wrong).await, Err(Error::NotFound)));
    }
    let waiting = w.shares.open(HOME, &made.secret).await;
    assert!(matches!(waiting, Err(Error::Core(wms_core::Error::TooManyTries { .. }))), "{waiting:?}");
    // Someone else, and signing in from the same address, are not held up.
    w.shares.open("192.0.2.8".parse().unwrap(), &made.secret).await.unwrap();
    viewer(&w.core, "owner").await;
}
