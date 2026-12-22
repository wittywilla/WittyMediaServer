// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What whoever looks after a profile sees of it, and the most an account may stream.

#![allow(clippy::unwrap_used)]

mod support;

use std::time::Duration;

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

fn days(days: i32) -> GetActivityQuery {
    GetActivityQuery { days: Some(days) }
}

#[tokio::test]
async fn a_parent_sees_what_a_child_did() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let kid = add(&owner, "kid", Role::Kids).await;
    add(&owner, "sister", Role::Kids).await;
    let mum = add(&owner, "mum", Role::Adult).await;
    let time = TimeRules { school_day_minutes: Some(1), weekend_minutes: Some(1), ..TimeRules::default() };
    let limits = Limits { time: Some(time), ..owner.get_limits(&kid.id).await.unwrap() };
    owner.set_limits(&kid.id, &limits).await.unwrap();

    let token = server.token("kid").await;
    let viewer = server.core.viewer(token.expose()).await.unwrap().unwrap();
    server.core.start_playing(&viewer).await.unwrap();
    server.core.turn_screen_clock(Duration::from_secs(70));
    server.core.still_watching(&viewer).await;
    assert!(server.core.start_playing(&viewer).await.is_err(), "the minute is over");
    for _ in 0..3 {
        assert!(viewer.may(wms_core::Feature::Downloads).is_err());
    }

    let parent = server.sign_in("mum").await;
    let mut report = parent.get_activity(&kid.id, &days(14)).await.unwrap();
    for _ in 0..200 {
        if report.refused.iter().map(|r| r.times).sum::<i64>() == 4 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
        report = parent.get_activity(&kid.id, &days(14)).await.unwrap();
    }
    assert!(!report.screen_time.allowed);
    assert_eq!(report.days.len(), 1);
    assert_eq!((report.days[0].used_seconds, report.days[0].extra_seconds), (70, 0));
    assert_eq!(report.days[0].day.len(), 10);
    let of = |kind| report.refused.iter().find(|r| r.kind == kind).unwrap();
    assert_eq!(of(RefusedKind::Time).reason, Some(ScreenTimeReason::Allowance));
    let feature = of(RefusedKind::Feature);
    assert_eq!((feature.feature, feature.times), (Some(LimitFeature::Downloads), 3));

    // Only whoever looks after the child, and never about themselves or someone without limits.
    let me = owner.get_me().await.unwrap();
    let child = server.client().with_token(token);
    assert_eq!(code(child.get_activity(&kid.id, &days(14)).await), "forbidden");
    assert_eq!(code(server.sign_in("sister").await.get_activity(&kid.id, &days(14)).await), "forbidden");
    assert_eq!(code(server.client().get_activity(&kid.id, &days(14)).await), "signed_out");
    assert_eq!(code(owner.get_activity(&me.id, &days(14)).await), "not_allowed");
    assert_eq!(code(parent.get_activity(&mum.id, &days(14)).await), "not_allowed");
    assert_eq!(code(parent.get_activity(&me.id, &days(14)).await), "not_found");
    assert_eq!(code(owner.get_activity(&mum.id, &days(14)).await), "conflict");
    assert_eq!(code(owner.get_activity("9999", &days(14)).await), "not_found");
    for wrong in [0, 91] {
        assert_eq!(code(owner.get_activity(&kid.id, &days(wrong)).await), "invalid");
    }

    // Forgotten, but for today's screen time: clearing it would hand it out again.
    assert_eq!(code(child.clear_activity(&kid.id).await), "forbidden");
    assert_eq!(code(owner.clear_activity(&me.id).await), "not_allowed");
    parent.clear_activity(&kid.id).await.unwrap();
    let after = parent.get_activity(&kid.id, &GetActivityQuery::default()).await.unwrap();
    assert!(after.refused.is_empty() && after.watched.is_empty());
    assert_eq!(after.days[0].used_seconds, 70);
    assert!(!after.screen_time.allowed);

    // A day later, yesterday's goes too.
    server.core.turn_screen_clock(Duration::from_secs(24 * 60 * 60));
    assert_eq!(parent.get_activity(&kid.id, &days(1)).await.unwrap().days.len(), 0);
    assert_eq!(parent.get_activity(&kid.id, &days(2)).await.unwrap().days.len(), 1);
    parent.clear_activity(&kid.id).await.unwrap();
    assert_eq!(parent.get_activity(&kid.id, &days(90)).await.unwrap().days.len(), 0);
}

#[tokio::test]
async fn an_administrator_sets_the_most_an_account_may_stream() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let mum = add(&owner, "mum", Role::Adult).await;
    let none = StreamLimits { max_height: 0, max_kbps: 0 };
    assert_eq!(owner.get_stream_limits(&mum.id).await.unwrap(), none);
    let some = StreamLimits { max_height: 720, max_kbps: 4000 };
    assert_eq!(owner.set_stream_limits(&mum.id, &some).await.unwrap(), some);
    assert_eq!(owner.get_stream_limits(&mum.id).await.unwrap(), some);

    // Whatever plays for them asks the same.
    let token = server.token("mum").await;
    let viewer = server.core.viewer(token.expose()).await.unwrap().unwrap();
    let theirs = server.core.my_stream_limits(&viewer).await.unwrap();
    assert_eq!((theirs.max_height, theirs.max_kbps), (720, 4000));

    let parent = server.client().with_token(token);
    assert_eq!(code(parent.get_stream_limits(&mum.id).await), "forbidden");
    assert_eq!(code(parent.set_stream_limits(&mum.id, &none).await), "forbidden");
    assert_eq!(code(owner.get_stream_limits("9999").await), "not_found");
    assert_eq!(code(owner.set_stream_limits("9999", &some).await), "not_found");
    let negative = StreamLimits { max_height: -1, max_kbps: 0 };
    assert_eq!(code(owner.set_stream_limits(&mum.id, &negative).await), "invalid");
    assert_eq!(owner.set_stream_limits(&mum.id, &none).await.unwrap(), none);
}
