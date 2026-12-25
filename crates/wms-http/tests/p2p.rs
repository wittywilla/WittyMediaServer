// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Private connections away from home, through the same typed client the apps use. The helper is a fake that records
//! what it is told, so nothing here opens a port, reaches the internet or runs another program.

#![allow(clippy::unwrap_used)]

mod support;

use http::StatusCode;
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};
use wms_p2p::{
    DEVICE_HEADER, SECRET_HEADER, Seed,
    control::{EnrolAnswer, EnrolEvent, Event},
};

/// The code of the problem a call ended in.
fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

fn none() -> P2pSettingsChange {
    P2pSettingsChange {
        enabled: None,
        port: None,
        layers: None,
        devices_only: None,
        relay_kbps: None,
        invite_files: None,
        invite_asks: None,
        relay_on: None,
        static_relays: None,
        public_relay: None,
        share_kbps: None,
        share_max_height: None,

        accept: None,
    }
}

fn on() -> P2pSettingsChange {
    P2pSettingsChange { enabled: Some(true), accept: Some(true), ..none() }
}

fn query() -> GetP2pQuery {
    GetP2pQuery { device: None }
}

fn devices(all: bool) -> ListP2pDevicesQuery {
    ListP2pDevicesQuery { all: Some(all) }
}

fn mine() -> P2pInviteRequest {
    P2pInviteRequest { user_id: None, password: None, two_factor_code: None }
}

fn new_device(id: &str, name: &str) -> P2pDeviceNew {
    P2pDeviceNew { id: id.into(), name: Some(name.into()), platform: Some("desktop".into()) }
}

fn key() -> String {
    Seed::generate().unwrap().id()
}

async fn account(owner: &Client<Wire>, name: &str, role: Role) -> Account {
    if role == Role::Admin {
        owner.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: None }).await.unwrap();
    }
    let password = (role != Role::Kids).then(|| PASSWORD.into_secret());
    owner.create_account(&NewAccount { name: name.into(), password, role, picture: None }).await.unwrap()
}

/// A server with private connections on, and its owner.
async fn running() -> (Server, Client<Wire>) {
    let server = Server::start_p2p().await;
    let owner = server.owner().await;
    let view = owner.update_p2p_settings(&on()).await.unwrap();
    assert!(view.running);
    (server, owner)
}

#[tokio::test]
async fn without_the_service_every_operation_says_so() {
    let server = Server::start_bare().await;
    let owner = server.owner().await;
    assert_eq!(code(owner.get_p2p(&query()).await), "unavailable");
    assert_eq!(code(owner.get_p2p_settings().await), "unavailable");
    assert_eq!(code(owner.list_p2p_devices(&devices(false)).await), "unavailable");
    assert_eq!(code(owner.create_p2p_invite(&mine()).await), "unavailable");
}

#[tokio::test]
async fn while_it_is_off_nothing_runs_and_the_answers_say_so() {
    let server = Server::start_p2p().await;
    let owner = server.owner().await;
    let info = owner.get_p2p(&query()).await.unwrap();
    assert!(!info.enabled && info.server_id.is_none() && info.addrs.is_none());
    let settings = owner.get_p2p_settings().await.unwrap();
    assert!(!settings.running && !settings.settings.enabled && settings.settings.devices_only);
    // The page lists who would be contacted before the owner accepts it, so it is there while off.
    assert!(settings.server_id.is_none() && !settings.third_parties.is_empty());
    let status = owner.get_p2p_status().await.unwrap();
    assert!(!status.running && status.node.is_none() && status.verdict.is_none());
    assert!(!status.steps.is_empty());
    assert!(!owner.check_p2p().await.unwrap().checks.is_empty());
    assert!(owner.list_p2p_devices(&devices(false)).await.unwrap().devices.is_empty());
    let attempts = owner.list_p2p_attempts(&ListP2pAttemptsQuery { device: None }).await.unwrap();
    assert!(attempts.attempts.is_empty() && !attempts.steps.is_empty());
    assert_eq!(code(owner.create_p2p_invite(&mine()).await), "p2p_off");
    let join = P2pJoinRequest { code: "K7QM-2XHD".into(), user_id: None, password: None, two_factor_code: None };
    assert_eq!(code(owner.join_p2p(&join).await), "p2p_off");
    // Nothing started, and nothing was said to a helper.
    assert!(server.helper.as_ref().unwrap().seen().is_empty());
}

#[tokio::test]
async fn the_owner_turns_it_on_after_reading_who_is_contacted() {
    let server = Server::start_p2p().await;
    let owner = server.owner().await;
    let refused = P2pSettingsChange { enabled: Some(true), ..none() };
    assert_eq!(code(owner.update_p2p_settings(&refused).await), "accept_needed");
    assert!(!owner.get_p2p_settings().await.unwrap().running);
    let view = owner.update_p2p_settings(&on()).await.unwrap();
    assert!(view.running && view.settings.enabled && view.error.is_none());
    assert!(view.server_id.as_deref().is_some_and(|id| id.starts_with("12D3KooW") && id.len() == 52));
    assert!(view.settings.port >= 1024, "a port was chosen: {}", view.settings.port);
    assert!(!view.third_parties.is_empty());
    let helper = server.helper.as_ref().unwrap();
    assert_eq!(helper.starts(), 1);
    assert_eq!(helper.secrets()[0].len(), 43);
    let told = helper.last_settings().unwrap();
    assert_eq!(told.id, view.server_id.unwrap());
    let info = owner.get_p2p(&query()).await.unwrap();
    assert!(info.enabled && info.devices_only == Some(true) && info.layers.is_some());
    // Turning it off stops the helper and forgets the address.
    let off = owner.update_p2p_settings(&P2pSettingsChange { enabled: Some(false), ..none() }).await.unwrap();
    assert!(!off.running && off.server_id.is_none());
    assert!(!helper.running());
    assert!(!owner.get_p2p(&query()).await.unwrap().enabled);
}

#[tokio::test]
async fn settings_keep_their_limits() {
    let (_server, owner) = running().await;
    let low = P2pSettingsChange { port: Some(80), ..none() };
    assert_eq!(code(owner.update_p2p_settings(&low).await), "invalid");
    let slow = P2pSettingsChange { relay_kbps: Some(100), ..none() };
    assert_eq!(code(owner.update_p2p_settings(&slow).await), "invalid");
    let tall = P2pSettingsChange { share_max_height: Some(5000), ..none() };
    assert_eq!(code(owner.update_p2p_settings(&tall).await), "invalid");
    let nonsense = P2pSettingsChange { static_relays: Some(vec!["not an address".into()]), ..none() };
    assert_eq!(code(owner.update_p2p_settings(&nonsense).await), "invalid");
    let change = P2pSettingsChange { relay_kbps: Some(2000), share_kbps: Some(0), ..none() };
    let view = owner.update_p2p_settings(&change).await.unwrap();
    assert_eq!((view.settings.relay_kbps, view.settings.share_kbps), (2000, 0));
}

#[tokio::test]
async fn a_relay_is_added_by_its_code_which_stays_in_the_server() {
    use wms_p2p::control::{Event, OwnRelayState, State};
    let (server, owner) = running().await;
    let places = vec![wittyrelay_code::Place::read("203.0.113.7").unwrap()];
    let relay = wittyrelay_code::RelayCode { relay: [5; 32], key: [9; 16], port: 443, places };
    let new = |code: String| P2pRelayNew { code: code.into_secret(), accept: None };
    assert_eq!(code(owner.add_p2p_relay(&new("wittyrelay:nonsense".into())).await), "invalid");
    let feed = async {
        while server.helper.as_ref().unwrap().last_settings().is_none_or(|s| s.own_relays.is_empty()) {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let own_relays = vec![OwnRelayState { id: relay.id(), state: "ok".into(), error: String::new(), public: None }];
        server.p2p.as_ref().unwrap().event(Event::State(Box::new(State { own_relays, ..State::default() }))).await;
    };
    let ask = new(relay.text());
    let (added, ()) = tokio::join!(owner.add_p2p_relay(&ask), feed);
    let added = added.unwrap();
    assert_eq!((added.state, added.places[0].as_str(), added.port), (P2pRelayState::Ok, "203.0.113.7", 443));
    let listed = serde_json::to_string(&owner.list_p2p_relays().await.unwrap()).unwrap();
    assert!(listed.contains(&relay.id()) && !listed.contains("wittyrelay:"), "{listed}");
    owner.remove_p2p_relay(&relay.id()).await.unwrap();
    assert!(owner.list_p2p_relays().await.unwrap().relays.is_empty());
    assert_eq!(code(owner.remove_p2p_relay(&relay.id()).await), "not_found");
}

#[tokio::test]
async fn only_administrators_reach_the_owners_pages() {
    let (server, owner) = running().await;
    account(&owner, "ada", Role::Adult).await;
    let server_ada = server.sign_in("ada").await;
    assert_eq!(code(server_ada.get_p2p_settings().await), "forbidden");
    assert_eq!(code(server_ada.update_p2p_settings(&none()).await), "forbidden");
    assert_eq!(code(server_ada.get_p2p_status().await), "forbidden");
    assert_eq!(code(server_ada.check_p2p().await), "forbidden");
    assert_eq!(code(server_ada.test_p2p().await), "forbidden");
    let confirmation = Confirmation { password: PASSWORD.into_secret(), code: None };
    assert_eq!(code(server_ada.rotate_p2p(&confirmation).await), "forbidden");
    assert_eq!(code(server_ada.list_p2p_attempts(&ListP2pAttemptsQuery { device: None }).await), "forbidden");
    let relay = P2pRelayNew { code: "wittyrelay:x".into_secret(), accept: None };
    assert_eq!(code(server_ada.add_p2p_relay(&relay).await), "forbidden");
    assert_eq!(code(server_ada.list_p2p_relays().await), "forbidden");
    assert_eq!(code(server_ada.list_p2p_devices(&devices(true)).await), "forbidden");
    // What anyone signed in may ask.
    assert!(server_ada.get_p2p(&query()).await.unwrap().enabled);
    assert!(server_ada.list_p2p_devices(&devices(false)).await.unwrap().devices.is_empty());
    // And nobody who isn't signed in.
    let out = server.client();
    assert_eq!(code(out.get_p2p(&query()).await), "signed_out");
    assert_eq!(code(out.get_p2p_settings().await), "signed_out");
    assert_eq!(code(out.create_p2p_invite(&mine()).await), "signed_out");
}

/// Feeds the service what the helper would answer to the first command `pick` likes, once the request has reached it.
async fn answer_when<T>(
    server: &Server,
    pick: impl Fn(&wms_p2p::control::Command) -> Option<T>,
    answer: impl FnOnce(T) -> wms_p2p::control::Event,
) {
    let helper = server.helper.as_ref().unwrap();
    for _ in 0..1000 {
        if let Some(found) = helper.commands().iter().find_map(&pick) {
            server.p2p.as_ref().unwrap().event(answer(found)).await;
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    panic!("the request never reached the helper");
}

#[tokio::test]
async fn the_connection_test_needs_an_administrator_and_peer_to_peer_on() {
    let server = Server::start_p2p().await;
    let owner = server.owner().await;
    account(&owner, "ada", Role::Adult).await;
    let ada = server.sign_in("ada").await;
    assert_eq!(code(ada.test_p2p().await), "forbidden");
    assert_eq!(code(owner.test_p2p().await), "p2p_off");
    assert!(server.helper.as_ref().unwrap().seen().is_empty());
}

#[tokio::test]
async fn the_connection_test_gives_the_helpers_steps() {
    use wms_p2p::control::{Command, Event, TestStep, Tested};
    let (server, owner) = running().await;
    let steps = vec![
        TestStep { name: "Finding this server".into(), state: "ok".into(), detail: "Found.".into() },
        TestStep { name: "Opening a stream".into(), state: "fail".into(), detail: "No answer.".into() },
        TestStep { name: "Speed".into(), state: "warn".into(), detail: "Slow.".into() },
    ];
    let feed = answer_when(
        &server,
        |c| if let Command::Test(ask) = c { Some(ask.reference) } else { None },
        |reference| Event::Tested(Tested { reference, steps }),
    );
    let (result, ()) = tokio::join!(owner.test_p2p(), feed);
    let result = result.unwrap();
    assert_eq!(result.failed, 1);
    assert_eq!(result.steps.len(), 3);
    assert_eq!(
        result.steps.iter().map(|s| s.state).collect::<Vec<_>>(),
        [P2pTestState::Ok, P2pTestState::Fail, P2pTestState::Warn]
    );
    assert_eq!(result.steps[1].name, "Opening a stream");
    assert!(result.verdict.is_some());
}

#[tokio::test]
async fn devices_are_listed_added_and_removed_by_whose_they_are() {
    let (server, owner) = running().await;
    account(&owner, "ada", Role::Adult).await;
    let ada = server.sign_in("ada").await;
    let (mine, theirs) = (key(), key());
    let added = owner.add_p2p_device(&new_device(&mine, "Laptop")).await.unwrap();
    assert!(added.mine && added.pending && !added.connected && added.id == mine && added.name == "Laptop");
    assert!(added.last_seen.is_none() && added.account.is_none());
    // The same key for someone else is refused, and a made-up one isn't a key.
    assert_eq!(code(ada.add_p2p_device(&new_device(&mine, "Copy")).await), "conflict");
    assert_eq!(code(ada.add_p2p_device(&new_device("nonsense", "Bad")).await), "invalid");
    ada.add_p2p_device(&new_device(&theirs, "Tablet")).await.unwrap();
    assert_eq!(owner.list_p2p_devices(&devices(false)).await.unwrap().devices.len(), 1);
    assert_eq!(ada.list_p2p_devices(&devices(false)).await.unwrap().devices[0].id, theirs);
    let all = owner.list_p2p_devices(&devices(true)).await.unwrap().devices;
    assert_eq!(all.len(), 2);
    assert!(all.iter().any(|d| d.id == theirs && !d.mine && d.account.as_deref() == Some("ada")));
    // The helper is told the list.
    assert_eq!(server.helper.as_ref().unwrap().last_settings().unwrap().devices.len(), 2);
    // A device is on the list for whoever it was added for.
    let asked = owner.get_p2p(&GetP2pQuery { device: Some(mine.clone()) }).await.unwrap();
    assert_eq!(asked.enrolled, Some(true));
    assert_eq!(owner.get_p2p(&GetP2pQuery { device: Some(theirs.clone()) }).await.unwrap().enrolled, Some(false));
    // Someone else's looks like none; an administrator may take any off.
    assert_eq!(code(ada.remove_p2p_device(&mine, &RemoveP2pDeviceQuery::default()).await), "not_found");
    assert_eq!(code(owner.remove_p2p_device("nonsense", &RemoveP2pDeviceQuery::default()).await), "not_found");
    ada.remove_p2p_device(&theirs, &RemoveP2pDeviceQuery::default()).await.unwrap();
    owner.remove_p2p_device(&mine, &RemoveP2pDeviceQuery::default()).await.unwrap();
    assert!(owner.list_p2p_devices(&devices(true)).await.unwrap().devices.is_empty());
    assert!(server.helper.as_ref().unwrap().last_settings().unwrap().devices.is_empty());
}

#[tokio::test]
async fn a_profile_that_stays_at_home_cannot_add_a_device() {
    let (server, owner) = running().await;
    let kid = account(&owner, "kid", Role::Kids).await;
    let limits = Limits { off: Some(vec![LimitFeature::Away]), ..Limits::default() };
    owner.set_limits(&kid.id, &limits).await.unwrap();
    let tapped = Credentials { name: "kid".into(), password: None, code: None, device: "test".into() };
    let kid = server.client().with_token(server.client().create_session(&tapped).await.unwrap().token);
    assert_eq!(code(kid.add_p2p_device(&new_device(&key(), "TV")).await), "feature_off");
}

#[tokio::test]
async fn deleting_an_account_takes_its_devices_off_the_list() {
    let (server, owner) = running().await;
    let ada = account(&owner, "ada", Role::Adult).await;
    let client = server.sign_in("ada").await;
    client.add_p2p_device(&new_device(&key(), "Phone")).await.unwrap();
    assert_eq!(owner.list_p2p_devices(&devices(true)).await.unwrap().devices.len(), 1);
    owner.delete_account(&ada.id).await.unwrap();
    assert!(owner.list_p2p_devices(&devices(true)).await.unwrap().devices.is_empty());
    assert!(server.helper.as_ref().unwrap().last_settings().unwrap().devices.is_empty());
}

#[tokio::test]
async fn an_invite_is_for_your_own_profile_or_one_you_look_after() {
    let (server, owner) = running().await;
    let ada = account(&owner, "ada", Role::Adult).await;
    let kid = account(&owner, "kid", Role::Kids).await;
    let me = owner.get_me().await.unwrap();
    // An administrator's own profile takes the password again.
    assert_eq!(code(owner.create_p2p_invite(&mine()).await), "confirm_needed");
    let wrong = P2pInviteRequest { password: Some("not the password".into_secret()), ..mine() };
    assert_eq!(code(owner.create_p2p_invite(&wrong).await), "wrong_password");
    let right = P2pInviteRequest { password: Some(PASSWORD.into_secret()), ..mine() };
    let invite = owner.create_p2p_invite(&right).await.unwrap();
    assert_eq!(invite.user.id, me.id);
    assert!(invite.link.starts_with("wittymedia://p2p/12D3KooW"), "{}", invite.link);
    assert!(invite.link.contains("?s="));
    assert!(invite.expires_in_sec > 800 && invite.expires_in_sec <= 900);
    assert_eq!(invite.id_ending.len(), 8);
    assert!(owner.get_p2p_settings().await.unwrap().server_id.unwrap().ends_with(&invite.id_ending));
    // The helper knows the invite's key, never its secret.
    let told = server.helper.as_ref().unwrap().last_settings().unwrap();
    assert_eq!(told.enrol_ids.len(), 1);
    let secret = invite.link.split("?s=").nth(1).unwrap().split('&').next().unwrap();
    assert!(!serde_json::to_string(&told.enrol_ids).unwrap().contains(secret));
    // A kids' profile, without a password.
    let for_kid = P2pInviteRequest { user_id: Some(kid.id.clone()), ..mine() };
    assert_eq!(owner.create_p2p_invite(&for_kid).await.unwrap().user.id, kid.id);
    // Another adult's profile, or one that isn't there, isn't theirs to give away.
    let for_ada = P2pInviteRequest { user_id: Some(ada.id.clone()), ..mine() };
    assert_eq!(code(owner.create_p2p_invite(&for_ada).await), "forbidden");
    let nobody = P2pInviteRequest { user_id: Some("999".into()), ..mine() };
    assert_eq!(code(owner.create_p2p_invite(&nobody).await), "not_found");
    // An adult makes one for their own profile with no password, and cannot for another adult.
    let adult = server.sign_in("ada").await;
    assert_eq!(adult.create_p2p_invite(&mine()).await.unwrap().user.id, ada.id);
    let for_owner = P2pInviteRequest { user_id: Some(me.id.clone()), ..mine() };
    assert_eq!(code(adult.create_p2p_invite(&for_owner).await), "not_found");
    // A kids' profile can't invite at all.
    let tapped = Credentials { name: "kid".into(), password: None, code: None, device: "test".into() };
    let kids = server.client().with_token(server.client().create_session(&tapped).await.unwrap().token);
    assert!(kids.create_p2p_invite(&mine()).await.is_err());
}

/// Shows the server an invite as the helper does, and gives its answer.
async fn show(server: &Server, invite: &P2pInvite, device: &str) -> EnrolAnswer {
    let secret = invite.link.split("?s=").nth(1).unwrap().split('&').next().unwrap();
    let shown = EnrolEvent {
        reference: 7,
        kind: "invite".into(),
        id: device.into(),
        secret: secret.into(),
        name: "Phone".into(),
        platform: "android".into(),
        ..EnrolEvent::default()
    };
    server.p2p.as_ref().unwrap().event(Event::Enrol(shown)).await;
    server.helper.as_ref().unwrap().answers().pop().unwrap()
}

#[tokio::test]
async fn an_invited_device_is_signed_in_as_the_profile_it_was_for() {
    let (server, owner) = running().await;
    let kid = account(&owner, "kid", Role::Kids).await;
    let for_kid = P2pInviteRequest { user_id: Some(kid.id.clone()), ..mine() };
    let invite = owner.create_p2p_invite(&for_kid).await.unwrap();
    let phone = key();
    let answer = show(&server, &invite, &phone).await;
    assert!(answer.ok && !answer.code.is_empty(), "{}", answer.error);
    let secret = server.helper.as_ref().unwrap().secrets().pop().unwrap();
    let redeem = async |code: &str, from: &str| {
        let body = InviteCode { code: code.into(), device: "Phone".into(), platform: "android".into() };
        let headers = [(DEVICE_HEADER, from), (SECRET_HEADER, secret.as_str())];
        let headers = if from.is_empty() { &headers[..0] } else { &headers[..] };
        let body = serde_json::to_string(&body).unwrap();
        let (status, _, answer) = server.send_json("POST", "/api/v2/pairings/redeem", headers, &body).await;
        (status, answer)
    };
    // The code is for that phone alone: not for another device on the list, nor for one that came another way.
    let tablet = key();
    owner.add_p2p_device(&new_device(&tablet, "Tablet")).await.unwrap();
    assert_eq!(redeem(&answer.code, &tablet).await.0, StatusCode::NOT_FOUND);
    assert_eq!(redeem(&answer.code, "").await.0, StatusCode::NOT_FOUND);
    let (status, body) = redeem(&answer.code, &phone).await;
    assert!(status.is_success(), "{body}");
    let signed_in: SignedIn = serde_json::from_str(&body).unwrap();
    assert_eq!(signed_in.account.id, kid.id);
    server.client().with_token(signed_in.token).get_me().await.unwrap();
    assert_eq!(redeem(&answer.code, &phone).await.0, StatusCode::NOT_FOUND, "once only");

    // The same device may ask again, as its first answer may have been lost. Another gets neither place nor code.
    let again = show(&server, &invite, &phone).await;
    assert!(again.ok && again.code != answer.code);
    let stranger = show(&server, &invite, &key()).await;
    assert!(!stranger.ok && stranger.code.is_empty());

    // Taken off the list, the phone can't come back with the invite that put it there.
    owner.remove_p2p_device(&phone, &RemoveP2pDeviceQuery::default()).await.unwrap();
    assert!(!show(&server, &invite, &phone).await.ok);

    // A code that wasn't used goes with the account.
    let again = show(&server, &owner.create_p2p_invite(&for_kid).await.unwrap(), &phone).await;
    assert!(again.ok);
    owner.delete_account(&kid.id).await.unwrap();
    assert!(!redeem(&again.code, &phone).await.0.is_success());
}

#[tokio::test]
async fn a_file_is_made_listed_and_taken_back() {
    let (server, owner) = running().await;
    let kid = account(&owner, "kid", Role::Kids).await;
    account(&owner, "ada", Role::Adult).await;
    let for_kid =
        P2pInvitationFileNew { user_id: Some(kid.id.clone()), name: Some("Cabin".into()), ..Default::default() };
    let made = owner.create_p2p_invitation_file(&for_kid).await.unwrap();
    assert!(made.file_name.ends_with(".wittyrelay") && made.file_password.is_some());
    // For themselves, an administrator types their password again.
    assert_eq!(code(owner.create_p2p_invitation_file(&P2pInvitationFileNew::default()).await), "confirm_needed");
    let list = owner.list_p2p_invitations().await.unwrap().invitations;
    assert_eq!((list.len(), list[0].name.as_str(), list[0].user.as_str()), (1, "Cabin", "kid"));
    assert_eq!((list[0].way, list[0].state, list[0].asks), (P2pWay::File, P2pInvitationState::Open, true));
    let ada = server.sign_in("ada").await;
    assert!(ada.list_p2p_invitations().await.unwrap().invitations.is_empty());
    let all = EndP2pInvitationQuery { devices: Some(true) };
    assert_eq!(code(ada.end_p2p_invitation(&made.id, &all).await), "not_found");
    owner.end_p2p_invitation(&made.id, &all).await.unwrap();
    assert!(owner.list_p2p_invitations().await.unwrap().invitations.is_empty());
}

#[tokio::test]
async fn invites_and_codes_are_limited() {
    let (_server, owner) = running().await;
    let kid = account(&owner, "kid", Role::Kids).await;
    let for_kid = P2pInviteRequest { user_id: Some(kid.id), ..mine() };
    for _ in 0..10 {
        owner.create_p2p_invite(&for_kid).await.unwrap();
    }
    assert_eq!(code(owner.create_p2p_invite(&for_kid).await), "too_many_tries");
}

#[tokio::test]
async fn a_code_typed_in_waits_for_its_device() {
    let (_server, owner) = running().await;
    let kid = account(&owner, "kid", Role::Kids).await;
    let join = |text: &str| P2pJoinRequest {
        code: text.into(),
        user_id: Some(kid.id.clone()),
        password: None,
        two_factor_code: None,
    };
    let joined = owner.join_p2p(&join("k7qm 2xhd")).await.unwrap();
    assert_eq!(joined.user.id, kid.id);
    assert!(joined.expires_in_sec > 800 && joined.expires_in_sec <= 900);
    assert_eq!(code(owner.join_p2p(&join("not a code!")).await), "invalid");
    // Without the address book, a device that knows only a code can't find the server.
    let layers = P2pLayers { dht: false, relay: true, hole_punch: true, port_map: true, ipv6: true };
    owner.update_p2p_settings(&P2pSettingsChange { layers: Some(layers), ..none() }).await.unwrap();
    assert_eq!(code(owner.join_p2p(&join("PQ4R 8TVW")).await), "conflict");
}

#[tokio::test]
async fn a_new_key_ends_every_invite_and_changes_the_id() {
    let (server, owner) = running().await;
    let before = owner.get_p2p_settings().await.unwrap().server_id.unwrap();
    let kid = account(&owner, "kid", Role::Kids).await;
    owner.create_p2p_invite(&P2pInviteRequest { user_id: Some(kid.id), ..mine() }).await.unwrap();
    let wrong = Confirmation { password: "nope".into_secret(), code: None };
    assert_eq!(code(owner.rotate_p2p(&wrong).await), "wrong_password");
    let view = owner.rotate_p2p(&Confirmation { password: PASSWORD.into_secret(), code: None }).await.unwrap();
    let after = view.server_id.unwrap();
    assert!(view.running && after != before && after.starts_with("12D3KooW"));
    let told = server.helper.as_ref().unwrap().last_settings().unwrap();
    assert_eq!((told.id, told.enrol_ids.len()), (after, 0));
}

#[tokio::test]
async fn what_the_helper_reports_is_shown_to_the_owner() {
    let (server, owner) = running().await;
    let service = server.p2p.as_ref().unwrap();
    let id = key();
    owner.add_p2p_device(&new_device(&id, "TV")).await.unwrap();
    let state = wms_p2p::control::State {
        reachability: "public".into(),
        dht_peers: 9,
        devices: vec![wms_p2p::control::Connected { id: id.clone(), path: "direct".into(), limited: false }],
        ..wms_p2p::control::State::default()
    };
    service.event(wms_p2p::control::Event::State(Box::new(state))).await;
    service
        .event(wms_p2p::control::Event::Attempt(wms_p2p::control::Attempt {
            device: id.clone(),
            kind: "connect".into(),
            ok: false,
            step: "dial".into(),
            code: "timeout".into(),
            reason: "no answer".into(),
            ..wms_p2p::control::Attempt::default()
        }))
        .await;
    let status = owner.get_p2p_status().await.unwrap();
    let node = status.node.unwrap();
    assert!(status.running && node.reachability == "public" && node.dht_peers == 9 && node.connected == 1);
    let attempts = owner.list_p2p_attempts(&ListP2pAttemptsQuery { device: Some(id.clone()) }).await.unwrap();
    assert_eq!(attempts.attempts.len(), 1);
    let one = &attempts.attempts[0];
    assert!(!one.ok && one.listed && one.name.as_deref() == Some("TV") && one.short == id[id.len() - 8..]);
    assert_eq!(one.step.as_deref(), Some("dial"));
    assert!(one.title.is_some());
    let other = owner.list_p2p_attempts(&ListP2pAttemptsQuery { device: Some(key()) }).await.unwrap();
    assert!(other.attempts.is_empty());
    // Removing the device forgets its tries.
    owner.remove_p2p_device(&id, &RemoveP2pDeviceQuery::default()).await.unwrap();
    assert!(owner.list_p2p_attempts(&ListP2pAttemptsQuery { device: None }).await.unwrap().attempts.is_empty());
}

#[tokio::test]
async fn a_request_that_names_a_device_has_to_come_from_the_helper() {
    let (server, owner) = running().await;
    let id = key();
    owner.add_p2p_device(&new_device(&id, "Laptop")).await.unwrap();
    let secret = server.helper.as_ref().unwrap().secrets().pop().unwrap();
    let health = "/api/v2/health";
    let (status, _, body) = server.send("GET", health, &[]).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // The key alone, a wrong secret, and another device's key with the right secret.
    let (status, _, body) = server.send("GET", health, &[(DEVICE_HEADER, &id)]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body.contains("not_the_helper"), "{body}");
    let wrong = "x".repeat(secret.len());
    let (status, ..) = server.send("GET", health, &[(DEVICE_HEADER, &id), (SECRET_HEADER, &wrong)]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _, body) = server.send("GET", health, &[(DEVICE_HEADER, &key()), (SECRET_HEADER, &secret)]).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(body.contains("device_not_listed"), "{body}");
    // The helper, for a device on the list.
    let (status, ..) = server.send("GET", health, &[(DEVICE_HEADER, &id), (SECRET_HEADER, &secret)]).await;
    assert_eq!(status, StatusCode::OK);
    // A start of the helper later has a new secret, and the old one is no good.
    owner.update_p2p_settings(&P2pSettingsChange { enabled: Some(false), ..none() }).await.unwrap();
    let (status, ..) = server.send("GET", health, &[(DEVICE_HEADER, &id), (SECRET_HEADER, &secret)]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "off: nobody comes this way");
    owner.update_p2p_settings(&P2pSettingsChange { enabled: Some(true), accept: Some(true), ..none() }).await.unwrap();
    let fresh = server.helper.as_ref().unwrap().secrets().pop().unwrap();
    assert_ne!(fresh, secret);
    let (status, ..) = server.send("GET", health, &[(DEVICE_HEADER, &id), (SECRET_HEADER, &secret)]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, ..) = server.send("GET", health, &[(DEVICE_HEADER, &id), (SECRET_HEADER, &fresh)]).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_request_through_the_helper_is_never_from_home() {
    // Made over loopback, the first account needs no setup code when this server lets the home network do that.
    let server = Server::start_with(true).await;
    let service = server.p2p.as_ref().unwrap();
    let change = wms_p2p::SettingsChange {
        enabled: Some(true),
        devices_only: Some(false),
        accept: true,
        ..wms_p2p::SettingsChange::default()
    };
    service.change_settings(change, "Home").await.unwrap();
    let secret = server.helper.as_ref().unwrap().secrets().pop().unwrap();
    let id = key();
    let body = r#"{"name":"owner","password":"correct-horse-battery","device":"test"}"#;
    let path = "/api/v2/setup/account";
    let through = [(DEVICE_HEADER, id.as_str()), (SECRET_HEADER, secret.as_str())];
    let (status, _, text) = server.send_json("POST", path, &through, body).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "from away, the setup code is needed: {text}");
    let (status, _, text) = server.send_json("POST", path, &[], body).await;
    assert_eq!(status, StatusCode::CREATED, "from this computer it is not: {text}");
}

#[tokio::test]
async fn a_web_pages_sign_in_is_good_from_that_page_only() {
    let (server, owner) = running().await;
    let (page, other) = (key(), key());
    owner.add_p2p_device(&new_device(&page, "Page")).await.unwrap();
    owner.add_p2p_device(&new_device(&other, "Other")).await.unwrap();
    let secret = server.helper.as_ref().unwrap().secrets().pop().unwrap();
    let bearer = format!("Bearer {}", server.token("owner").await.expose());
    let get = async |device: &str, web: bool| {
        let mut headers = vec![("authorization", bearer.as_str())];
        if !device.is_empty() {
            headers.extend([(DEVICE_HEADER, device), (SECRET_HEADER, secret.as_str())]);
        }
        if web {
            headers.push((wms_p2p::WEB_HEADER, "1"));
        }
        server.send("GET", "/api/v2/me", &headers).await.0
    };
    // Said by anyone but the helper, the mark means nothing.
    assert_eq!(get("", true).await, StatusCode::OK);
    assert_eq!(get("", false).await, StatusCode::OK);
    assert_eq!(get(&page, true).await, StatusCode::OK);
    assert_eq!(get(&page, true).await, StatusCode::OK);
    assert_eq!(get(&other, true).await, StatusCode::UNAUTHORIZED);
    assert_eq!(get(&other, false).await, StatusCode::UNAUTHORIZED);
    assert_eq!(get("", false).await, StatusCode::UNAUTHORIZED);
    let device = |id: &str| server.p2p.as_ref().unwrap().device(id).unwrap().platform;
    assert_eq!(device(&page), "browser");
}

#[tokio::test]
async fn a_device_taken_off_the_list_ends_the_sign_ins_used_from_it() {
    let (server, owner) = running().await;
    let (laptop, tv) = (key(), key());
    owner.add_p2p_device(&new_device(&laptop, "Laptop")).await.unwrap();
    owner.add_p2p_device(&new_device(&tv, "TV")).await.unwrap();
    let secret = server.helper.as_ref().unwrap().secrets().pop().unwrap();
    // One sign-in is used from the laptop, another from the TV, and another only at home.
    let (from_laptop, from_tv, at_home) =
        (server.token("owner").await, server.token("owner").await, server.token("owner").await);
    for (token, device) in [(&from_laptop, &laptop), (&from_tv, &tv)] {
        let bearer = format!("Bearer {}", token.expose());
        let headers = [(DEVICE_HEADER, device.as_str()), (SECRET_HEADER, secret.as_str()), ("authorization", &bearer)];
        let (status, _, body) = server.send("GET", "/api/v2/me", &headers).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    let signed = |token: &witty_client_api::Secret| server.client().with_token(token.clone());
    owner.remove_p2p_device(&laptop, &RemoveP2pDeviceQuery::default()).await.unwrap();
    assert_eq!(code(signed(&from_laptop).get_me().await), "signed_out", "used from the device that was removed");
    signed(&from_tv).get_me().await.unwrap();
    signed(&at_home).get_me().await.unwrap();
    owner.get_me().await.unwrap();
}
