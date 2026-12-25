// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

#![allow(clippy::unwrap_used)]

use base64::{Engine, engine::general_purpose::STANDARD};

use super::*;
use crate::{
    control::{
        Addrs, Connected, EnrolAnswer, EnrolEvent, Failure, Ready, RelayJoined, RelaySettings, TestStep, Tested,
    },
    helper::FakeHelper,
    invitations::{FileWish, Lock, MadeFile, Maker, News, What},
    invites,
};

struct Rig {
    service: Service,
    helper: FakeHelper,
    db: Db,
    _dir: tempfile::TempDir,
}

async fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path()).unwrap();
    let helper = FakeHelper::new();
    let service = Service::start(db.clone(), Arc::new(helper.clone())).await.unwrap();
    Rig { service, helper, db, _dir: dir }
}

/// An account of this role, and a session it is signed in with.
async fn account(db: &Db, name: &'static str, role: &'static str) -> (i64, i64) {
    db.write(move |tx| {
        tx.execute(
            "INSERT INTO accounts (name, name_key, role, password_hash, created_at) VALUES (?1, ?1, ?2, '', 1)",
            params![name, role],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO sessions (account_id, token_hash, device, created_at, last_seen_at, expires_at) \
             VALUES (?1, ?2, 'test', 1, 1, 9999999999)",
            params![id, name.as_bytes()],
        )?;
        Ok::<_, Error>((id, tx.last_insert_rowid()))
    })
    .await
    .unwrap()
}

fn change() -> SettingsChange {
    SettingsChange { enabled: Some(true), accept: true, ..SettingsChange::default() }
}

async fn turn_on(rig: &Rig) {
    let done = rig.service.change_settings(change(), "Home").await.unwrap();
    assert_eq!(done.error, None);
    assert!(rig.service.running());
}

fn maker(by: i64, session: i64, account: i64) -> Maker {
    Maker { by, session, device: String::new(), account }
}

fn a_device() -> String {
    Seed::generate().unwrap().id()
}

fn invite_event(id: &str, secret: &str) -> EnrolEvent {
    EnrolEvent {
        reference: 1,
        kind: "invite".into(),
        id: id.into(),
        secret: secret.into(),
        name: "Phone".into(),
        platform: "android".into(),
        ..EnrolEvent::default()
    }
}

/// Feeds an event in and gives the answer the helper was sent.
async fn show(rig: &Rig, event: EnrolEvent) -> EnrolAnswer {
    let before = rig.helper.answers().len();
    rig.service.event(Event::Enrol(event)).await;
    let answers = rig.helper.answers();
    assert_eq!(answers.len(), before + 1, "every request is answered");
    answers.last().cloned().unwrap()
}

#[tokio::test]
async fn off_is_idle() {
    let rig = rig().await;
    assert!(!rig.service.running());
    assert_eq!(rig.helper.starts(), 0);
    rig.service.apply("Home").await.unwrap();
    rig.service.resume("Home").await;
    assert_eq!(rig.helper.starts(), 0, "nothing starts while it's off");
    assert!(rig.service.info().is_none());
    assert!(!rig.service.verify_secret(b"anything"));
    assert_eq!(rig.service.admit(&a_device()), Admit::Off);
    let settings = rig.service.settings().await.unwrap();
    assert_eq!(settings, Settings::default());
    assert_eq!(rig.service.server_id().await.unwrap(), None, "no key until it is needed");
    assert!(rig.service.require_running().is_err());
    let status = rig.service.status().await.unwrap();
    assert!(!status.running && status.verdict.is_none());
    assert_eq!(status.checks.len(), 1);
}

#[tokio::test]
async fn turning_it_on_takes_the_owner_accepting_what_it_risks() {
    let rig = rig().await;
    let refused =
        rig.service.change_settings(SettingsChange { enabled: Some(true), ..Default::default() }, "Home").await;
    assert!(matches!(refused, Err(Error::NeedsAccept(_))), "{refused:?}");
    assert!(!rig.service.running() && rig.service.settings().await.unwrap() == Settings::default());
    turn_on(&rig).await;
    // Letting any device in needs it too.
    let open = SettingsChange { devices_only: Some(false), ..Default::default() };
    assert!(matches!(rig.service.change_settings(open.clone(), "Home").await, Err(Error::NeedsAccept(_))));
    assert!(rig.service.settings().await.unwrap().devices_only);
    let done = rig.service.change_settings(SettingsChange { accept: true, ..open }, "Home").await.unwrap();
    assert!(!done.settings.devices_only);
    // Going the safe way back needs nothing.
    let back = SettingsChange { devices_only: Some(true), ..Default::default() };
    assert!(rig.service.change_settings(back, "Home").await.unwrap().settings.devices_only);
}

#[tokio::test]
async fn the_helper_starts_with_a_fresh_secret_and_the_settings() {
    let rig = rig().await;
    turn_on(&rig).await;
    assert_eq!(rig.helper.starts(), 1);
    let secret = rig.helper.secrets().remove(0);
    assert!(secret.len() >= 43, "256 bits: {secret}");
    assert!(rig.service.verify_secret(secret.as_bytes()));
    assert!(!rig.service.verify_secret(b""));
    assert!(!rig.service.verify_secret(b"not it"));
    assert!(!rig.service.verify_secret(&secret.as_bytes()[..secret.len() - 1]));
    assert!(!rig.service.verify_secret(format!("{secret}x").as_bytes()));
    let sent = rig.helper.last_settings().expect("settings were sent first");
    let id = rig.service.server_id().await.unwrap().expect("a key was made");
    assert_eq!(sent.id, id);
    assert!(id.starts_with("12D3KooW"));
    assert_eq!(Seed::parse(&sent.key).unwrap().id(), id, "the helper is given the key");
    assert!((20_000..60_000).contains(&sent.port), "{}", sent.port);
    assert_eq!(rig.service.settings().await.unwrap().port, sent.port, "chosen once, and kept");
    assert_eq!((sent.name.as_str(), sent.devices_only), ("Home", true));
    assert_eq!(sent.limits, Limits::STANDARD);
    assert!(!format!("{:?}", rig.helper.commands()).contains(&sent.key), "the key stays out of a log");
    assert_eq!(rig.service.info().map(|i| i.server_id), Some(id));
}

#[tokio::test]
async fn the_secret_is_new_at_each_start_and_ends_with_the_run() {
    let rig = rig().await;
    turn_on(&rig).await;
    let first = rig.helper.secrets().remove(0);
    // Another change doesn't restart the helper: it is told, and keeps its secret.
    rig.service.change_settings(SettingsChange { relay_kbps: Some(2000), ..Default::default() }, "Home").await.unwrap();
    assert_eq!(rig.helper.starts(), 1);
    assert_eq!(rig.helper.last_settings().unwrap().relay_kbps, 2000);
    assert!(rig.service.verify_secret(first.as_bytes()));
    // Off: the helper is told to quit, and the secret is gone.
    rig.service.change_settings(SettingsChange { enabled: Some(false), ..Default::default() }, "Home").await.unwrap();
    assert!(!rig.helper.running() && rig.helper.commands().contains(&Command::Quit));
    assert!(!rig.service.verify_secret(first.as_bytes()), "an old secret opens nothing");
    assert!(rig.service.info().is_none());
    // On again: the same port and key, another secret.
    let port = rig.service.settings().await.unwrap().port;
    turn_on(&rig).await;
    let second = rig.helper.secrets().remove(1);
    assert_ne!(first, second);
    assert!(!rig.service.verify_secret(first.as_bytes()) && rig.service.verify_secret(second.as_bytes()));
    assert_eq!(rig.helper.last_settings().unwrap().port, port);
}

#[tokio::test]
async fn the_key_and_the_port_outlive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path()).unwrap();
    let one = Service::start(db.clone(), Arc::new(FakeHelper::new())).await.unwrap();
    one.change_settings(change(), "Home").await.unwrap();
    let (id, port) = (one.server_id().await.unwrap(), one.settings().await.unwrap().port);
    drop(one);
    let helper = FakeHelper::new();
    let two = Service::start(db, Arc::new(helper.clone())).await.unwrap();
    assert_eq!(helper.starts(), 0, "nothing starts until it is resumed");
    two.resume("Home").await;
    assert_eq!(helper.starts(), 1, "and then it does, because the owner turned it on");
    assert_eq!(helper.last_settings().map(|s| (Some(s.id), s.port)), Some((id, port)));
}

#[tokio::test]
async fn an_open_invite_outlives_a_restart() {
    let rig = rig().await;
    let (ann, session) = account(&rig.db, "ann", "admin").await;
    turn_on(&rig).await;
    let invite = rig.service.make_invite(maker(ann, session, ann)).await.unwrap();
    let Rig { service, db, _dir, .. } = rig;
    drop(service);

    let helper = FakeHelper::new();
    let service = Service::start(db.clone(), Arc::new(helper.clone())).await.unwrap();
    let after = Rig { service, helper, db, _dir };
    after.service.resume("Home").await;
    assert!(after.helper.last_settings().unwrap().enrol_ids.contains(&invite.enrol_id), "relays are told of it again");
    let device = a_device();
    let answer = show(&after, invite_event(&device, &invite.secret)).await;
    assert!(answer.ok, "{answer:?}");
    assert_eq!(after.service.admit(&device), Admit::Listed);
}

#[tokio::test]
async fn a_port_set_on_the_machine_wins_and_is_not_saved() {
    let rig = rig().await;
    rig.service.set_port_override(9796);
    rig.service.set_http_port(9797);
    turn_on(&rig).await;
    let sent = rig.helper.last_settings().unwrap();
    assert_eq!((sent.port, sent.http_port), (9796, 9797));
    assert_ne!(rig.service.settings().await.unwrap().port, 9796);
    assert_eq!(rig.service.effective_port(&rig.service.settings().await.unwrap()), 9796);
}

#[tokio::test]
async fn a_helper_that_cannot_start_is_reported_and_the_setting_is_kept() {
    let rig = rig().await;
    rig.helper.fail_with(Some("There is no connection helper here."));
    let done = rig.service.change_settings(change(), "Home").await.unwrap();
    assert!(done.settings.enabled);
    assert_eq!(done.error.as_deref(), Some("There is no connection helper here."));
    assert!(!rig.service.running());
    rig.helper.fail_with(None);
    rig.service.apply("Home").await.unwrap();
    assert!(rig.service.running());
}

#[tokio::test]
async fn the_settings_are_kept_changed_and_checked() {
    let rig = rig().await;
    let relay = "/ip4/203.0.113.7/tcp/4001/p2p/12D3KooWQK1wnefoLrcVHbbnf5tLzbopUd3K3bFAoJpA7YJgL5pV";
    let code = |key: u8, place: &str| {
        let places = vec![wittyrelay_code::Place::read(place).unwrap()];
        wittyrelay_code::RelayCode { relay: [5; 32], key: [key; 16], port: 443, places }.text()
    };
    let first = SettingsChange {
        layers: Some(Layers { dht: false, ..Layers::default() }),
        relay_kbps: Some(0),
        share_kbps: Some(1000),
        static_relays: Some(vec![relay.into()]),
        ..Default::default()
    };
    let done = rig.service.change_settings(first, "Home").await.unwrap();
    assert!(!done.settings.layers.dht && done.settings.relay_kbps == 0 && done.settings.share_kbps == 1000);
    // A relay is added by its code; a new code of the same relay takes the old one's place; it is taken away by its ID.
    assert!(matches!(rig.service.add_relay(&code(1, "203.0.113.7"), false, "Home").await, Err(Error::NeedsAccept(_))));
    let added = rig.service.add_relay(&code(1, "203.0.113.7"), true, "Home").await.unwrap();
    // The helper of this test says nothing about it.
    assert_eq!((added.state.as_str(), rig.service.settings().await.unwrap().enabled), ("wait", true));
    rig.service.add_relay(&code(2, "relay.example.com"), false, "Home").await.unwrap();
    let relays = rig.service.relays().await.unwrap();
    assert_eq!((relays.len(), relays[0].relay.places[0].as_str()), (1, "relay.example.com"));
    assert!(matches!(rig.service.add_relay("nonsense", false, "Home").await, Err(Error::Invalid { .. })));
    rig.service.remove_relay(&added.relay.id, "Home").await.unwrap();
    assert!(matches!(rig.service.remove_relay(&added.relay.id, "Home").await, Err(Error::NotFound)));
    // A port of 0 keeps the one chosen.
    let port = SettingsChange { port: Some(30000), ..Default::default() };
    assert_eq!(rig.service.change_settings(port, "Home").await.unwrap().settings.port, 30000);
    let keep = SettingsChange { port: Some(0), ..Default::default() };
    assert_eq!(rig.service.change_settings(keep, "Home").await.unwrap().settings.port, 30000);
    // What is wrong is refused, and nothing changes.
    let bad = SettingsChange { relay_kbps: Some(10), ..Default::default() };
    assert!(
        matches!(rig.service.change_settings(bad, "Home").await, Err(Error::Invalid { field, .. }) if field == "/relayKbps")
    );
    assert_eq!(rig.service.settings().await.unwrap().relay_kbps, 0);
    // No relays means no hole punching.
    let no_relays = SettingsChange { layers: Some(Layers::default()), ..Default::default() };
    assert!(rig.service.change_settings(no_relays, "Home").await.unwrap().settings.layers.hole_punch);
    let off = SettingsChange { layers: Some(Layers { relay: false, ..Layers::default() }), ..Default::default() };
    assert!(!rig.service.change_settings(off, "Home").await.unwrap().settings.layers.hole_punch);
}

#[tokio::test]
async fn only_listed_devices_get_in() {
    let rig = rig().await;
    let (ann, _) = account(&rig.db, "ann", "admin").await;
    let (listed, stranger) = (a_device(), a_device());
    rig.service.add_device(ann, &listed, "TV", "desktop", "").await.unwrap();
    assert_eq!(rig.service.admit(&listed), Admit::Off, "nothing comes this way while it's off");
    turn_on(&rig).await;
    assert_eq!(rig.service.admit(&listed), Admit::Listed);
    assert_eq!(rig.service.admit(&stranger), Admit::NotListed);
    assert_eq!(rig.service.status().await.unwrap().counters.refused_not_listed, 1);
    let tries = rig.service.attempts(&stranger);
    assert_eq!((tries.len(), tries[0].code.as_str(), tries[0].step.as_str()), (1, "not-listed", "allowed"));
    // Off, anyone who has the server's ID reaches the sign-in page.
    rig.service
        .change_settings(SettingsChange { devices_only: Some(false), accept: true, ..Default::default() }, "Home")
        .await
        .unwrap();
    assert_eq!(rig.service.admit(&stranger), Admit::Open);
    assert_eq!(rig.service.admit(&listed), Admit::Listed);
}

#[tokio::test]
async fn the_device_list_has_rules() {
    let rig = rig().await;
    let (ann, _) = account(&rig.db, "ann", "admin").await;
    let (bob, _) = account(&rig.db, "bob", "adult").await;
    let id = a_device();
    let added = rig.service.add_device(ann, &id, "  Living room\u{202e} ", "apple", "").await.unwrap();
    assert_eq!(
        (added.name.as_str(), added.platform.as_str(), added.how.as_str()),
        ("Living room", "apple", "signed-in")
    );
    // A key already listed stays with the account that has it, and naming it again renames it.
    assert!(matches!(rig.service.add_device(bob, &id, "Mine now", "x", "").await, Err(Error::Conflict(_))));
    assert_eq!(rig.service.add_device(ann, &id, "Den", "apple", "").await.unwrap().name, "Den");
    assert_eq!(rig.service.devices(ann, false).len(), 1);
    // Not a key, or the server's own.
    assert!(
        matches!(rig.service.add_device(ann, "nonsense", "x", "x", "").await, Err(Error::Invalid { field, .. }) if field == "/id")
    );
    turn_on(&rig).await;
    let own = rig.service.server_id().await.unwrap().unwrap();
    assert!(matches!(rig.service.add_device(ann, &own, "x", "x", "").await, Err(Error::Invalid { .. })));
    assert_eq!(
        rig.service.add_device(ann, &a_device(), "", "", "").await.unwrap().name,
        "A device",
        "a name is made up"
    );
    // Each sees their own, and the owner sees all.
    assert_eq!((rig.service.devices(bob, false).len(), rig.service.devices(ann, false).len()), (0, 2));
    let all = rig.service.devices(bob, true);
    assert_eq!((all.len(), all.iter().filter(|d| d.mine).count()), (2, 0));
    // The helper is told about every change.
    assert_eq!(rig.helper.last_settings().unwrap().devices.len(), 2);
    // Someone else's device looks like none, and the owner may remove any.
    assert!(matches!(rig.service.remove_device(&id, bob, false, false).await, Err(Error::NotFound)));
    assert!(matches!(rig.service.remove_device("nobody", ann, true, false).await, Err(Error::NotFound)));
    rig.service.remove_device(&id, bob, true, false).await.unwrap();
    assert_eq!(rig.helper.last_settings().unwrap().devices.len(), 1);
    assert_eq!(rig.service.admit(&id), Admit::NotListed);
}

#[tokio::test]
async fn a_device_list_has_room_for_so_many() {
    let rig = rig().await;
    let (ann, _) = account(&rig.db, "ann", "admin").await;
    for _ in 0..DEVICES_EACH {
        rig.service.add_device(ann, &a_device(), "x", "x", "").await.unwrap();
    }
    assert!(matches!(rig.service.add_device(ann, &a_device(), "x", "x", "").await, Err(Error::Conflict(_))));
    let (bob, _) = account(&rig.db, "bob", "adult").await;
    rig.service.add_device(bob, &a_device(), "x", "x", "").await.unwrap();
}

#[tokio::test]
async fn deleting_an_account_takes_its_devices_off_the_list() {
    let rig = rig().await;
    let (ann, _) = account(&rig.db, "ann", "admin").await;
    let (bob, _) = account(&rig.db, "bob", "adult").await;
    let id = a_device();
    rig.service.add_device(bob, &id, "x", "x", "").await.unwrap();
    turn_on(&rig).await;
    rig.db
        .write(move |tx| {
            tx.execute("DELETE FROM accounts WHERE id = ?1", [bob])?;
            Ok::<_, Error>(())
        })
        .await
        .unwrap();
    assert_eq!(rig.service.admit(&id), Admit::Listed, "until the list is read again");
    rig.service.accounts_changed().await;
    assert_eq!(rig.service.admit(&id), Admit::NotListed);
    assert!(rig.helper.last_settings().unwrap().devices.is_empty());
    assert_eq!(rig.service.devices(ann, true).len(), 0);
}

#[tokio::test]
async fn an_invite_puts_one_device_on_the_list_once() {
    let rig = rig().await;
    let (ann, session) = account(&rig.db, "ann", "admin").await;
    assert!(matches!(rig.service.make_invite(maker(ann, session, ann)).await, Err(Error::Off)), "needs it on");
    turn_on(&rig).await;
    let invite = rig.service.make_invite(maker(ann, session, ann)).await.unwrap();
    // Only the ID derived from the secret is kept.
    let dump = rig
        .db
        .read(|c| {
            let mut all = String::new();
            for table in ["p2p_invites", "p2p_arrivals", "p2p_joins", "p2p_devices", "p2p_identity", "p2p_settings"] {
                let mut s = c.prepare(&format!("SELECT * FROM {table}"))?;
                let n = s.column_count();
                let mut rows = s.query([])?;
                while let Some(row) = rows.next()? {
                    for i in 0..n {
                        match row.get_ref(i)? {
                            wms_db::rusqlite::types::ValueRef::Text(t) => all.push_str(&String::from_utf8_lossy(t)),
                            other => all.push_str(&format!("{other:?}")),
                        }
                        all.push('|');
                    }
                }
            }
            Ok::<_, Error>(all)
        })
        .await
        .unwrap();
    assert!(!dump.contains(&invite.secret), "the secret is kept nowhere");
    assert!(dump.contains(&invites::secret_hash(&invite.secret)));
    // The helper is told the invite's own key, so the owner's relays admit it.
    assert!(rig.helper.last_settings().unwrap().enrol_ids.contains(&invite.enrol_id));
    let link = invite.link(&rig.service.server_id().await.unwrap().unwrap(), "Home", &[], &[]);
    assert!(link.starts_with("wittymedia://p2p/12D3KooW") && link.contains(&invite.secret));

    let device = a_device();
    let answer = show(&rig, invite_event(&device, &invite.secret)).await;
    assert!(answer.ok, "{answer:?}");
    assert_eq!((answer.reference, answer.server_name.as_str()), (1, "Home"));
    let listed = rig.service.device(&device).expect("on the list");
    assert_eq!((listed.account_id, listed.how.as_str(), listed.name.as_str()), (ann, "invite", "Phone"));
    assert_eq!(rig.service.admit(&device), Admit::Listed);
    let sent = rig.helper.last_settings().unwrap();
    assert!(
        sent.devices.contains(&device) && !sent.enrol_ids.contains(&invite.enrol_id),
        "its key leaves the relays' list"
    );
    // Used once: another key is told so.
    let other = show(&rig, invite_event(&a_device(), &invite.secret)).await;
    assert_eq!((other.ok, other.reason.as_str()), (false, "used"));
    // The same device showing it again (its answer was lost) is answered again, a few times.
    for _ in 0..invites::MAX_RESHOWS {
        let mut again = invite_event(&device, &invite.secret);
        again.from = String::new();
        assert!(show(&rig, again).await.ok);
    }
    // After that it was used: the fifth try for this key in a minute, and the sixth is one too many.
    assert_eq!(show(&rig, invite_event(&device, &invite.secret)).await.reason, "used");
    assert_eq!(show(&rig, invite_event(&device, &invite.secret)).await.reason, "too-many-tries");
    let status = rig.service.status().await.unwrap().counters;
    assert_eq!((status.enrols, status.enrols_refused), (4, 3));
    // The tries are kept for the owner to see.
    let tries = rig.service.attempts(&device);
    assert!(tries.iter().any(|t| t.ok && t.kind == "invite"), "{tries:?}");
}

#[tokio::test]
async fn an_invite_that_is_wrong_expired_or_orphaned_is_refused_in_words() {
    let rig = rig().await;
    let (ann, session) = account(&rig.db, "ann", "admin").await;
    turn_on(&rig).await;
    let wrong = show(&rig, invite_event(&a_device(), "this-secret-was-never-made")).await;
    assert_eq!((wrong.ok, wrong.reason.as_str()), (false, "wrong"));
    assert!(wrong.error.contains("isn't right"), "{wrong:?}");
    let short = show(&rig, invite_event(&a_device(), "short")).await;
    assert_eq!(short.reason, "wrong");
    let mut nonsense = invite_event("not a key", "this-secret-was-never-made");
    nonsense.kind = "invite".into();
    assert_eq!(show(&rig, nonsense).await.reason, "wrong");
    let mut kind = invite_event(&a_device(), "this-secret-was-never-made");
    kind.kind = "something".into();
    assert_eq!(show(&rig, kind).await.reason, "wrong");

    let expired = rig.service.make_invite(maker(ann, session, ann)).await.unwrap();
    rig.db
        .write(|tx| {
            tx.execute("UPDATE p2p_invites SET expires_at = 1", [])?;
            Ok::<_, Error>(())
        })
        .await
        .unwrap();
    let answer = show(&rig, invite_event(&a_device(), &expired.secret)).await;
    assert_eq!((answer.ok, answer.reason.as_str()), (false, "expired"));

    // An invite ends when the sign-in that made it does.
    let gone = rig.service.make_invite(maker(ann, session, ann)).await.unwrap();
    rig.db
        .write(move |tx| {
            tx.execute("DELETE FROM sessions WHERE id = ?1", [session])?;
            Ok::<_, Error>(())
        })
        .await
        .unwrap();
    assert_eq!(show(&rig, invite_event(&a_device(), &gone.secret)).await.reason, "wrong");
    assert!(rig.service.devices(ann, true).is_empty(), "no device was listed by any of them");
}

#[tokio::test]
async fn an_invite_is_only_good_for_profiles_its_maker_may_sign_in() {
    let rig = rig().await;
    let (kid, _) = account(&rig.db, "kid", "kids").await;
    let (adult, adult_session) = account(&rig.db, "adult", "adult").await;
    let (admin, _) = account(&rig.db, "admin", "admin").await;
    turn_on(&rig).await;
    let own = rig.service.make_invite(maker(adult, adult_session, adult)).await.unwrap();
    let theirs = rig.service.make_invite(maker(adult, adult_session, kid)).await.unwrap();
    let boss = rig.service.make_invite(maker(adult, adult_session, admin)).await.unwrap();
    assert!(show(&rig, invite_event(&a_device(), &own.secret)).await.ok);
    assert!(show(&rig, invite_event(&a_device(), &theirs.secret)).await.ok);
    let answer = show(&rig, invite_event(&a_device(), &boss.secret)).await;
    assert_eq!((answer.ok, answer.reason.as_str()), (false, "expired"), "an adult can't sign a device in as an admin");
}

#[tokio::test]
async fn only_so_many_invites_wait_and_an_account_makes_only_so_many() {
    let rig = rig().await;
    let (ann, session) = account(&rig.db, "ann", "admin").await;
    turn_on(&rig).await;
    for _ in 0..invites::MAX_OPEN {
        rig.service.make_invite(maker(ann, session, ann)).await.unwrap();
    }
    assert!(matches!(rig.service.make_invite(maker(ann, session, ann)).await, Err(Error::Busy { .. })));
    let rig = self::rig().await;
    for n in 0..10 {
        assert!(rig.service.pair_allowed(1).is_ok(), "{n}");
    }
    assert!(matches!(rig.service.pair_allowed(1), Err(Error::Busy { .. })));
    assert!(rig.service.pair_allowed(2).is_ok(), "each account has its own");
}

#[tokio::test]
async fn an_invite_shown_through_the_relay_names_the_device_with_its_signature() {
    let rig = rig().await;
    let (ann, session) = account(&rig.db, "ann", "admin").await;
    turn_on(&rig).await;
    let server = rig.service.server_id().await.unwrap().unwrap();
    let invite = rig.service.make_invite(maker(ann, session, ann)).await.unwrap();
    let device = Seed::generate().unwrap();
    // The invite's own key shows it, for the device, which signs that it may.
    let signed = STANDARD.encode(device.sign(&identity::enrol_binding(&server, &invite.enrol_id)));
    let mut forged = invite_event(&invite.enrol_id, &invite.secret);
    forged.device = device.id();
    forged.device_sig =
        STANDARD.encode(Seed::generate().unwrap().sign(&identity::enrol_binding(&server, &invite.enrol_id)));
    assert_eq!(show(&rig, forged).await.reason, "wrong", "signed by someone else");
    let mut stranger = invite_event(&a_device(), &invite.secret);
    stranger.device = device.id();
    stranger.device_sig = signed.clone();
    assert_eq!(show(&rig, stranger).await.reason, "wrong", "not from the invite's own key");
    let mut good = invite_event(&invite.enrol_id, &invite.secret);
    good.device = device.id();
    good.device_sig = signed;
    assert!(show(&rig, good).await.ok);
    assert!(rig.service.device(&device.id()).is_some() && rig.service.device(&invite.enrol_id).is_none());
}

#[tokio::test]
async fn a_code_typed_in_waits_for_its_device() {
    let rig = rig().await;
    let (ann, session) = account(&rig.db, "ann", "admin").await;
    assert!(matches!(rig.service.offer_code(maker(ann, session, ann), "K7QM-2XHD").await, Err(Error::Off)));
    turn_on(&rig).await;
    let nonsense = rig.service.offer_code(maker(ann, session, ann), "not a code!").await;
    assert!(matches!(nonsense, Err(Error::Invalid { field, .. }) if field == "/code"));
    let offer = rig.service.offer_code(maker(ann, session, ann), "k7qm 2xhd").await.unwrap();
    assert_eq!(offer.expires_in_secs, 900);
    let keys = codes::keys("K7QM2XHD", codes::hour(super::now())).unwrap();
    let sent = rig.helper.last_settings().unwrap();
    assert_eq!(sent.joins.len(), 1);
    assert_eq!((sent.joins[0].find.as_str(), sent.joins[0].proof.as_str()), (keys.find.as_str(), keys.proof.as_str()));
    assert_eq!(sent.joins[0].enrol_id, identity::join_enrol_id(&codes::unhex(&keys.find).unwrap()));
    // Neither the code nor its letters are kept.
    let kept = rig
        .db
        .read(|c| {
            Ok::<String, Error>(c.query_row(
                "SELECT group_concat(find || proof || invite) FROM p2p_joins",
                [],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    assert!(!kept.to_lowercase().contains("k7qm2xhd"));

    // A device that shows a wrong proof is turned away; three and the code gives up.
    let device = a_device();
    let mut guess = EnrolEvent {
        kind: "code".into(),
        id: device.clone(),
        find: keys.find.clone(),
        proved: false,
        ..invite_event(&device, "")
    };
    for n in 1..=codes::MAX_WRONG {
        guess.reference = n as u64;
        assert_eq!(show(&rig, guess.clone()).await.reason, "wrong");
    }
    assert!(rig.helper.last_settings().unwrap().joins.is_empty(), "it gave up");
    let mut late = guess;
    late.proved = true;
    late.reference = 9;
    let answer = show(&rig, late).await;
    assert_eq!((answer.ok, answer.error.as_str()), (false, "No such code is waiting on this server."));
}

#[tokio::test]
async fn a_code_shown_with_its_proof_puts_the_device_on_the_list() {
    let rig = rig().await;
    let (ann, session) = account(&rig.db, "ann", "admin").await;
    turn_on(&rig).await;
    rig.service.offer_code(maker(ann, session, ann), "K7QM-2XHD").await.unwrap();
    let keys = codes::keys("K7QM2XHD", codes::hour(super::now())).unwrap();
    let device = a_device();
    let event = EnrolEvent {
        kind: "code".into(),
        id: device.clone(),
        find: keys.find,
        proved: true,
        ..invite_event(&device, "")
    };
    let answer = show(&rig, event.clone()).await;
    assert!(answer.ok, "{answer:?}");
    assert_eq!(rig.service.device(&device).map(|d| d.account_id), Some(ann));
    assert!(rig.helper.last_settings().unwrap().joins.is_empty(), "a code works once");
    let again = show(&rig, EnrolEvent { reference: 2, ..event }).await;
    assert!(!again.ok);
}

#[tokio::test]
async fn codes_need_the_address_book_and_only_so_many_wait() {
    let rig = rig().await;
    let (ann, session) = account(&rig.db, "ann", "admin").await;
    turn_on(&rig).await;
    for n in 0..codes::MAX_WAITING {
        // Eight symbols that differ: 2 to the 5th each.
        let code = format!("{:04X}0000", 0x1000 + n);
        rig.service.offer_code(maker(ann, session, ann), &code).await.unwrap();
    }
    assert!(matches!(rig.service.offer_code(maker(ann, session, ann), "ZZZZ-ZZZZ").await, Err(Error::Busy { .. })));
    let rig = self::rig().await;
    let (ann, session) = account(&rig.db, "ann", "admin").await;
    turn_on(&rig).await;
    let off = SettingsChange { layers: Some(Layers { dht: false, ..Layers::default() }), ..Default::default() };
    rig.service.change_settings(off, "Home").await.unwrap();
    assert!(
        matches!(rig.service.offer_code(maker(ann, session, ann), "K7QM-2XHD").await, Err(Error::Conflict(m)) if m.contains("address book"))
    );
}

#[tokio::test]
async fn what_the_helper_reports_is_kept_and_served() {
    let rig = rig().await;
    let (ann, _) = account(&rig.db, "ann", "admin").await;
    let id = a_device();
    rig.service.add_device(ann, &id, "TV", "x", "").await.unwrap();
    // A line from a run that has ended is dropped.
    rig.service.event(Event::Addrs(Addrs { addrs: vec!["/ip4/8.8.8.8/tcp/1".into()], ..Addrs::default() })).await;
    turn_on(&rig).await;
    assert!(rig.service.info().unwrap().addrs.is_empty());
    let server = rig.service.server_id().await.unwrap().unwrap();
    rig.service.event(Event::Ready(Ready { id: server, protocol: 1, version: "x".into() })).await;
    rig.service.event(Event::Addrs(Addrs { addrs: vec!["/ip4/8.8.8.8/tcp/24000".into()], ..Addrs::default() })).await;
    assert_eq!(rig.service.info().unwrap().addrs, ["/ip4/8.8.8.8/tcp/24000"]);
    rig.service
        .event(Event::State(Box::new(State {
            dht_peers: 5,
            devices: vec![Connected { id: id.clone(), path: "direct".into(), limited: false }],
            ..State::default()
        })))
        .await;
    rig.service.event(Event::Counters(Counters { streams_direct: 7, enrols: 99, ..Counters::default() })).await;
    rig.service
        .event(Event::Attempt(Attempt {
            device: id.clone(),
            kind: "connect".into(),
            ok: true,
            path: "direct".into(),
            ..Attempt::default()
        }))
        .await;
    let view = &rig.service.devices(ann, false)[0];
    assert_eq!((view.connected, view.path.as_str(), view.pending), (false, "direct", true), "no request yet");
    rig.service.seen(&id, "direct");
    let view = &rig.service.devices(ann, false)[0];
    assert!(view.connected && !view.pending && view.device.last_path == "direct");
    let status = rig.service.status().await.unwrap();
    assert_eq!(status.counters.streams_direct, 7);
    assert_eq!(status.counters.enrols, 0, "the server's own count wins for what it decides");
    assert!(status.verdict.is_some() && status.checks.len() > 5);
    assert_eq!(rig.service.attempts(&id).len(), 1);
    assert_eq!(rig.service.attempts("").len(), 1);
    // A device whose only way is a public relay isn't connected.
    rig.service
        .event(Event::State(Box::new(State {
            devices: vec![Connected { id: id.clone(), path: "relayed".into(), limited: true }],
            ..State::default()
        })))
        .await;
    let view = &rig.service.devices(ann, false)[0];
    assert!(!view.connected && view.path.is_empty() && view.why.contains("public relay"));
    // A problem is kept to be shown.
    rig.service.event(Event::Error(Failure { message: "The port is in use.".into(), fatal: false })).await;
    assert_eq!(rig.service.status().await.unwrap().error, "The port is in use.");
}

/// Says that others reached this server at an address of its own on the internet.
async fn reached_from_outside(rig: &Rig) {
    let state = State {
        reachability: "public".into(),
        reachable: vec!["/ip4/81.21.7.9/udp/24000/quic-v1".into()],
        ..State::default()
    };
    rig.service.event(Event::State(Box::new(state))).await;
}

fn relay_told(rig: &Rig) -> RelaySettings {
    rig.helper.last_settings().unwrap().relay.expect("the relay is on")
}

#[tokio::test]
async fn a_relay_code_lets_servers_in_until_it_is_taken_back() {
    use wittyrelay_code::{RelayCode, key_text, relay_of};
    let rig = rig().await;
    assert!(matches!(rig.service.make_relay_code("Sam", 1).await, Err(Error::Off)));
    turn_on(&rig).await;
    assert_eq!(relay_told(&rig).codes, [], "on from the start, and letting nobody in");
    let refused = rig.service.make_relay_code("Sam", 1).await;
    assert!(matches!(refused, Err(Error::Conflict(_))), "it would lead nowhere: {refused:?}");
    reached_from_outside(&rig).await;
    assert!(rig.service.make_relay_code("  ", 1).await.is_err());
    assert!(rig.service.make_relay_code("Sam", 21).await.is_err());

    let made = rig.service.make_relay_code("Sam", 2).await.unwrap();
    // As a file: locked, and read back only with its words.
    let file = rig.service.relay_file(&made.id, "Ann").await.unwrap();
    let words = file.password.unwrap();
    let field = |e: Result<(String, String, String), Error>| match e {
        Err(Error::Invalid { field, .. }) => field,
        other => panic!("{other:?}"),
    };
    assert_eq!(field(rig.service.open_relay_file(file.bytes.clone(), String::new()).await), "/filePassword");
    assert_eq!(field(rig.service.open_relay_file(file.bytes.clone(), "wrong".into()).await), "/filePassword");
    assert_eq!(field(rig.service.open_relay_file(b"no".to_vec(), String::new()).await), "/file");
    let (text, server, from) = rig.service.open_relay_file(file.bytes, words).await.unwrap();
    assert_eq!(
        (text, server.as_str(), from.as_str()),
        (rig.service.relay_code(&made.id).await.unwrap(), "Home", "Ann")
    );
    let text = rig.service.relay_code(&made.id).await.unwrap();
    let code = RelayCode::read(&text).unwrap();
    let me = rig.service.server_id().await.unwrap().unwrap();
    assert_eq!((Some(code.relay), code.port), (relay_of(&me), 24000));
    let told = relay_told(&rig).codes.remove(0);
    assert_eq!((&told.id, told.key, told.most), (&made.id, key_text(&code.key), 2));

    // A server comes in, and still belongs to the code after a restart.
    let friend = a_device();
    for _ in 0..2 {
        let joined = RelayJoined { code: made.id.clone(), server: friend.clone() };
        rig.service.event(Event::RelayJoined(joined)).await;
    }
    rig.service.restart("Home").await.unwrap();
    assert_eq!(relay_told(&rig).codes[0].servers, std::slice::from_ref(&friend));
    assert_eq!(rig.service.relay_page().await.unwrap().codes[0].servers, std::slice::from_ref(&friend));

    rig.service.take_back_relay_code(&made.id).await.unwrap();
    assert_eq!(relay_told(&rig).codes, []);
    assert!(matches!(rig.service.take_back_relay_code(&made.id).await, Err(Error::NotFound)));
    // One that comes in while its code goes isn't kept.
    rig.service.event(Event::RelayJoined(RelayJoined { code: made.id, server: friend })).await;
    assert_eq!(rig.service.relay_page().await.unwrap().codes, []);
}

#[tokio::test]
async fn a_relay_that_is_turned_off_is_not_run() {
    let rig = rig().await;
    turn_on(&rig).await;
    reached_from_outside(&rig).await;
    rig.service.make_relay_code("Sam", 1).await.unwrap();
    let off = SettingsChange { relay_on: Some(false), ..Default::default() };
    rig.service.change_settings(off, "Home").await.unwrap();
    assert_eq!(rig.helper.last_settings().unwrap().relay, None);
    assert_eq!(rig.service.relay_page().await.unwrap().reached, crate::relay::Reached::Off);
    assert!(rig.service.make_relay_code("Ann", 1).await.is_err());
    let on = SettingsChange { relay_on: Some(true), ..Default::default() };
    rig.service.change_settings(on, "Home").await.unwrap();
    assert_eq!(relay_told(&rig).codes.len(), 1, "the codes are kept");
}

#[tokio::test]
async fn a_helper_with_another_key_is_noticed() {
    let rig = rig().await;
    turn_on(&rig).await;
    rig.service.event(Event::Ready(Ready { id: a_device(), protocol: 1, version: String::new() })).await;
    assert!(rig.service.status().await.unwrap().error.contains("another key"));
}

#[tokio::test]
async fn the_last_connection_is_written_down_at_most_once_a_minute() {
    let rig = rig().await;
    let (ann, _) = account(&rig.db, "ann", "admin").await;
    let id = a_device();
    rig.service.add_device(ann, &id, "TV", "x", "").await.unwrap();
    turn_on(&rig).await;
    rig.service.seen(&id, "relayed");
    rig.service.seen(&id, "direct");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let kept = rig
        .db
        .read(|c| {
            Ok::<(i64, String), Error>(
                c.query_row("SELECT last_seen, last_path FROM p2p_devices", [], |r| Ok((r.get(0)?, r.get(1)?)))?,
            )
        })
        .await
        .unwrap();
    assert!(kept.0 > 0);
    assert_eq!(kept.1, "relayed", "the second came within the minute");
    assert_eq!(rig.service.device(&id).unwrap().last_path, "direct", "but the list in memory has it");
}

#[tokio::test]
async fn a_new_key_ends_every_invite_and_every_address() {
    let rig = rig().await;
    let (ann, session) = account(&rig.db, "ann", "admin").await;
    turn_on(&rig).await;
    let before = rig.service.server_id().await.unwrap().unwrap();
    let old = rig.helper.secrets().remove(0);
    let invite = rig.service.make_invite(maker(ann, session, ann)).await.unwrap();
    rig.service.offer_code(maker(ann, session, ann), "K7QM-2XHD").await.unwrap();
    assert_eq!(rig.service.rotate("Home").await.unwrap(), None);
    let after = rig.service.server_id().await.unwrap().unwrap();
    assert_ne!(before, after);
    assert_eq!(rig.helper.starts(), 2, "the helper came up again with the new key");
    let sent = rig.helper.last_settings().unwrap();
    assert_eq!((sent.id.as_str(), sent.enrol_ids.len(), sent.joins.len()), (after.as_str(), 0, 0));
    assert!(!rig.service.verify_secret(old.as_bytes()));
    assert_eq!(show(&rig, invite_event(&a_device(), &invite.secret)).await.reason, "wrong", "it named the old key");
    // With it off, a new key waits for the next start.
    rig.service.change_settings(SettingsChange { enabled: Some(false), ..Default::default() }, "Home").await.unwrap();
    assert_eq!(rig.service.rotate("Home").await.unwrap(), None);
    assert!(!rig.service.running());
    assert_ne!(rig.service.server_id().await.unwrap().unwrap(), after);
}

#[tokio::test]
async fn devices_that_knew_a_lost_key_wait_for_a_new_invite() {
    let rig = rig().await;
    let (ann, _) = account(&rig.db, "ann", "admin").await;
    let (used, idle) = (a_device(), a_device());
    rig.service.add_device(ann, &used, "TV", "x", "").await.unwrap();
    rig.service.add_device(ann, &idle, "Never connected", "x", "").await.unwrap();
    turn_on(&rig).await;
    assert_eq!(rig.service.to_invite_again(), None);
    let Rig { service, db, _dir, .. } = rig;
    drop(service);
    // A backup without a password was restored: the list is there, the key isn't.
    db.write(|tx| {
        tx.execute("UPDATE p2p_devices SET created_at = 1000", [])?;
        tx.execute("UPDATE p2p_devices SET last_seen = 2000 WHERE name = 'TV'", [])?;
        tx.execute("DELETE FROM p2p_identity", [])?;
        Ok::<_, Error>(())
    })
    .await
    .unwrap();
    let helper = FakeHelper::new();
    let service = Service::start(db.clone(), Arc::new(helper.clone())).await.unwrap();
    service.resume("Home").await;
    let (_, waiting) = service.to_invite_again().unwrap();
    assert_eq!(waiting, 1, "the one that never connected has nothing to lose");
    let why = |name: &str| service.devices(ann, false).into_iter().find(|d| d.device.name == name).unwrap().why;
    assert!(why("TV").contains("Invite the device again"), "{}", why("TV"));
    assert_eq!(why("Never connected"), "");
    // It found its way back.
    service.seen(&used, "direct");
    assert_eq!(service.to_invite_again(), None);
    assert_eq!(why("TV"), "");
}

#[tokio::test]
async fn the_check_reads_what_the_helper_reported_and_asks_no_one() {
    let rig = rig().await;
    let off = rig.service.status().await.unwrap();
    assert_eq!(off.checks[0].state, describe::Say::Fail);
    turn_on(&rig).await;
    let on = rig.service.status().await.unwrap();
    assert!(on.running && on.checks.iter().any(|c| c.id == "devicesOnly" && c.state == describe::Say::Ok));
    assert_eq!(on.verdict.map(|v| v.state), Some("wait"));
    assert_eq!(rig.helper.commands().iter().filter(|c| matches!(c, Command::Addrs)).count(), 0);
    rig.service.ask_addrs();
    rig.service.network_changed();
    let commands = rig.helper.commands();
    assert!(commands.contains(&Command::Addrs) && commands.contains(&Command::NetworkChanged));
}

/// Waits until the helper was sent a command `pick` likes, and gives what it picked.
async fn sent<T>(rig: &Rig, pick: impl Fn(&Command) -> Option<T>) -> T {
    for _ in 0..400 {
        if let Some(found) = rig.helper.commands().iter().find_map(&pick) {
            return found;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("the helper was never sent it");
}

fn step(name: &str, state: &str) -> TestStep {
    TestStep { name: name.into(), state: state.into(), detail: String::new() }
}

#[tokio::test]
async fn the_connection_test_waits_for_the_helpers_answer() {
    let rig = rig().await;
    turn_on(&rig).await;
    let feed = async {
        let reference = sent(&rig, |c| if let Command::Test(a) = c { Some(a.reference) } else { None }).await;
        // An answer for another question is not this one's.
        let other = Tested { reference: reference + 100, steps: vec![step("Other", "fail")] };
        rig.service.event(Event::Tested(other)).await;
        let steps = vec![step("Finding this server", "ok"), step("Connecting", "fail")];
        rig.service.event(Event::Tested(Tested { reference, steps })).await;
    };
    let (steps, ()) = tokio::join!(rig.service.connection_test(), feed);
    let steps = steps.unwrap();
    assert_eq!(steps.iter().map(|s| s.state.as_str()).collect::<Vec<_>>(), ["ok", "fail"]);
    assert!(lock(&rig.service.inner.run).waiting.is_empty());
}

#[tokio::test]
async fn only_one_connection_test_runs_at_a_time() {
    let rig = rig().await;
    turn_on(&rig).await;
    let first = rig.service.connection_test_within(Duration::from_millis(300));
    let second = async {
        sent(&rig, |c| matches!(c, Command::Test(_)).then_some(())).await;
        rig.service.connection_test().await
    };
    let (first, second) = tokio::join!(first, second);
    assert!(matches!(second, Err(Error::Busy { .. })), "{second:?}");
    // The first one gave up in the end, and says so, and then the next may run.
    assert!(matches!(first, Err(Error::Helper(_))), "{first:?}");
    assert!(lock(&rig.service.inner.run).waiting.is_empty());
    let again = rig.service.connection_test_within(Duration::from_millis(20)).await;
    assert!(matches!(again, Err(Error::Helper(_))));
}

#[tokio::test]
async fn the_tests_are_off_while_peer_to_peer_is_off_and_end_when_it_stops() {
    let rig = rig().await;
    assert!(matches!(rig.service.connection_test().await, Err(Error::Off)));
    turn_on(&rig).await;
    let stop = async {
        sent(&rig, |c| matches!(c, Command::Test(_)).then_some(())).await;
        rig.service
            .change_settings(SettingsChange { enabled: Some(false), ..Default::default() }, "Home")
            .await
            .unwrap();
    };
    let (result, ()) = tokio::join!(rig.service.connection_test(), stop);
    assert!(matches!(result, Err(Error::Helper(_))), "{result:?}");
    // An answer that comes after the run ended is dropped.
    rig.service.event(Event::Tested(Tested::default())).await;
}

fn a_file(by: i64, session: i64) -> FileWish {
    FileWish {
        maker: maker(by, session, by),
        profile: "Ann".into(),
        administrator: false,
        from: "Ann".into(),
        color: String::new(),
        name: "For the cabin".into(),
        hours: 24,
        uses: 1,
        asks: true,
        lock: Lock::None,
        tv: false,
    }
}

/// What a program does with a file: opens it, with its words when it has any, and takes the secret out.
fn secret_of(made: &MadeFile) -> String {
    let contents = match wittyrelay_file::open(&made.bytes).unwrap() {
        wittyrelay_file::Opened::Open(contents) => contents,
        wittyrelay_file::Opened::Locked(locked) => Box::new(locked.unlock(made.password.as_ref().unwrap()).unwrap()),
    };
    contents.invite.unwrap().secret
}

#[tokio::test]
async fn a_file_that_nobody_watches_over_is_locked_with_words() {
    let rig = rig().await;
    let (ann, session) = account(&rig.db, "ann", "adult").await;
    turn_on(&rig).await;
    let field = |e: Result<MadeFile, Error>| match e {
        Err(Error::Invalid { field, .. }) => field,
        _ => panic!("expected a refusal"),
    };
    let make = |wish: FileWish| rig.service.make_file(wish);
    for loose in [
        FileWish { hours: 25, ..a_file(ann, session) },
        FileWish { uses: 2, ..a_file(ann, session) },
        FileWish { asks: false, ..a_file(ann, session) },
        FileWish { administrator: true, ..a_file(ann, session) },
        FileWish { hours: 25, lock: Lock::Own("crabgrass velocity 81 tundra".into()), ..a_file(ann, session) },
    ] {
        assert_eq!(field(make(loose).await), "/lock");
    }
    for weak in ["short", "password1234", "aaaaaaaaaaaaaaaaaaaa"] {
        assert_eq!(
            field(make(FileWish { lock: Lock::Own(weak.into()), ..a_file(ann, session) }).await),
            "/filePassword"
        );
    }
    let open = make(a_file(ann, session)).await.unwrap();
    assert!(open.password.is_none() && !secret_of(&open).is_empty());
    let own = Lock::Own("crabgrass velocity 81 tundra".into());
    assert!(
        make(FileWish { lock: own, ..a_file(ann, session) }).await.unwrap().password.is_none(),
        "theirs isn't said back"
    );
    let long =
        make(FileWish { hours: 720, uses: 20, asks: false, lock: Lock::Made, ..a_file(ann, session) }).await.unwrap();
    assert_eq!(long.password.as_ref().unwrap().split(' ').count(), 6);
    // For a TV beside the phone: open and at once, for five minutes, whatever else was asked for.
    let tv = make(FileWish { tv: true, hours: 720, uses: 20, ..a_file(ann, session) }).await.unwrap();
    assert!(tv.password.is_none() && tv.until <= super::now() + 300);
    let device = a_device();
    assert!(show(&rig, invite_event(&device, &secret_of(&tv))).await.ok);
    assert!(!show(&rig, invite_event(&a_device(), &secret_of(&tv))).await.ok);
    let off = SettingsChange { invite_files: Some(false), ..SettingsChange::default() };
    rig.service.change_settings(off, "Home").await.unwrap();
    assert!(matches!(make(a_file(ann, session)).await, Err(Error::Conflict(_))));
}

#[tokio::test]
async fn a_device_waits_until_its_number_is_typed() {
    let rig = rig().await;
    let (ann, session) = account(&rig.db, "ann", "adult").await;
    let (bob, _) = account(&rig.db, "bob", "adult").await;
    turn_on(&rig).await;
    let heard = Arc::new(Mutex::new(Vec::<News>::new()));
    let hears = Arc::clone(&heard);
    rig.service.tells_with(Arc::new(move |n| lock(&hears).push(n)));
    let made = rig.service.make_file(a_file(ann, session)).await.unwrap();
    let secret = secret_of(&made);
    let (phone, stranger) = (a_device(), a_device());
    let first = show(&rig, invite_event(&phone, &secret)).await;
    assert_eq!((first.ok, first.reason.as_str(), first.number.len()), (false, "waiting", 6));
    assert!(rig.service.device(&phone).is_none(), "not on the list yet");
    let other = show(&rig, invite_event(&stranger, &secret)).await;
    assert_ne!(first.number, other.number);

    let answer = |device: &str, number: Option<String>, by: i64| {
        let (service, id, device) = (rig.service.clone(), made.id.clone(), device.to_owned());
        async move { service.answer_invitation(&id, &device, number.as_deref(), by, false).await }
    };
    let right = Some(first.number.clone());
    assert!(matches!(answer(&phone, right.clone(), bob).await, Err(Error::NotFound)), "not his invitation");
    // The stranger's number doesn't let the phone in, nor the phone's the stranger; three wrong ones end it.
    for _ in 0..3 {
        assert!(matches!(answer(&stranger, right.clone(), ann).await, Err(Error::Invalid { .. })));
    }
    assert!(matches!(answer(&stranger, Some(other.number), ann).await, Err(Error::NotFound)), "turned away");
    answer(&phone, right, ann).await.unwrap();
    // The stranger, turned away, stays out; the phone comes in by itself.
    assert_eq!(show(&rig, invite_event(&stranger, &secret)).await.reason, "refused");
    assert!(show(&rig, invite_event(&phone, &secret)).await.ok);
    // Somebody else with the same file is told, and so are they.
    assert_eq!(show(&rig, invite_event(&a_device(), &secret)).await.reason, "used");
    let what: Vec<What> = lock(&heard).iter().map(|n| n.what).collect();
    assert_eq!(what, [What::Waits, What::Waits, What::CameIn, What::AlsoHadIt]);
    let list = rig.service.invitations(ann, false).await.unwrap();
    assert_eq!((list.len(), list[0].devices.len(), list[0].others, list[0].waiting.len()), (1, 1, 1, 0));
    assert!(rig.service.invitations(bob, false).await.unwrap().is_empty());

    // Taking it back with its device cuts that off, and the file is worth nothing.
    let gone = rig.service.end_invitation(&made.id, ann, false, true).await.unwrap();
    assert_eq!(gone.len(), 1);
    assert_eq!(rig.service.admit(&phone), Admit::NotListed);
    assert_eq!(show(&rig, invite_event(&phone, &secret)).await.reason, "wrong");
}

#[tokio::test]
async fn a_device_that_is_removed_takes_what_it_let_in_with_it() {
    let rig = rig().await;
    let (boss, _) = account(&rig.db, "boss", "admin").await;
    let (ann, session) = account(&rig.db, "ann", "adult").await;
    turn_on(&rig).await;
    let phone = a_device();
    rig.service.add_device(ann, &phone, "Phone", "android", "").await.unwrap();
    let on_phone = || Maker { device: phone.clone(), ..maker(ann, session, ann) };
    let used = rig.service.make_invite(on_phone()).await.unwrap();
    let open = rig.service.make_invite(on_phone()).await.unwrap();
    let tablet = a_device();
    assert!(show(&rig, invite_event(&tablet, &used.secret)).await.ok);
    let gone = rig.service.remove_device(&phone, boss, true, true).await.unwrap();
    assert_eq!(gone.len(), 2, "the tablet too");
    assert_eq!(show(&rig, invite_event(&a_device(), &open.secret)).await.reason, "wrong");
    // It doesn't come back by itself, nor with an invitation of its own account.
    assert!(matches!(rig.service.add_device(ann, &phone, "Phone", "android", "").await, Err(Error::Conflict(_))));
    let again = rig.service.make_invite(maker(ann, session, ann)).await.unwrap();
    assert_eq!(show(&rig, invite_event(&phone, &again.secret)).await.reason, "refused");
}
