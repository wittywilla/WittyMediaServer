// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Who a request is for, when it came through the connection helper.
//!
//! The helper forwards each device's stream to the server's loopback port and says which device it is in the
//! `x-witty-device` header, with the secret it was given at its start in `x-witty-secret`. Anything that can reach the
//! port could write the first header, so it counts only when all of this holds:
//!
//! - the connection is from this computer's loopback address, and
//! - the secret is the one made for this start of the helper, compared in constant time, and
//! - the key is a connection ID, and the owner's list lets it in.
//!
//! A request that claims a device and fails any of that is refused, not served as an ordinary one: an ordinary request
//! from this computer counts as being at home, which is the very thing a forged header would be after. The headers are
//! taken off every request, so nothing after this layer can mistake them for its own.

use axum::{
    extract::{Request, State},
    middleware::Next,
    response::{IntoResponse, Response},
};
use http::{HeaderValue, StatusCode};
use wms_api::Problem;
use wms_p2p::{Admit, DEVICE_HEADER, PATH_HEADER, SECRET_HEADER, Service, WEB_HEADER};

use crate::Peer;

/// Put in a request's extensions when it came through the helper for a device on the list, or any device when the owner
/// lets them. The only thing that says where such a request is from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeviceKey(pub String);

/// There as well when the device is a web page.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WebPage;

fn refused() -> Response {
    Problem::new(StatusCode::UNAUTHORIZED, "not_the_helper", "That isn't how a device connects")
        .detail("A request that names a device has to come from the connection helper.")
        .into_response()
}

/// Settles whether a request came through the helper, and for which device.
pub(crate) async fn device_key(State(p2p): State<Option<Service>>, mut request: Request, next: Next) -> Response {
    let headers = request.headers_mut();
    let take = |headers: &mut http::HeaderMap, name: &str| -> Vec<HeaderValue> {
        let values = headers.get_all(name).iter().cloned().collect();
        headers.remove(name);
        values
    };
    let (device, secret, path) =
        (take(headers, DEVICE_HEADER), take(headers, SECRET_HEADER), take(headers, PATH_HEADER));
    let web = !take(headers, WEB_HEADER).is_empty();
    if device.is_empty() {
        return next.run(request).await;
    }
    let Some(service) = p2p else { return refused() };
    // Only the helper on this computer. Another computer's request never gets a device's identity, whatever it knows.
    let local = request.extensions().get::<Peer>().is_some_and(|Peer(peer)| peer.ip().to_canonical().is_loopback());
    // Exactly one of each. The secret is checked first and whatever else is wrong, so a refusal says nothing about
    // which part was.
    let secret_ok = matches!(secret.as_slice(), [one] if service.verify_secret(one.as_bytes()));
    if !local || !secret_ok {
        return refused();
    }
    let [device] = device.as_slice() else { return refused() };
    let Some(key) = device.to_str().ok().and_then(|k| wms_p2p::identity::check_id(k).ok()) else { return refused() };
    match service.admit(&key) {
        Admit::Listed => {
            let path =
                path.first().and_then(|p| p.to_str().ok()).filter(|p| matches!(*p, "local" | "direct" | "relayed"));
            service.seen(&key, path.unwrap_or(""));
            if web {
                service.is_browser(&key);
            }
        }
        Admit::Open => {}
        Admit::NotListed => {
            return Problem::new(StatusCode::FORBIDDEN, "device_not_listed", "This device isn't on the server's list")
                .detail("It needs an invite or a code first.")
                .into_response();
        }
        Admit::Off => return refused(),
    }
    request.extensions_mut().insert(DeviceKey(key));
    if web {
        request.extensions_mut().insert(WebPage);
    }
    next.run(request).await
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::{net::SocketAddr, sync::Arc};

    use axum::{Router, body::Body, middleware, routing::any};
    use tower::ServiceExt;
    use wms_core::Db;
    use wms_p2p::{FakeHelper, Seed, SettingsChange};

    use super::*;

    /// What a handler behind the layer sees of a request.
    async fn behind(request: Request) -> String {
        let device = request.extensions().get::<DeviceKey>().map(|d| d.0.clone());
        let headers: Vec<&str> = [DEVICE_HEADER, SECRET_HEADER, PATH_HEADER]
            .into_iter()
            .filter(|h| request.headers().contains_key(*h))
            .collect();
        format!("device={} headers={}", device.unwrap_or_default(), headers.join(","))
    }

    struct Rig {
        router: Router,
        secret: String,
        listed: String,
        stranger: String,
        _dir: tempfile::TempDir,
    }

    /// A service that is on, with one device listed, or off.
    async fn rig(on: bool) -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(dir.path()).unwrap();
        let helper = FakeHelper::new();
        let service = Service::start(db.clone(), Arc::new(helper.clone())).await.unwrap();
        let listed = Seed::generate().unwrap().id();
        db.write(|tx| {
            tx.execute(
                "INSERT INTO accounts (name, name_key, role, password_hash, created_at) VALUES ('a', 'a', 'admin', '', 1)",
                [],
            )?;
            Ok::<_, wms_p2p::Error>(())
        })
        .await
        .unwrap();
        service.add_device(1, &listed, "TV", "desktop", "").await.unwrap();
        if on {
            let change = SettingsChange { enabled: Some(true), accept: true, ..SettingsChange::default() };
            service.change_settings(change, "Home").await.unwrap();
        }
        let router = Router::new()
            .route("/{*rest}", any(behind))
            .layer(middleware::from_fn_with_state(Some(service), device_key));
        let secret = helper.secrets().first().cloned().unwrap_or_else(|| "nothing runs".into());
        Rig { router, secret, listed, stranger: Seed::generate().unwrap().id(), _dir: dir }
    }

    async fn ask(rig: &Rig, from: &str, headers: &[(&str, &str)]) -> (StatusCode, String) {
        let mut request = Request::builder().uri("/anything");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let mut request = request.body(Body::empty()).unwrap();
        let peer: SocketAddr = from.parse().unwrap();
        request.extensions_mut().insert(Peer(peer));
        let answer = rig.router.clone().oneshot(request).await.unwrap();
        let status = answer.status();
        let body = http_body_util::BodyExt::collect(answer.into_body()).await.unwrap().to_bytes();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    #[tokio::test]
    async fn the_helper_with_its_secret_names_a_listed_device() {
        let rig = rig(true).await;
        let ok = [(DEVICE_HEADER, rig.listed.as_str()), (SECRET_HEADER, rig.secret.as_str()), (PATH_HEADER, "relayed")];
        for from in ["127.0.0.1:50000", "[::1]:50000", "[::ffff:127.0.0.1]:50000"] {
            let (status, body) = ask(&rig, from, &ok).await;
            assert_eq!((status, body), (StatusCode::OK, format!("device={} headers=", rig.listed)), "{from}");
        }
    }

    #[tokio::test]
    async fn a_device_without_the_secret_is_refused_not_served_as_a_request_from_this_computer() {
        let rig = rig(true).await;
        let device = rig.listed.as_str();
        let wrong = [secret_like(&rig.secret), "".into(), rig.secret.to_uppercase(), format!("{} ", rig.secret)];
        for secret in wrong {
            let (status, _) = ask(&rig, "127.0.0.1:1", &[(DEVICE_HEADER, device), (SECRET_HEADER, &secret)]).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{secret:?}");
        }
        let (status, body) = ask(&rig, "127.0.0.1:1", &[(DEVICE_HEADER, device)]).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "no secret at all");
        assert!(body.contains("not_the_helper"), "{body}");
        // Two of either is as bad as none.
        let twice = [(DEVICE_HEADER, device), (DEVICE_HEADER, device), (SECRET_HEADER, rig.secret.as_str())];
        assert_eq!(ask(&rig, "127.0.0.1:1", &twice).await.0, StatusCode::UNAUTHORIZED);
        let twice =
            [(DEVICE_HEADER, device), (SECRET_HEADER, rig.secret.as_str()), (SECRET_HEADER, rig.secret.as_str())];
        assert_eq!(ask(&rig, "127.0.0.1:1", &twice).await.0, StatusCode::UNAUTHORIZED);
    }

    /// The right length and the wrong letters.
    fn secret_like(secret: &str) -> String {
        secret.chars().map(|c| if c == 'a' { 'b' } else { 'a' }).collect()
    }

    #[tokio::test]
    async fn nobody_but_this_computer_gets_a_devices_identity_even_with_the_secret() {
        let rig = rig(true).await;
        let ok = [(DEVICE_HEADER, rig.listed.as_str()), (SECRET_HEADER, rig.secret.as_str())];
        for from in ["192.168.1.20:5000", "203.0.113.9:5000", "[2001:db8::1]:5000", "10.0.0.1:1", "[fe80::1]:1"] {
            let (status, body) = ask(&rig, from, &ok).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{from}");
            assert!(!body.contains("device="), "{body}");
        }
    }

    #[tokio::test]
    async fn the_key_has_to_be_a_connection_id_and_the_list_decides() {
        let rig = rig(true).await;
        let secret = rig.secret.as_str();
        for key in ["", "nonsense", "12D3KooW", "alice"] {
            let (status, _) = ask(&rig, "127.0.0.1:1", &[(DEVICE_HEADER, key), (SECRET_HEADER, secret)]).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{key:?}");
        }
        let (status, body) = ask(&rig, "127.0.0.1:1", &[(DEVICE_HEADER, &rig.stranger), (SECRET_HEADER, secret)]).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "not on the list");
        assert!(body.contains("device_not_listed"), "{body}");
    }

    #[tokio::test]
    async fn nothing_comes_this_way_while_it_is_off() {
        let rig = rig(false).await;
        let keys = [(DEVICE_HEADER, rig.listed.as_str()), (SECRET_HEADER, "anything")];
        assert_eq!(ask(&rig, "127.0.0.1:1", &keys).await.0, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn a_request_that_names_no_device_goes_on_and_loses_the_headers() {
        let rig = rig(true).await;
        let (status, body) = ask(&rig, "127.0.0.1:1", &[]).await;
        assert_eq!((status, body.as_str()), (StatusCode::OK, "device= headers="));
        // The secret and the way, alone, mean nothing and are not passed on.
        let (status, body) = ask(&rig, "192.168.1.5:1", &[(SECRET_HEADER, "x"), (PATH_HEADER, "direct")]).await;
        assert_eq!((status, body.as_str()), (StatusCode::OK, "device= headers="));
    }

    #[tokio::test]
    async fn without_the_service_a_device_header_is_refused_too() {
        let router =
            Router::new().route("/{*rest}", any(behind)).layer(middleware::from_fn_with_state(None, device_key));
        let mut request = Request::builder()
            .uri("/x")
            .header(DEVICE_HEADER, "k")
            .header(SECRET_HEADER, "s")
            .body(Body::empty())
            .unwrap();
        request.extensions_mut().insert(Peer("127.0.0.1:1".parse().unwrap()));
        assert_eq!(router.oneshot(request).await.unwrap().status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn without_an_address_nobody_is_let_in() {
        let rig = rig(true).await;
        let request = Request::builder()
            .uri("/x")
            .header(DEVICE_HEADER, &rig.listed)
            .header(SECRET_HEADER, &rig.secret)
            .body(Body::empty())
            .unwrap();
        assert_eq!(rig.router.clone().oneshot(request).await.unwrap().status(), StatusCode::UNAUTHORIZED);
    }
}
