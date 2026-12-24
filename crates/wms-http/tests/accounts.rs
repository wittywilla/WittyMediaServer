// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Accounts, passwords, sign-ins and devices, through the same typed client the apps use.

#![allow(clippy::unwrap_used)]

mod support;

use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};

/// The code of the problem a call ended in.
fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

fn new(name: &str, password: Option<&str>, role: Role) -> NewAccount {
    NewAccount { name: name.into(), password: password.map(IntoSecret::into_secret), role, picture: None }
}

fn names(name: &str, shown: Option<&str>, show_username: Option<bool>) -> AccountInput {
    AccountInput { name: name.into(), display_name: shown.map(Into::into), picture: None, show_username }
}

async fn sign_in_with(server: &Server, name: &str, password: &str) -> Client<Wire> {
    let credentials =
        Credentials { name: name.into(), password: Some(password.into_secret()), code: None, device: "test".into() };
    server.client().with_token(server.client().create_session(&credentials).await.unwrap().token)
}

#[tokio::test]
async fn the_kinds_have_their_own_password_rules() {
    let server = Server::start().await;
    let owner = server.owner().await;

    // An adult needs a password of at least 8 characters. A kids' or guest account may have none, or 4 or more.
    assert_eq!(code(owner.create_account(&new("short", Some("1234567"), Role::Adult)).await), "invalid");
    assert_eq!(code(owner.create_account(&new("none", None, Role::Adult)).await), "invalid");
    let adult = owner.create_account(&new("long", Some("12345678"), Role::Adult)).await.unwrap();
    assert_eq!(adult.role, Role::Adult);
    let kid = owner.create_account(&new("kid", Some("1234"), Role::Kids)).await.unwrap();
    let guest = owner.create_account(&new("guest", None, Role::Guest)).await.unwrap();
    assert_eq!((kid.role, kid.has_password, guest.role, guest.has_password), (Role::Kids, true, Role::Guest, false));
    assert_eq!(code(owner.create_account(&new("pinless", Some("123"), Role::Kids)).await), "invalid");
    owner.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: None }).await.unwrap();
    assert_eq!(code(owner.create_account(&new("boss", Some("1234567"), Role::Admin)).await), "invalid");

    // The same rules when a password is changed or reset.
    // A child can't change their own password; whoever looks after them sets a new one, by the same rule.
    let reset = |password: &str| PasswordReset { password: password.into_secret() };
    assert_eq!(code(owner.reset_password(&kid.id, &reset("123")).await), "invalid");
    owner.reset_password(&kid.id, &reset("abcd")).await.unwrap();
    sign_in_with(&server, "kid", "abcd").await;
    let grown = sign_in_with(&server, "long", "12345678").await;
    let change = |new: &str| PasswordChange { current: "12345678".into_secret(), new: new.into_secret() };
    assert_eq!(code(grown.change_my_password(&change("abcdefg")).await), "invalid");
    assert_eq!(code(owner.reset_password(&adult.id, &reset("abc")).await), "invalid");
    owner.reset_password(&kid.id, &reset("wxyz")).await.unwrap();
    sign_in_with(&server, "kid", "wxyz").await;

    // Hashed, never kept as typed: the stored text is not the password.
    let stored: String = server
        .db
        .read(|c| {
            c.query_row("SELECT password_hash FROM accounts WHERE name = 'long'", [], |r| r.get(0))
                .map_err(wms_db::Error::from)
        })
        .await
        .unwrap();
    assert!(stored.starts_with("$argon2id$") && !stored.contains("12345678"), "{stored}");
}

#[tokio::test]
async fn names_are_trimmed_unique_and_short() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let long = "n".repeat(40);
    let made = owner.create_account(&new(&long, Some(PASSWORD), Role::Adult)).await.unwrap();
    assert_eq!(made.name, long);
    assert_eq!(code(owner.create_account(&new(&"m".repeat(41), Some(PASSWORD), Role::Adult)).await), "invalid");
    assert_eq!(code(owner.create_account(&new(&long.to_uppercase(), Some(PASSWORD), Role::Adult)).await), "conflict");
    assert_eq!(code(owner.create_account(&new("A\u{200b}da", Some(PASSWORD), Role::Adult)).await), "invalid");

    // The sign-in name changes to any name that's free; the display name is separate, up to 60, and empty means none.
    let other = owner.create_account(&new("other", Some(PASSWORD), Role::Adult)).await.unwrap();
    assert_eq!(code(owner.update_account(&other.id, &names(&long, None, None)).await), "conflict");
    let shown = "d".repeat(60);
    let changed = owner.update_account(&other.id, &names("renamed", Some(&shown), None)).await.unwrap();
    assert_eq!((changed.name.as_str(), changed.display_name.as_deref()), ("renamed", Some(shown.as_str())));
    assert_eq!(code(owner.update_account(&other.id, &names("renamed", Some(&"d".repeat(61)), None)).await), "invalid");
    let blank = owner.update_account(&other.id, &names("renamed", Some("  "), None)).await.unwrap();
    assert_eq!(blank.display_name, None);
    sign_in_with(&server, "RENAMED", PASSWORD).await;
}

#[tokio::test]
async fn the_corner_and_the_interface_belong_to_each_account() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let kid = owner.create_account(&new("kid", Some("1234"), Role::Kids)).await.unwrap();
    let child = sign_in_with(&server, "kid", "1234").await;
    assert!(!child.get_me().await.unwrap().show_username, "the display name is the default");

    // Anyone chooses for themselves, kids too; a manager may choose too, through the account's names.
    assert!(child.set_my_corner(&CornerChoice { show_username: true }).await.unwrap().show_username);
    assert!(child.get_me().await.unwrap().show_username);
    let kept = owner.update_account(&kid.id, &names("kid", None, None)).await.unwrap();
    assert!(kept.show_username, "left out keeps what it was");
    let off = owner.update_account(&kid.id, &names("kid", None, Some(false))).await.unwrap();
    assert!(!off.show_username);

    // The apps' interface document: any JSON object up to 16 KB, one per account. The server's own keys stay as they
    // are, whatever is written.
    let doc = |text: &str| UiDocument { document: serde_json::from_str(text).unwrap() };
    assert!(child.get_my_ui().await.unwrap().document.is_empty());
    let kept = child.set_my_ui(&doc(r#"{"theme":"dark","home":[1,2,3]}"#)).await.unwrap();
    assert_eq!(kept, doc(r#"{"theme":"dark","home":[1,2,3]}"#));
    assert_eq!(child.get_my_ui().await.unwrap(), kept);
    assert!(owner.get_my_ui().await.unwrap().document.is_empty());
    server
        .db
        .write(|tx| {
            let sql = r#"UPDATE accounts SET ui = '{"theme":"dark","sdui":{"pages":1}}' WHERE name = 'kid'"#;
            tx.execute(sql, []).map(|_| ()).map_err(wms_db::Error::from)
        })
        .await
        .unwrap();
    let after = child.set_my_ui(&doc(r#"{"theme":"light","sdui":{"pages":2},"modules":{"x":1}}"#)).await.unwrap();
    assert_eq!(after, doc(r#"{"theme":"light","sdui":{"pages":1}}"#), "its own keys are kept, and can't be set");
    let big = format!(r#"{{"x":"{}"}}"#, "x".repeat(16 * 1024));
    assert_eq!(code(child.set_my_ui(&doc(&big)).await), "invalid");
}

#[tokio::test]
async fn choices_about_playing_are_each_accounts_own_and_change_one_at_a_time() {
    let server = Server::start().await;
    let owner = server.owner().await;
    owner.create_account(&new("kid", Some("1234"), Role::Kids)).await.unwrap();
    let child = sign_in_with(&server, "kid", "1234").await;
    let first = child.get_my_preferences().await.unwrap();
    assert!(!first.auto_skip.intros && first.auto_skip.as_file_says && first.canvases && first.legal_notes);
    assert_eq!((first.content_filters.violence.action, first.content_filters.violence.from), (ContentAct::Off, 1));
    let change = |text: &str| -> PreferencesChange { serde_json::from_str(text).unwrap() };
    child.change_my_preferences(&change(r#"{"autoSkip":{"intros":true},"canvases":false}"#)).await.unwrap();
    // Another device changes something else: both stay.
    let now = child.change_my_preferences(&change(r#"{"gameTitles":"both","updateLater":"9.9.9"}"#)).await.unwrap();
    assert!(now.auto_skip.intros);
    assert!(!now.canvases && now.game_titles == GameTitleChoice::Both && now.update_later == "9.9.9");
    assert_eq!(child.get_my_preferences().await.unwrap(), now);
    assert_eq!(owner.get_my_preferences().await.unwrap(), first, "nobody else's changed");
    // The apps' own document can't undo them.
    let doc = UiDocument { document: serde_json::from_str(r#"{"preferences":{"canvases":true},"x":1}"#).unwrap() };
    child.set_my_ui(&doc).await.unwrap();
    assert_eq!(child.get_my_preferences().await.unwrap(), now);
}

#[tokio::test]
async fn content_filters_of_kids_and_guests_are_chosen_only_by_who_looks_after_them() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let adult = owner.create_account(&new("adult", Some(PASSWORD), Role::Adult)).await.unwrap();
    let kid = owner.create_account(&new("kid", Some("1234"), Role::Kids)).await.unwrap();
    let guest = owner.create_account(&new("guest", Some("abcd"), Role::Guest)).await.unwrap();
    let child = sign_in_with(&server, "kid", "1234").await;
    let visitor = sign_in_with(&server, "guest", "abcd").await;
    let grown = sign_in_with(&server, "adult", PASSWORD).await;
    let mine = |text: &str| -> PreferencesChange { serde_json::from_str(text).unwrap() };
    let theirs = |text: &str| -> ContentFiltersChange { serde_json::from_str(text).unwrap() };

    let skip = theirs(r#"{"violence":{"action":"skip","from":2}}"#);
    let set = grown.set_content_filters(&kid.id, &skip).await.unwrap();
    assert_eq!((set.violence.action, set.violence.from), (ContentAct::Skip, 2));
    assert_eq!(child.get_my_preferences().await.unwrap().content_filters, set);
    // Not the child's to undo, by any change that names them, even one that changes nothing.
    for off in [r#"{"contentFilters":{"violence":{"action":"off"}}}"#, r#"{"contentFilters":{},"canvases":false}"#] {
        assert_eq!(code(child.change_my_preferences(&mine(off)).await), "not_allowed");
        assert_eq!(code(visitor.change_my_preferences(&mine(off)).await), "not_allowed");
    }
    assert_eq!(child.get_my_preferences().await.unwrap().content_filters, set);
    assert!(child.get_my_preferences().await.unwrap().canvases, "a refused change keeps nothing of itself");
    for account in [&kid.id, &guest.id, &adult.id] {
        assert!(child.set_content_filters(account, &skip).await.is_err());
        assert!(child.get_content_filters(account).await.is_err());
        assert!(visitor.set_content_filters(account, &skip).await.is_err());
    }
    // An adult looks after kids, not guests or other adults; nobody chooses for an adult.
    assert!(grown.set_content_filters(&guest.id, &skip).await.is_err());
    assert!(owner.set_content_filters(&adult.id, &skip).await.is_err());
    owner.set_content_filters(&guest.id, &skip).await.unwrap();
    // An adult chooses their own.
    let own = grown.change_my_preferences(&mine(r#"{"contentFilters":{"sex":{"action":"mute"}}}"#)).await.unwrap();
    assert_eq!((own.content_filters.sex.action, own.content_filters.sex.from), (ContentAct::Mute, 1));
}

#[tokio::test]
async fn only_kids_and_guests_can_go_without_a_password() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let adult = owner.create_account(&new("adult", Some(PASSWORD), Role::Adult)).await.unwrap();
    let kid = owner.create_account(&new("kid", Some("1234"), Role::Kids)).await.unwrap();
    let guest = owner.create_account(&new("guest", Some("abcd"), Role::Guest)).await.unwrap();
    assert_eq!(code(owner.remove_password(&adult.id).await), "conflict");
    owner.remove_password(&kid.id).await.unwrap();
    owner.remove_password(&guest.id).await.unwrap();
    let all = owner.list_accounts().await.unwrap().accounts;
    let has = |name: &str| all.iter().find(|a| a.name == name).unwrap().has_password;
    assert_eq!((has("adult"), has("kid"), has("guest")), (true, false, false));
    // With none, a password can't be typed to get in.
    let credentials =
        Credentials { name: "kid".into(), password: Some("1234".into_secret()), code: None, device: "d".into() };
    assert_eq!(code(server.client().create_session(&credentials).await), "wrong_password");
    // A new one can be set again.
    owner.reset_password(&kid.id, &PasswordReset { password: "wxyz".into_secret() }).await.unwrap();
    sign_in_with(&server, "kid", "wxyz").await;
}

#[tokio::test]
async fn devices_are_listed_with_where_and_how_and_ended_on_purpose() {
    let server = Server::start().await;
    let owner = server.owner().await;
    owner.create_account(&new("adult", Some(PASSWORD), Role::Adult)).await.unwrap();
    let phone_token = server.token("owner").await;
    let phone = server.client().with_token(phone_token.clone());
    let adult = server.sign_in("adult").await;

    // Used from the server's own computer: where, how and when are recorded, and never the token.
    owner.get_me().await.unwrap();
    let list = owner.list_sessions().await.unwrap().sessions;
    let mine = list.iter().find(|s| s.current).unwrap();
    assert_eq!((mine.place.as_str(), mine.via.as_str(), mine.address.as_str()), ("machine", "http", "127.0.0.1"));
    assert!(!mine.plain_away && !mine.streaming);
    assert!(mine.expires_at > mine.created_at);
    assert!(!format!("{list:?}").contains(phone_token.expose()));
    // An administrator sees everyone's devices; an adult only their own.
    assert!(list.iter().any(|s| s.account_name == "adult"));
    assert!(adult.list_sessions().await.unwrap().sessions.iter().all(|s| s.account_name == "adult"));

    // Another place and another way are noted when they change.
    let from_home = server.home().with_token(server.token("owner").await);
    from_home.get_me().await.unwrap();
    let list = from_home.list_sessions().await.unwrap().sessions;
    assert_eq!(list.iter().find(|s| s.current).unwrap().place, "home");
    let proxied = server.away().with_token(server.token("owner").await);
    proxied.get_me().await.unwrap();
    let list = proxied.list_sessions().await.unwrap().sessions;
    let seen = list.iter().find(|s| s.current).unwrap();
    assert_eq!((seen.place.as_str(), seen.via.as_str(), seen.plain_away), ("internet", "proxy", false));

    // An administrator ends anyone's device; an adult can't end another account's, and it looks like it isn't there.
    let theirs = adult.list_sessions().await.unwrap().sessions.into_iter().find(|s| s.current).unwrap();
    assert_eq!(code(phone.delete_session("999999").await), "not_found");
    let ids = owner.list_sessions().await.unwrap().sessions;
    let phone_id =
        ids.iter().find(|s| s.account_name == "owner" && !s.current && s.device == "test").unwrap().id.clone();
    assert_eq!(code(adult.delete_session(&phone_id).await), "not_found");
    owner.delete_session(&theirs.id).await.unwrap();
    assert_eq!(code(adult.get_me().await), "signed_out");

    // Signing out everywhere keeps this device only.
    let ended = owner.delete_other_sessions().await.unwrap().ended;
    assert!(ended >= 3, "{ended}");
    assert_eq!(code(phone.get_me().await), "signed_out");
    assert_eq!(owner.list_sessions().await.unwrap().sessions.len(), 1);
    owner.get_me().await.unwrap();
}

#[tokio::test]
async fn a_sign_in_that_crossed_the_internet_unencrypted_ends_within_a_day() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let credentials =
        Credentials { name: "owner".into(), password: Some(PASSWORD.into_secret()), code: None, device: "away".into() };
    let signed = server.elsewhere().create_session(&credentials).await.unwrap();
    let away = server.client().with_token(signed.token);
    let list = owner.list_sessions().await.unwrap().sessions;
    let plain = list.iter().find(|s| s.device == "away").unwrap();
    assert!(plain.plain_away);
    assert_eq!((plain.place.as_str(), plain.via.as_str()), ("internet", "http"));
    let (made, ends) = (parse(&plain.created_at), parse(&plain.expires_at));
    assert!(ends - made <= 24 * 60 * 60 + 5, "{} to {}", plain.created_at, plain.expires_at);
    let mine = list.iter().find(|s| s.current).unwrap();
    assert!(parse(&mine.expires_at) - parse(&mine.created_at) > 80 * 24 * 60 * 60, "90 days at home");

    // Administrators are told, and can end them all at once.
    let report = owner.get_security().await.unwrap();
    assert_eq!(report.plain_sessions, 1);
    assert_eq!(owner.get_remote().await.unwrap().plain_sessions, 1, "the remote page says so too");
    assert_eq!(owner.end_plain_sessions().await.unwrap().ended, 1);
    assert_eq!(code(away.get_me().await), "signed_out");
    assert_eq!(owner.get_security().await.unwrap().plain_sessions, 0);
}

fn parse(text: &str) -> i64 {
    text.parse::<jiff::Timestamp>().unwrap().as_second()
}

#[tokio::test]
async fn weak_passwords_and_missing_two_factor_are_reported_to_administrators() {
    let server = Server::start().await;
    let owner = server.owner().await;
    owner.create_account(&new("easy", Some("12345678"), Role::Adult)).await.unwrap();
    owner.create_account(&new("hard", Some("a long phrase, not a guessable one"), Role::Adult)).await.unwrap();
    owner.create_account(&new("pin", Some("1234"), Role::Kids)).await.unwrap();
    owner.create_account(&new("free", None, Role::Kids)).await.unwrap();
    let adult = sign_in_with(&server, "hard", "a long phrase, not a guessable one").await;
    assert_eq!(code(adult.get_security().await), "forbidden");

    let report = owner.get_security().await.unwrap();
    let named = report.weak_accounts.iter().map(|w| (w.name.as_str(), w.admin, w.unknown)).collect::<Vec<_>>();
    assert_eq!(named, [("easy", false, false), ("pin", false, false)]);
    assert_eq!(report.admins_without_two_factor, 1);

    // Changing it to a better one takes it off the list.
    let good =
        PasswordChange { current: "12345678".into_secret(), new: "something much better than that".into_secret() };
    sign_in_with(&server, "easy", "12345678").await.change_my_password(&good).await.unwrap();
    let report = owner.get_security().await.unwrap();
    assert_eq!(report.weak_accounts.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(), ["pin"]);
}

#[tokio::test]
async fn wrong_sign_ins_and_wrong_confirmations_are_counted_apart() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let sign_in = |password: &str| Credentials {
        name: "owner".into(),
        password: Some(password.to_owned().into_secret()),
        code: None,
        device: "test".into(),
    };
    let stranger = server.away();
    let mut last = String::new();
    for _ in 0..8 {
        last = code(stranger.create_session(&sign_in("not the password")).await);
    }
    assert_eq!(last, "too_many_tries");
    // Whoever is signed in already still confirms, and changes their password.
    let confirm = |password: &str| Confirmation { password: password.to_owned().into_secret(), code: None };
    owner.confirm_me(&confirm(PASSWORD)).await.unwrap();
    let change =
        |current: &str| PasswordChange { current: current.to_owned().into_secret(), new: PASSWORD.into_secret() };
    owner.change_my_password(&change(PASSWORD)).await.unwrap();

    // Their own wrong tries make them wait, whichever way they are made.
    for _ in 0..4 {
        assert_eq!(code(owner.confirm_me(&confirm("not the password")).await), "wrong_password");
    }
    for _ in 0..4 {
        last = code(owner.change_my_password(&change("not the password")).await);
    }
    assert_eq!(last, "too_many_tries");
    assert_eq!(code(owner.confirm_me(&confirm(PASSWORD)).await), "too_many_tries");
}

#[tokio::test]
async fn administrators_see_who_is_locked_out_and_let_them_go() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let report = owner.get_security().await.unwrap();
    assert_eq!((report.lockouts.len(), report.refused_lately), (0, 0));

    let guess = Credentials {
        name: "owner".into(),
        password: Some("not the password".into_secret()),
        code: None,
        device: "test".into(),
    };
    let stranger = server.away();
    for _ in 0..5 {
        assert_ne!(code(stranger.create_session(&guess).await), "too_many_tries");
    }
    let report = owner.get_security().await.unwrap();
    assert_eq!(report.refused_lately, 5);
    let [locked] = &report.lockouts[..] else { panic!("{report:?}") };
    // Nobody named this proxy, so it is the one locked out: who it says it asks for may be made up.
    assert_eq!((locked.address.as_deref(), locked.name.as_deref(), locked.tries), (Some("127.0.0.1"), None, 5));
    assert!(parse(&locked.until) >= jiff::Timestamp::now().as_second() - 1, "{locked:?}");

    owner.clear_remote_lockouts().await.unwrap();
    let report = owner.get_security().await.unwrap();
    assert_eq!((report.lockouts.len(), report.refused_lately), (0, 5), "what happened stays known");
}

#[tokio::test]
async fn a_player_gets_a_token_that_only_reads_what_it_names() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let open = |path: String| {
        let server = &server;
        async move { server.raw("GET", &path, None, None).await.0.as_u16() }
    };
    // A route that reads files, which the token may open: signed out without one, in with a sign-in's own token.
    let path = "/api/v2/logs/files/a.log";
    assert_eq!(open(path.into()).await, 401);
    let own = server.token("owner").await;
    assert_ne!(open(format!("{path}?token={}", own.expose())).await, 401, "a media address may carry the token");
    assert_eq!(open(format!("/api/v2/me?token={}", own.expose())).await, 401, "nothing else may");

    // A stream token names its scope and nothing else, and goes with the sign-in it came from.
    assert_eq!(code(owner.create_stream_token(&StreamTokenRequest { scope: "/me".into() }).await), "invalid");
    assert_eq!(code(owner.create_stream_token(&StreamTokenRequest { scope: "/items/../me".into() }).await), "invalid");
    let made = owner.create_stream_token(&StreamTokenRequest { scope: "/logs/files/a.log".into() }).await.unwrap();
    let token = made.token.expose().to_owned();
    assert!(token.starts_with("st1.") && !token.contains(own.expose()));
    assert!(parse(&made.expires_at) > 5 * 60 * 60 + jiff::Timestamp::now().as_second(), "about six hours");
    assert_ne!(open(format!("{path}?token={token}")).await, 401);
    assert_eq!(open(format!("/api/v2/logs/files/b.log?token={token}")).await, 401, "another file");
    let mangled = format!("{}x", token);
    assert_eq!(open(format!("{path}?token={mangled}")).await, 401, "a changed token");
    owner.delete_other_sessions().await.unwrap();
    assert_ne!(open(format!("{path}?token={token}")).await, 401, "this sign-in is still here");
    let ended = server.token("owner").await;
    let other = server.client().with_token(ended);
    let from_other =
        other.create_stream_token(&StreamTokenRequest { scope: "/logs/files/a.log".into() }).await.unwrap();
    owner.delete_other_sessions().await.unwrap();
    assert_eq!(open(format!("{path}?token={}", from_other.token.expose())).await, 401, "its sign-in ended");
}

#[tokio::test]
async fn a_sign_in_that_ran_out_is_refused() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let credentials =
        Credentials { name: "owner".into(), password: Some(PASSWORD.into_secret()), code: None, device: "old".into() };
    let old = server.client().with_token(server.client().create_session(&credentials).await.unwrap().token);
    old.get_me().await.unwrap();
    server
        .db
        .write(|tx| {
            tx.execute("UPDATE sessions SET expires_at = 1 WHERE device = 'old'", [])
                .map(|_| ())
                .map_err(wms_db::Error::from)
        })
        .await
        .unwrap();
    assert_eq!(code(old.get_me().await), "signed_out");
    assert!(owner.list_sessions().await.unwrap().sessions.iter().all(|s| s.device != "old"));
}

#[tokio::test]
async fn a_private_connection_device_is_remembered_up_to_four_and_ends_its_sign_ins() {
    let server = Server::start().await;
    server.owner().await;
    let token = server.token("owner").await;
    let client = server.client().with_token(token.clone());
    let viewer = server.core.viewer(token.expose()).await.unwrap().unwrap();
    for device in ["one", "two", "three", "four", "five"] {
        server.core.mark_p2p_device(viewer.session, device).await.unwrap();
    }
    server.core.mark_p2p_device(viewer.session, "with,comma").await.unwrap();
    // The oldest was forgotten to make room, so ending it ends nothing.
    assert_eq!(server.core.end_p2p_device("one").await.unwrap(), 0);
    client.get_me().await.unwrap();
    assert_eq!(server.core.end_p2p_device("three").await.unwrap(), 1);
    assert_eq!(code(client.get_me().await), "signed_out");
}

#[tokio::test]
async fn use_is_noted_at_most_once_a_minute_and_streaming_is_held_for_thirty_seconds() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let token = server.token("owner").await;
    let viewer = server.core.viewer(token.expose()).await.unwrap().unwrap();
    let id = viewer.session;
    let origin = |address: &str| wms_core::Origin {
        address: address.parse().unwrap(),
        here: false,
        home: true,
        secure: false,
        proxied: false,
    };
    let stored = || async {
        let read = move |c: &wms_db::rusqlite::Connection| {
            c.query_row("SELECT last_seen_at, address FROM sessions WHERE id = ?1", [id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(wms_db::Error::from)
        };
        server.db.read(read).await.unwrap()
    };
    let listed = || async {
        let sessions = owner.list_sessions().await.unwrap().sessions;
        sessions.into_iter().find(|s| s.id == id.to_string()).unwrap()
    };

    server.core.touch(id, &origin("192.168.1.9"), true).await.unwrap();
    let (first, address) = stored().await;
    assert_eq!(address, "192.168.1.9");
    assert!(listed().await.streaming);

    // The same place again, soon: not written again, though the list is up to date.
    tokio::time::sleep(std::time::Duration::from_millis(2100)).await;
    server.core.touch(id, &origin("192.168.1.9"), false).await.unwrap();
    assert_eq!(stored().await.0, first, "within a minute, the same place");
    assert!(parse(&listed().await.last_seen_at) > first);
    // Another address is written at once.
    server.core.touch(id, &origin("192.168.1.10"), false).await.unwrap();
    let (second, address) = stored().await;
    assert_eq!(address, "192.168.1.10");
    assert!(second > first);

    // It stops counting as streaming 30 seconds after the last request for video or sound.
    tokio::time::sleep(std::time::Duration::from_secs(31)).await;
    assert!(!listed().await.streaming);
}

#[tokio::test]
async fn kids_change_their_own_look_only_when_their_limits_allow_it() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let kid = owner.create_account(&new("kid", Some("1234"), Role::Kids)).await.unwrap();
    let child = sign_in_with(&server, "kid", "1234").await;
    // By default a child can't change their own names; their parent can.
    assert_eq!(code(child.update_account(&kid.id, &names("kid", Some("Kiddo"), None)).await), "not_allowed");
    let other = owner.create_account(&new("other", Some("5678"), Role::Kids)).await.unwrap();
    assert_eq!(code(child.update_account(&other.id, &names("other", Some("X"), None)).await), "not_found");
    let mut limits = owner.get_limits(&kid.id).await.unwrap();
    limits.off.as_mut().unwrap().retain(|f| *f != LimitFeature::EditProfile);
    owner.set_limits(&kid.id, &limits).await.unwrap();
    // With that allowed, the display name and picture are theirs to change, and the sign-in name still isn't.
    let changed = child.update_account(&kid.id, &names("kid", Some("Kiddo"), None)).await.unwrap();
    assert_eq!(changed.display_name.as_deref(), Some("Kiddo"));
    assert_eq!(code(child.update_account(&kid.id, &names("renamed", Some("Kiddo"), None)).await), "not_allowed");
}
