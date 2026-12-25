// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A title's cast, its share links and its likes over the wire: who may ask, who may change, and what a limit hides.

#![allow(clippy::unwrap_used)]

mod support;

use http::StatusCode;
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{BASE_PATH, Client, Error, types::*};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

struct World {
    server: Server,
    owner: Client<Wire>,
    film: String,
    other: String,
    grown: String,
}

async fn world() -> World {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let ids = server
        .db
        .write(|tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
            let mut ids = Vec::new();
            // Each with the rating its age comes from, which saving a title reads again.
            for (title, rating, age) in [("Lantern", "G", 0), ("Kite", "G", 0), ("Grown", "NC-17", 18)] {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, content_rating, min_age, added_at,
                       updated_at)
                     VALUES (1, 'movie', ?1, ?1, lower(?1), ?2, ?3, 0, 0)",
                    wms_db::rusqlite::params![title, rating, age],
                )?;
                ids.push(tx.last_insert_rowid().to_string());
            }
            Ok::<_, wms_db::Error>(ids)
        })
        .await
        .unwrap();
    let [film, other, grown] = <[String; 3]>::try_from(ids).unwrap();
    World { server, owner, film, other, grown }
}

impl World {
    async fn person(&self, name: &str, role: Role, limits: Option<Limits>) -> Client<Wire> {
        let account = NewAccount { name: name.into(), password: Some(PASSWORD.into_secret()), role, picture: None };
        let made = self.owner.create_account(&account).await.unwrap();
        if let Some(limits) = limits {
            self.owner.set_limits(&made.id, &limits).await.unwrap();
        }
        self.server.sign_in(name).await
    }

    async fn kid(&self) -> Client<Wire> {
        let limits = Limits { ages: Some(AgeLimit { age: 7, unrated: false }), ..Limits::default() };
        self.person("Kit", Role::Kids, Some(limits)).await
    }
}

fn credit(name: &str, role: TitleCreditRole, what: &str) -> TitleCreditInput {
    let crew = role == TitleCreditRole::Crew;
    TitleCreditInput {
        person_id: None,
        name: name.into(),
        role,
        character: (!crew).then(|| what.into()),
        department: None,
        job: crew.then(|| what.into()),
    }
}

fn share_of(ids: &[&String]) -> NewShare {
    let set = ids.len() > 1;
    NewShare {
        kind: if set { ShareKind::Photos } else { ShareKind::Item },
        item_ids: ids.iter().map(|id| (*id).clone()).collect(),
        title: set.then(|| "Summer".into()),
        days: 7,
        allow_download: false,
    }
}

#[tokio::test]
async fn nobody_asks_without_signing_in() {
    let w = world().await;
    for path in ["credits", "shares"] {
        let (status, _, _) = w.server.send_bytes("GET", &format!("{BASE_PATH}/items/{}/{path}", w.film), &[]).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
    }
    let (status, _, _) = w.server.send_bytes("GET", &format!("{BASE_PATH}/my-reactions?ids={}", w.film), &[]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn an_administrator_edits_the_cast_and_everyone_who_may_see_the_title_reads_it() {
    let w = world().await;
    let adult = w.person("Ada", Role::Adult, None).await;
    let kid = w.kid().await;
    let list = TitleCreditsInput {
        credits: vec![
            credit("Ben Sample", TitleCreditRole::Crew, "Director"),
            credit("Dee Specimen", TitleCreditRole::Cast, "Her"),
            credit("Cy Instance", TitleCreditRole::Guest, "Him"),
        ],
    };
    for viewer in [&adult, &kid] {
        assert_eq!(code(viewer.set_title_credits(&w.film, &list).await), "forbidden");
        assert_eq!(code(viewer.reset_title_credits(&w.film).await), "forbidden");
    }
    let saved = w.owner.set_title_credits(&w.film, &list).await.unwrap();
    assert!(saved.edited);
    let read = kid.get_title_credits(&w.film).await.unwrap();
    let names: Vec<&str> = read.credits.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Dee Specimen", "Cy Instance", "Ben Sample"]);
    assert_eq!(read.credits[2].department.as_deref(), Some("Directing"));
    // A title out of the child's limits isn't there.
    w.owner.set_title_credits(&w.grown, &list).await.unwrap();
    assert_eq!(code(kid.get_title_credits(&w.grown).await), "not_found");
    assert_eq!(code(w.owner.set_title_credits("999999", &list).await), "not_found");

    // One taken away; then the change undone; then all given back.
    let fewer = TitleCreditsInput { credits: list.credits[1..].to_vec() };
    let saved = w.owner.set_title_credits(&w.film, &fewer).await.unwrap();
    assert_eq!(saved.credits.len(), 2);
    w.owner.undo_meta_batch(&UndoInput { batch: saved.batch }).await.unwrap();
    assert_eq!(w.owner.get_title_credits(&w.film).await.unwrap().credits.len(), 3);
    let back = w.owner.reset_title_credits(&w.film).await.unwrap();
    assert!(back.credits.is_empty() && !back.edited, "{back:?}");
    assert_eq!(code(w.owner.reset_title_credits(&w.film).await), "conflict");
}

#[tokio::test]
async fn a_titles_links_are_its_makers_and_the_administrators() {
    let w = world().await;
    let ada = w.person("Ada", Role::Adult, None).await;
    let bo = w.person("Bo", Role::Adult, None).await;
    let kid = w.kid().await;
    let one = ada.create_share(&share_of(&[&w.film])).await.unwrap().share.id;
    let set = ada.create_share(&share_of(&[&w.film, &w.other])).await.unwrap().share.id;
    let owners = w.owner.create_share(&share_of(&[&w.film])).await.unwrap().share.id;
    ada.create_share(&share_of(&[&w.other])).await.unwrap();

    let ids = |list: ShareList| list.shares.into_iter().map(|s| s.id).collect::<Vec<_>>();
    assert_eq!(ids(ada.list_title_shares(&w.film).await.unwrap()), [set.clone(), one.clone()]);
    assert!(ids(bo.list_title_shares(&w.film).await.unwrap()).is_empty(), "someone else's links");
    assert!(ids(kid.list_title_shares(&w.film).await.unwrap()).is_empty());
    assert_eq!(code(kid.list_title_shares(&w.grown).await), "not_found");
    assert_eq!(code(ada.list_title_shares("999999").await), "not_found");
    assert_eq!(ids(w.owner.list_title_shares(&w.film).await.unwrap()), [owners, set.clone(), one.clone()]);

    // An ended link is gone, and so is one past its date.
    ada.end_share(&one).await.unwrap();
    assert_eq!(ids(ada.list_title_shares(&w.film).await.unwrap()), [set]);
    w.server
        .db
        .write(|tx| tx.execute("UPDATE share_links SET expires_at = 1", []).map_err(wms_db::Error::from))
        .await
        .unwrap();
    assert!(ids(w.owner.list_title_shares(&w.film).await.unwrap()).is_empty());
}

#[tokio::test]
async fn likes_are_read_back_for_many_titles() {
    let w = world().await;
    let kid = w.kid().await;
    w.owner.set_reaction(&w.film, &Reaction { value: 1 }).await.unwrap();
    w.owner.set_reaction(&w.grown, &Reaction { value: -1 }).await.unwrap();
    let ask = ListMyReactionsQuery { ids: format!("{},{},{},x,999999", w.grown, w.other, w.film) };
    let said = w.owner.list_my_reactions(&ask).await.unwrap().reactions;
    let said: Vec<(&str, i32)> = said.iter().map(|r| (r.item_id.as_str(), r.value)).collect();
    assert_eq!(said, [(w.grown.as_str(), -1), (w.film.as_str(), 1)]);
    // Someone else's likes aren't theirs, and a hidden title isn't there.
    assert!(kid.list_my_reactions(&ask).await.unwrap().reactions.is_empty());
}
