// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What each person keeps for themselves, through the API: saved views, how a show's episodes are listed, and the
//! player and music settings.

#![allow(clippy::unwrap_used)]

mod support;

use std::sync::Arc;

use http::StatusCode;
use serde_json::{Value, json};
use support::{PASSWORD, Server};
use wms_screens::{Ask, BoxFuture, Facet, Item, SourceError, SourceRequest, SourceResult, Subject, Titles};

/// A signed-in person: the `Authorization` header's value.
async fn bearer(server: &Server, name: &str) -> String {
    format!("Bearer {}", server.token(name).await.expose())
}

async fn owner(server: &Server) -> String {
    server.owner().await;
    bearer(server, "owner").await
}

/// One request, and its JSON answer (`null` when there's none).
async fn call(server: &Server, method: &str, path: &str, token: &str, body: Option<Value>) -> (StatusCode, Value) {
    let text = body.map(|b| b.to_string());
    let body = text.as_deref().map(|t| ("application/json", t));
    let token = Some(token.trim_start_matches("Bearer ")).filter(|t| !t.is_empty());
    let (status, _, text) = server.raw(method, &format!("/api/v2{path}"), token, body).await;
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

async fn account(server: &Server, admin: &str, name: &str, role: &str) -> (String, String) {
    let body = json!({"name": name, "password": PASSWORD, "role": role});
    let (status, made) = call(server, "POST", "/accounts", admin, Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    (made["id"].as_str().unwrap().to_owned(), bearer(server, name).await)
}

async fn library(server: &Server, admin: &str, name: &str) -> String {
    let folder = server.data.join(name);
    std::fs::create_dir_all(&folder).unwrap();
    let body = json!({"name": name, "kind": "movies", "folders": [folder]});
    let (status, made) = call(server, "POST", "/libraries", admin, Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    made["id"].as_str().unwrap().to_owned()
}

async fn save(server: &Server, token: &str, name: &str, library: &str) -> (StatusCode, Value) {
    let body = json!({"name": name, "libraryId": library, "filter": {"genre": "Drama"}});
    call(server, "POST", "/saved-views", token, Some(body)).await
}

async fn names(server: &Server, token: &str) -> Vec<String> {
    let (status, list) = call(server, "GET", "/saved-views", token, None).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let views = list["views"].as_array().unwrap();
    assert!(views.iter().enumerate().all(|(i, v)| v["position"] == i), "{list}");
    views.iter().map(|v| v["name"].as_str().unwrap().to_owned()).collect()
}

#[tokio::test]
async fn a_view_is_saved_changed_pinned_moved_and_deleted() {
    let server = Server::start().await;
    let token = owner(&server).await;
    let films = library(&server, &token, "Films").await;
    let body = json!({"name": "  Old favourites ", "libraryId": films,
                      "filter": {"genre": "Sci-Fi & Fantasy", "decade": "1980", "sort": "added", "desc": "1", "year": ""}});
    let (status, made) = call(&server, "POST", "/saved-views", &token, Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(made["name"], "Old favourites");
    assert_eq!(made["pinned"], false);
    assert_eq!(made["filter"], json!({"genre": "Sci-Fi & Fantasy", "decade": "1980", "sort": "added", "desc": "1"}));
    let link = format!("/library/{films}?decade=1980&desc=1&genre=Sci-Fi+%26+Fantasy&sort=added");
    assert_eq!(made["link"], link);
    let first = made["id"].as_str().unwrap().to_owned();
    save(&server, &token, "Second", &films).await;
    let (_, third) = save(&server, &token, "Third", &films).await;
    assert_eq!(names(&server, &token).await, ["Old favourites", "Second", "Third"]);

    let path = format!("/saved-views/{first}");
    let change = json!({"name": "Renamed", "filter": {"watched": "no"}, "pinned": true, "position": 2});
    let (status, changed) = call(&server, "PATCH", &path, &token, Some(change)).await;
    assert_eq!(status, StatusCode::OK, "{changed}");
    assert_eq!(changed["filter"], json!({"watched": "no"}));
    assert_eq!((&changed["pinned"], &changed["position"]), (&json!(true), &json!(2)));
    assert_eq!(names(&server, &token).await, ["Second", "Third", "Renamed"]);
    // What is left out stays.
    let third = format!("/saved-views/{}", third["id"].as_str().unwrap());
    let (_, moved) = call(&server, "PATCH", &third, &token, Some(json!({"position": 0}))).await;
    assert_eq!((&moved["name"], &moved["filter"]), (&json!("Third"), &json!({"genre": "Drama"})));
    assert_eq!(names(&server, &token).await, ["Third", "Second", "Renamed"]);

    assert_eq!(call(&server, "DELETE", &path, &token, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&server, "DELETE", &path, &token, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(names(&server, &token).await, ["Third", "Second"]);

    // Removing the library removes its views.
    assert_eq!(call(&server, "DELETE", &format!("/libraries/{films}"), &token, None).await.0, StatusCode::NO_CONTENT);
    assert!(names(&server, &token).await.is_empty());
}

#[tokio::test]
async fn a_view_is_its_owners_alone_and_a_guest_keeps_none() {
    let server = Server::start().await;
    let admin = owner(&server).await;
    let films = library(&server, &admin, "Films").await;
    let (_, adult) = account(&server, &admin, "sam", "adult").await;
    let (_, guest) = account(&server, &admin, "visitor", "guest").await;
    let (_, made) = save(&server, &adult, "Mine", &films).await;
    let path = format!("/saved-views/{}", made["id"].as_str().unwrap());
    for other in [&admin, &guest] {
        assert!(names(&server, other).await.is_empty());
    }
    assert_eq!(call(&server, "PATCH", &path, &admin, Some(json!({"name": "Theirs"}))).await.0, StatusCode::NOT_FOUND);
    assert_eq!(call(&server, "DELETE", &path, &admin, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(save(&server, &guest, "Visit", &films).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&server, "DELETE", &path, &guest, None).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&server, "GET", "/saved-views", "", None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(names(&server, &adult).await, ["Mine"]);
}

#[tokio::test]
async fn a_kids_view_never_reaches_past_its_limits() {
    let server = Server::start().await;
    let admin = owner(&server).await;
    let family = library(&server, &admin, "Family").await;
    let grown = library(&server, &admin, "Grown ups").await;
    let (id, kid) = account(&server, &admin, "robin", "kids").await;
    let limit = |libraries: Value| json!({"libraryIds": libraries});
    let path = format!("/accounts/{id}/limits");
    let (status, set) = call(&server, "PUT", &path, &admin, Some(limit(json!([family, grown])))).await;
    assert_eq!(status, StatusCode::OK, "{set}");
    let (_, first) = save(&server, &kid, "Later closed", &grown).await;
    save(&server, &kid, "Open", &family).await;
    assert_eq!(call(&server, "PUT", &path, &admin, Some(limit(json!([family])))).await.0, StatusCode::OK);

    // The view of a library that's closed now isn't shown, changed or re-pointed.
    assert_eq!(names(&server, &kid).await, ["Open"]);
    let closed = format!("/saved-views/{}", first["id"].as_str().unwrap());
    assert_eq!(call(&server, "PATCH", &closed, &kid, Some(json!({"pinned": true}))).await.0, StatusCode::NOT_FOUND);
    let (status, refused) = save(&server, &kid, "Peek", &grown).await;
    assert_eq!((status, &refused["field"]), (StatusCode::BAD_REQUEST, &json!("/libraryId")), "{refused}");
    let (_, list) = call(&server, "GET", "/saved-views", &kid, None).await;
    let open = format!("/saved-views/{}", list["views"][0]["id"].as_str().unwrap());
    assert_eq!(call(&server, "PATCH", &open, &kid, Some(json!({"libraryId": grown}))).await.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_views_filter_is_checked() {
    let server = Server::start().await;
    let token = owner(&server).await;
    let films = library(&server, &token, "Films").await;
    for filter in [
        json!({"library": "2"}),
        json!({"sort": "size"}),
        json!({"desc": "yes"}),
        json!({"decade": "1985"}),
        json!({"year": "last"}),
        json!({"watched": "all"}),
        json!({"minRating": "11"}),
        json!({"genre": "a\nb"}),
        json!({"genre": "x".repeat(101)}),
    ] {
        let body = json!({"name": "Bad", "libraryId": films, "filter": filter});
        let (status, answer) = call(&server, "POST", "/saved-views", &token, Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{filter}: {answer}");
    }
    for name in ["   ".to_owned(), "n".repeat(61)] {
        assert_eq!(save(&server, &token, &name, &films).await.0, StatusCode::BAD_REQUEST);
    }
    assert_eq!(save(&server, &token, "Nowhere", "999").await.0, StatusCode::BAD_REQUEST);
    assert!(names(&server, &token).await.is_empty());
}

/// Every choice the filter bar has is kept, with the values it sends.
#[tokio::test]
async fn a_view_keeps_every_filter_of_the_bar() {
    let server = Server::start().await;
    let token = owner(&server).await;
    let films = library(&server, &token, "Films").await;
    let filter = json!({
        "genre": "Drama", "decade": "1980", "year": "1985", "content": "PG", "resolution": "4k", "watched": "no",
        "studio": "Tin Lamp", "network": "Channel Nine", "tag": "cosy", "audio": "en", "subtitle": "fr",
        "audioFormat": "AC-3 5.1", "edition": "Long version", "series": "The Lamp Stories", "kind": "movie",
        "service": "lantern", "reading": "unread", "format": "epub", "platform": "Pocket", "minRating": "7", "within": "90", "sort": "added", "desc": "1"
    });
    assert_eq!(filter.as_object().unwrap().len(), wms_core::VIEW_KEYS.len());
    let body = json!({"name": "All of them", "libraryId": films, "filter": filter});
    let (status, made) = call(&server, "POST", "/saved-views", &token, Some(body)).await;
    assert!(status.is_success(), "{made}");
    assert_eq!(made["filter"], filter);
}

#[test]
fn a_view_filters_by_what_the_filter_bar_sends() {
    let bar = witty_screens::catalogue::component("FilterBar").unwrap();
    let mut sent: Vec<&str> = bar.prop("fields").unwrap().options.iter().map(|o| o.value.as_str()).collect();
    sent.extend(["sort", "desc"]);
    assert_eq!(wms_core::VIEW_KEYS.to_vec(), sent);
}

#[tokio::test]
async fn an_account_keeps_at_most_a_hundred_views() {
    let server = Server::start().await;
    let token = owner(&server).await;
    let films = library(&server, &token, "Films").await;
    for n in 0..wms_core::MOST_VIEWS {
        assert_eq!(save(&server, &token, &format!("View {n}"), &films).await.0, StatusCode::CREATED);
    }
    assert_eq!(save(&server, &token, "One more", &films).await.0, StatusCode::CONFLICT);
    // Another account has its own hundred.
    let (_, adult) = account(&server, &token, "sam", "adult").await;
    assert_eq!(save(&server, &adult, "Mine", &films).await.0, StatusCode::CREATED);
}

/// One made-up show with one season of two episodes.
struct Show;

fn title(id: &str, name: &str, kind: &str) -> Item {
    Item { id: id.into(), title: name.into(), kind: kind.into(), season: 1, episode: 1, ..Item::default() }
}

impl Titles for Show {
    fn subject<'a>(&'a self, _: &'a Ask) -> BoxFuture<'a, Result<Subject, SourceError>> {
        Box::pin(async {
            Ok(Subject {
                item: title("7", "Harbour Lights", "show"),
                library_kind: "shows".into(),
                media_kind: "show".into(),
                ..Subject::default()
            })
        })
    }

    fn seasons<'a>(&'a self, _: &'a Ask, _: String) -> BoxFuture<'a, Result<Vec<Item>, SourceError>> {
        Box::pin(async { Ok(vec![Item { season: 1, count: 2, ..Item::default() }]) })
    }

    fn facets<'a>(&'a self, _: &'a Ask, _: String, _: Vec<String>) -> BoxFuture<'a, Result<Vec<Facet>, SourceError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn each<'a>(
        &'a self,
        _: &'a Ask,
        _: String,
        _: Vec<String>,
        _: usize,
    ) -> BoxFuture<'a, Result<Vec<wms_screens::Each>, SourceError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

impl wms_screens::Source for Show {
    fn types(&self) -> &[&'static str] {
        &["episodes"]
    }

    fn items<'a>(&'a self, _: &'a Ask, _: SourceRequest) -> BoxFuture<'a, Result<SourceResult, SourceError>> {
        let items = vec![title("71", "The Tide", "episode"), title("72", "The Gull", "episode")];
        Box::pin(async { Ok(SourceResult { items, ..SourceResult::default() }) })
    }
}

/// How the show's page lists its episodes for this person.
async fn style(server: &Server, token: &str) -> String {
    let ask = json!({"platform": "web", "formFactor": "web", "width": 1280, "height": 800, "scalePercent": 100,
                     "locale": "en-GB", "params": {"show": "7"}});
    let (status, page) = call(server, "POST", "/screens/detail", token, Some(ask)).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    fn find(node: &Value) -> Option<String> {
        if node["type"] == "SeasonList" {
            return node["props"]["style"].as_str().map(str::to_owned);
        }
        node.as_object()
            .map(|o| o.values().find_map(find))
            .or_else(|| node.as_array().map(|a| a.iter().find_map(find)))
            .flatten()
    }
    find(&page).unwrap_or_else(|| panic!("no list of episodes: {page}"))
}

#[tokio::test]
async fn episodes_are_listed_as_the_profile_then_the_show_then_the_server_says() {
    let server = Server::start_with_titles(Arc::new(Show), vec![Arc::new(Show)]).await;
    let admin = owner(&server).await;
    let (_, adult) = account(&server, &admin, "sam", "adult").await;
    assert_eq!(style(&server, &adult).await, "cards");

    let (status, settings) = call(&server, "PATCH", "/settings", &admin, Some(json!({"episodeLayout": "list"}))).await;
    assert_eq!((status, &settings["episodeLayout"]), (StatusCode::OK, &json!("list")), "{settings}");
    assert_eq!(style(&server, &adult).await, "list");

    let path = "/shows/7/episode-layout";
    let cards = json!({"layout": "cards"});
    assert_eq!(call(&server, "PUT", path, &admin, Some(cards)).await.0, StatusCode::NO_CONTENT);
    assert_eq!(style(&server, &adult).await, "cards");
    let (_, chosen) = call(&server, "GET", path, &admin, None).await;
    assert_eq!(chosen, json!({"own": "cards", "serverDefault": "list"}));

    // The profile's own view of the page comes before both, for that profile alone.
    let own = json!({"personal": {"view": {"episodes": "list"}}});
    let (status, saved) = call(&server, "PUT", "/screens/detail/personal?for=me", &adult, Some(own)).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{saved}");
    assert_eq!(style(&server, &adult).await, "list");
    assert_eq!(style(&server, &admin).await, "cards");

    assert_eq!(call(&server, "DELETE", path, &admin, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(style(&server, &admin).await, "list");
    let (_, chosen) = call(&server, "GET", path, &admin, None).await;
    assert_eq!(chosen, json!({"serverDefault": "list"}));
}

#[tokio::test]
async fn only_an_administrator_chooses_a_shows_layout() {
    let server = Server::start().await;
    let admin = owner(&server).await;
    let (_, adult) = account(&server, &admin, "sam", "adult").await;
    let path = "/shows/7/episode-layout";
    for (method, body) in [("GET", None), ("PUT", Some(json!({"layout": "list"}))), ("DELETE", None)] {
        assert_eq!(call(&server, method, path, &adult, body.clone()).await.0, StatusCode::FORBIDDEN, "{method}");
        assert_eq!(call(&server, method, path, "", body).await.0, StatusCode::UNAUTHORIZED, "{method}");
    }
    let change = json!({"episodeLayout": "list"});
    assert_eq!(call(&server, "PATCH", "/settings", &adult, Some(change)).await.0, StatusCode::FORBIDDEN);
    let wrong = json!({"layout": "carousel"});
    assert_eq!(call(&server, "PUT", path, &admin, Some(wrong)).await.0, StatusCode::BAD_REQUEST);
    let list = json!({"layout": "list"});
    assert_eq!(call(&server, "PUT", "/shows/x/episode-layout", &admin, Some(list)).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn player_settings_are_each_profiles_own_checked_and_reset() {
    let server = Server::start().await;
    let admin = owner(&server).await;
    let (_, adult) = account(&server, &admin, "sam", "adult").await;
    let path = "/me/player-settings";
    let usual = serde_json::to_value(witty_screens::Settings::default()).unwrap();
    assert_eq!(call(&server, "GET", path, &adult, None).await, (StatusCode::OK, usual.clone()));

    let sent = json!({"player": {"hideAfter": 6, "picture": "fill", "autoSkip": {"intro": true}},
                      "music": {"mode": "viz"}});
    assert_eq!(call(&server, "PUT", path, &adult, Some(sent)).await.0, StatusCode::NO_CONTENT);
    let (_, kept) = call(&server, "GET", path, &adult, None).await;
    assert_eq!(kept["player"]["hideAfter"], 6);
    assert_eq!(kept["player"]["picture"], "fill");
    assert_eq!(kept["player"]["autoSkip"]["intro"], true);
    assert_eq!(kept["player"]["seekBar"], true);
    assert_eq!(kept["music"]["mode"], "viz");
    assert_eq!(call(&server, "GET", path, &admin, None).await.1, usual, "another profile's are untouched");

    for wrong in [
        json!({"player": {"picture": "stretch"}}),
        json!({"player": {"hideAfter": 4}}),
        json!({"player": {"subtitleSize": 3}}),
        json!({"player": {"quality": {"home": "best"}}}),
        json!({"player": {"volume": 3}}),
        json!({"music": {"words": "sing"}}),
        json!({"games": {}}),
    ] {
        let (status, answer) = call(&server, "PUT", path, &adult, Some(wrong.clone())).await;
        assert!(status.is_client_error(), "{wrong}: {status} {answer}");
    }
    assert_eq!(call(&server, "GET", path, &adult, None).await.1, kept, "nothing refused is kept");

    assert_eq!(call(&server, "DELETE", path, &adult, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&server, "GET", path, &adult, None).await.1, usual);
}

#[tokio::test]
async fn player_settings_take_signing_in_and_a_guest_keeps_none() {
    let server = Server::start().await;
    let admin = owner(&server).await;
    let (_, guest) = account(&server, &admin, "visitor", "guest").await;
    let path = "/me/player-settings";
    let sent = json!({"music": {"karaoke": true}});
    assert_eq!(call(&server, "PUT", path, &guest, Some(sent.clone())).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&server, "DELETE", path, &guest, None).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&server, "GET", path, &guest, None).await.0, StatusCode::OK);
    assert_eq!(call(&server, "GET", path, "", None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(call(&server, "PUT", path, "", Some(sent)).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn choices_about_the_look_follow_each_profile_and_change_one_by_one() {
    let server = Server::start().await;
    let admin = owner(&server).await;
    let (_, adult) = account(&server, &admin, "alba", "adult").await;
    let (_, guest) = account(&server, &admin, "visitor", "guest").await;
    let path = "/me/preferences";
    let (status, usual) = call(&server, "GET", path, &adult, None).await;
    assert_eq!(status, StatusCode::OK, "{usual}");
    let shown = |name: &str| usual[name].clone();
    assert_eq!(
        (shown("posterTilt"), shown("legalNotes"), shown("spoilers")),
        (json!(true), json!(true), json!("shown"))
    );
    // Two devices change different things: neither undoes the other's.
    for change in [json!({"keyLegend": false}), json!({"legalNotes": false}), json!({"updateLater": "0.10.1"})] {
        let (status, now) = call(&server, "PATCH", path, &adult, Some(change)).await;
        assert_eq!(status, StatusCode::OK, "{now}");
    }
    let kept = call(&server, "GET", path, &adult, None).await.1;
    assert_eq!(
        (&kept["keyLegend"], &kept["legalNotes"], &kept["updateLater"]),
        (&json!(false), &json!(false), &json!("0.10.1"))
    );
    assert_eq!(kept["canvases"], true);
    assert_eq!(call(&server, "GET", path, &admin, None).await.1, usual, "another profile's are its own");
    for wrong in [json!({"keyLegend": "no"}), json!({"spoilers": "some"}), json!({"colour": "red"})] {
        let (status, answer) = call(&server, "PATCH", path, &adult, Some(wrong.clone())).await;
        assert!(status.is_client_error(), "{wrong}: {status} {answer}");
    }
    assert_eq!(call(&server, "GET", path, &adult, None).await.1, kept, "nothing refused is kept");
    let off = json!({"canvases": false});
    assert_eq!(call(&server, "PATCH", path, &guest, Some(off.clone())).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&server, "PATCH", path, "", Some(off)).await.0, StatusCode::UNAUTHORIZED);
}
