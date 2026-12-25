// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What an account watched, day by day: who sees it, what their limits leave out, and who may clear whose.

#![allow(clippy::unwrap_used)]

mod support;

use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

async fn add(owner: &Client<Wire>, name: &str, role: Role) -> Account {
    let password = Some(PASSWORD.into_secret());
    owner.create_account(&NewAccount { name: name.into(), password, role, picture: None }).await.unwrap()
}

/// Two films, the second for adults, and an episode of a show: their ids.
async fn stock(server: &Server) -> [i64; 3] {
    let write = server.db.write(|tx| {
        tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
        let add = |kind: &str, title: &str, age: i64, parent: Option<i64>| {
            tx.execute(
                "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, min_age, genres, added_at,
                   updated_at) VALUES (1, ?1, ?2, ?3, ?3, ?3, ?4, '[]', 0, 0)",
                wms_db::rusqlite::params![parent, kind, title, age],
            )?;
            Ok::<_, wms_db::Error>(tx.last_insert_rowid())
        };
        let films = [add("movie", "Paper Boats", 0, None)?, add("movie", "Night Harbour", 18, None)?];
        let show = add("show", "Moon Garden", 0, None)?;
        let season = add("season", "Season 1", 0, Some(show))?;
        Ok::<_, wms_db::Error>([films[0], films[1], add("episode", "First Light", 0, Some(season))?])
    });
    write.await.unwrap()
}

/// Time watched on a day, as playing leaves it.
async fn watched(server: &Server, account: &str, plays: &[(i64, i64, f64)]) {
    let (account, plays): (i64, _) = (account.parse().unwrap(), plays.to_vec());
    let write = server.db.write(move |tx| {
        for (item, day, seconds) in plays {
            let sql = "INSERT INTO play_log (account_id, item_id, day, seconds) VALUES (?1, ?2, ?3, ?4)";
            tx.execute(sql, wms_db::rusqlite::params![account, item, day, seconds])?;
            let sql = "INSERT OR IGNORE INTO item_stats (account_id, item_id, plays, last_at) VALUES (?1, ?2, 1, 0)";
            tx.execute(sql, [account, item])?;
        }
        Ok::<_, wms_db::Error>(())
    });
    write.await.unwrap();
}

/// How many rows are left of an account's record.
async fn rows(server: &Server, account: &str) -> i64 {
    let account: i64 = account.parse().unwrap();
    let read = server.db.read(move |c| {
        let sql = "SELECT (SELECT count(*) FROM play_log WHERE account_id = ?1)
                        + (SELECT count(*) FROM item_stats WHERE account_id = ?1)";
        c.query_row(sql, [account], |r| r.get(0)).map_err(wms_db::Error::from)
    });
    read.await.unwrap()
}

fn titles(h: &WatchHistory) -> Vec<&str> {
    h.entries.iter().map(|e| e.title.as_str()).collect()
}

#[tokio::test]
async fn an_account_reads_its_own_history_in_pages() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let [boats, harbour, light] = stock(&server).await;
    let me = owner.get_me().await.unwrap().id;
    let plays = [(boats, 20_240_105, 600.0), (light, 20_240_105, 1200.0), (harbour, 20_240_106, 5400.0)];
    watched(&server, &me, &plays).await;

    let all = owner.get_watch_history(&GetWatchHistoryQuery::default()).await.unwrap();
    assert_eq!(titles(&all), ["Night Harbour", "First Light", "Paper Boats"], "the newest day first");
    assert_eq!(all.next, None);
    assert_eq!((all.entries[0].day.as_str(), all.entries[0].seconds), ("2024-01-06", 5400.0));
    assert_eq!((all.entries[1].show.as_deref(), all.entries[1].kind), (Some("Moon Garden"), ItemKind::Episode));
    assert!(all.entries[1].show_id.is_some() && all.entries[0].show.is_none() && all.entries[0].show_id.is_none());

    let mut query = GetWatchHistoryQuery { limit: Some(2), ..Default::default() };
    let first = owner.get_watch_history(&query).await.unwrap();
    assert_eq!(titles(&first), ["Night Harbour", "First Light"]);
    query.cursor = first.next;
    let rest = owner.get_watch_history(&query).await.unwrap();
    assert_eq!((titles(&rest), rest.next.as_ref()), (vec!["Paper Boats"], None));
    query.cursor = Some("yesterday".into());
    assert_eq!(code(owner.get_watch_history(&query).await), "invalid");

    // Only what was watched lately.
    owner
        .record_view(&boats.to_string(), &ViewEvent { seconds: Some(60.0), completed: None, skipped: None })
        .await
        .unwrap();
    let today = GetWatchHistoryQuery { days: Some(1), ..Default::default() };
    assert_eq!(titles(&owner.get_watch_history(&today).await.unwrap()), ["Paper Boats"]);
    assert_eq!(code(server.client().get_watch_history(&today).await), "signed_out");
}

#[tokio::test]
async fn whoever_looks_after_a_child_sees_its_history_and_nobody_sees_an_adults() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let [boats, harbour, _] = stock(&server).await;
    let me = owner.get_me().await.unwrap();
    let mum = add(&owner, "mum", Role::Adult).await;
    let kid = add(&owner, "kid", Role::Kids).await;
    let sister = add(&owner, "sister", Role::Kids).await;
    let guest = add(&owner, "guest", Role::Guest).await;
    // The kid watched something its limits hide by now.
    for account in [&me, &mum, &kid, &sister, &guest] {
        watched(&server, &account.id, &[(boats, 20_240_105, 600.0), (harbour, 20_240_106, 900.0)]).await;
    }
    let (parent, child) = (server.sign_in("mum").await, server.sign_in("kid").await);
    let all = GetAccountHistoryQuery::default();

    let own = child.get_watch_history(&GetWatchHistoryQuery::default()).await.unwrap();
    assert_eq!(titles(&own), ["Paper Boats"], "a title its limits hide isn't named");
    let seen = parent.get_account_history(&kid.id, &all).await.unwrap();
    assert_eq!(titles(&seen), ["Night Harbour", "Paper Boats"], "a parent sees all of it");
    assert_eq!(owner.get_account_history(&guest.id, &all).await.unwrap().entries.len(), 2);

    // A guest's is the administrator's to look after; an adult's and an administrator's are their own.
    assert_eq!(code(parent.get_account_history(&guest.id, &all).await), "not_found");
    assert_eq!(code(owner.get_account_history(&mum.id, &all).await), "not_allowed");
    assert_eq!(code(owner.get_account_history(&me.id, &all).await), "not_allowed");
    assert_eq!(code(parent.get_account_history(&mum.id, &all).await), "not_allowed");
    assert_eq!(code(parent.get_account_history(&me.id, &all).await), "not_found");
    assert_eq!(code(owner.get_account_history("9999", &all).await), "not_found");
    assert_eq!(code(child.get_account_history(&sister.id, &all).await), "forbidden");
    assert_eq!(code(child.get_account_history(&kid.id, &all).await), "forbidden");
    assert_eq!(code(server.client().get_account_history(&kid.id, &all).await), "signed_out");

    // An adult who has limits looks after nobody.
    let limits = Limits { blocked_genres: Some(vec!["Horror".into()]), ..Limits::default() };
    owner.set_limits(&mum.id, &limits).await.unwrap();
    assert_eq!(code(parent.get_account_history(&kid.id, &all).await), "not_found");
    assert_eq!(code(parent.clear_account_history(&kid.id).await), "not_found");
    assert_eq!(rows(&server, &kid.id).await, 4);
}

#[tokio::test]
async fn clearing_a_history_takes_that_accounts_and_no_others() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let [boats, ..] = stock(&server).await;
    let me = owner.get_me().await.unwrap();
    let mum = add(&owner, "mum", Role::Adult).await;
    let kid = add(&owner, "kid", Role::Kids).await;
    let sister = add(&owner, "sister", Role::Kids).await;
    let accounts = [&me, &mum, &kid, &sister];
    for account in accounts {
        watched(&server, &account.id, &[(boats, 20_240_105, 600.0)]).await;
    }
    let left = async || {
        let mut left = vec![];
        for account in accounts {
            left.push(rows(&server, &account.id).await);
        }
        left
    };
    let (parent, child) = (server.sign_in("mum").await, server.sign_in("kid").await);
    child
        .save_progress(
            &boats.to_string(),
            &ProgressInput { position_ms: 600_000, watched: None, paused: None, made_at: None },
        )
        .await
        .unwrap();
    let before = left().await;

    // Refused, and nothing is gone.
    assert_eq!(code(child.clear_account_history(&sister.id).await), "forbidden");
    assert_eq!(code(owner.clear_account_history(&mum.id).await), "not_allowed");
    assert_eq!(code(owner.clear_account_history(&me.id).await), "not_allowed");
    assert_eq!(code(parent.clear_account_history(&me.id).await), "not_found");
    assert_eq!(code(owner.clear_account_history("9999").await), "not_found");
    assert_eq!(code(server.client().clear_account_history(&kid.id).await), "signed_out");
    assert_eq!(left().await, before);

    // A parent clears the child's; where the child was in the film stays.
    parent.clear_account_history(&kid.id).await.unwrap();
    assert_eq!(left().await, [before[0], before[1], 0, before[3]]);
    assert_eq!(child.get_progress(&boats.to_string()).await.unwrap().position_ms, 600_000);
    // Everyone clears their own.
    parent.clear_watch_history().await.unwrap();
    assert_eq!(left().await, [before[0], 0, 0, before[3]]);
}

#[tokio::test]
async fn a_history_goes_along_to_another_account_without_telling_what_its_limits_hide() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let [boats, harbour, light] = stock(&server).await;
    let me = owner.get_me().await.unwrap().id;
    watched(&server, &me, &[(boats, 20_261_201, 600.0), (harbour, 20_261_202, 700.0), (light, 20_261_203, 800.0)])
        .await;
    owner.set_watched(&boats.to_string()).await.unwrap();
    let file = owner.export_my_history().await.unwrap();
    assert_eq!(file.titles.len(), 3);

    let again = owner.import_my_history(&file).await.unwrap();
    assert_eq!((again.found, again.missing.len()), (3, 0));
    assert_eq!(owner.export_my_history().await.unwrap().titles, file.titles, "read in twice, nothing changes");

    let kid = add(&owner, "kid", Role::Kids).await;
    let ages = Some(AgeLimit { age: 7, unrated: true });
    owner.set_limits(&kid.id, &Limits { ages, ..Limits::default() }).await.unwrap();
    let child = server.sign_in("kid").await;
    let came = child.import_my_history(&file).await.unwrap();
    assert_eq!((came.found, came.missing), (2, vec!["Night Harbour".to_owned()]));
    assert_eq!(
        titles(&child.get_watch_history(&GetWatchHistoryQuery::default()).await.unwrap()),
        ["First Light", "Paper Boats"]
    );
}
