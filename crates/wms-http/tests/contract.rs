// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Every operation of the contract, called on a real server. Nothing here names an operation, so a new one is
//! covered the moment it's in the contract.

#![allow(clippy::unwrap_used)]

mod support;

use serde_json::{Value, json};
use support::{PASSWORD, Server, contract};
use witty_client_api::{BASE_PATH, types::*};
use wms_api::{Auth, OPERATIONS, Operation};

/// A request that fits the contract, as small as it can be.
fn sample(contract: &Value, operation: &Operation) -> (String, Option<String>) {
    let described = described(contract, operation);
    let body = described.pointer("/requestBody/content/application~1json/schema");
    let path = operation.path.split('/').map(|p| if p.starts_with('{') { "999999" } else { p });
    let mut path = format!("{BASE_PATH}{}", path.collect::<Vec<_>>().join("/"));
    let parameters = described["parameters"].as_array().into_iter().flatten();
    for (n, p) in parameters.filter(|p| p["in"] == "query" && p["required"] == true).enumerate() {
        let value = value(contract, &p["schema"]).to_string();
        let mark = if n == 0 { '?' } else { '&' };
        path.push_str(&format!("{mark}{}={}", p["name"].as_str().unwrap(), value.trim_matches('"')));
    }
    (path, body.map(|schema| value(contract, schema).to_string()))
}

fn described<'a>(contract: &'a Value, operation: &Operation) -> &'a Value {
    &contract["paths"][operation.path][operation.method.to_lowercase()]
}

fn value(contract: &Value, schema: &Value) -> Value {
    if let Some(name) = schema["$ref"].as_str() {
        return value(contract, contract.pointer(name.trim_start_matches('#')).unwrap());
    }
    match schema["type"].as_str().unwrap() {
        "string" => match schema["enum"].as_array() {
            Some(words) => words[0].clone(),
            None => "x".repeat(schema["minLength"].as_u64().unwrap_or(1) as usize).into(),
        },
        "integer" => schema["minimum"].as_i64().unwrap_or(1).into(),
        "number" => schema["minimum"].as_f64().unwrap_or(1.0).into(),
        "boolean" => true.into(),
        "array" => vec![value(contract, &schema["items"]); schema["minItems"].as_u64().unwrap_or(0) as usize].into(),
        "object" => {
            let required = schema["required"].as_array().into_iter().flatten().map(|n| n.as_str().unwrap());
            required.map(|n| (n.to_owned(), value(contract, &schema["properties"][n]))).collect()
        }
        other => panic!("no sample of {other}"),
    }
}

/// Fails unless `text` is what the contract says this operation answers with this status.
fn fits(contract: &Value, operation: &Operation, status: u16, kind: &str, text: &str) {
    let id = operation.id;
    let described = &described(contract, operation)["responses"];
    let schema = match described.get(status.to_string()) {
        Some(answer) => match answer.pointer("/content/application~1json/schema") {
            Some(schema) => {
                assert_eq!(kind, "application/json", "{id}");
                schema.clone()
            }
            None => {
                // A stream says only what kind it is here.
                let told = answer["content"].as_object().is_none_or(|kinds| kinds.contains_key(kind));
                assert!(told, "{id} answered with {kind:?}, which isn't in the contract");
                // A download is bytes; a stream that never ends isn't read here.
                assert!(kind == "application/octet-stream" || text.is_empty(), "{id} answers with nothing");
                return;
            }
        },
        None => {
            assert!(status >= 400, "{id} answered {status}, which isn't in the contract");
            assert_eq!(kind, "application/problem+json", "{id} {status}: {text}");
            json!({ "$ref": "#/components/schemas/Problem" })
        }
    };
    let body: Value = serde_json::from_str(text).unwrap_or_else(|e| panic!("{id} {status}: {e}: {text}"));
    if let Some(told) = body.get("status").filter(|_| status >= 400) {
        assert_eq!(told, status, "{id}: the problem and the answer have the same status");
    }
    let mut schema = schema;
    schema["components"] = contract["components"].clone();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    let wrong: Vec<String> = validator.iter_errors(&body).map(|e| format!("{} {e}", e.instance_path())).collect();
    assert!(wrong.is_empty(), "{id} {status}: {wrong:?}\n{text}");
}

async fn call(server: &Server, contract: &Value, operation: &Operation, token: Option<&str>) -> (u16, bool) {
    let (path, body) = sample(contract, operation);
    let body = body.as_deref().map(|b| ("application/json", b));
    let (status, headers, text) = server.raw(operation.method, &path, token, body).await;
    let kind = headers.get("content-type").map(|v| v.to_str().unwrap()).unwrap_or_default();
    fits(contract, operation, status.as_u16(), kind, &text);
    assert_eq!(headers["x-content-type-options"], "nosniff", "{}", operation.id);
    (status.as_u16(), text.contains(r#""code":"forbidden""#))
}

/// A new session each time: some operations end the one they're called with.
async fn token(server: &Server, name: &str) -> String {
    let away = wms_core::Origin {
        address: "192.0.2.7".parse().unwrap(),
        here: false,
        home: false,
        secure: false,
        proxied: false,
    };
    server.core.sign_in(name, Some(PASSWORD.into()), None, "test".into(), away).await.unwrap().token
}

#[tokio::test]
async fn every_operation_keeps_the_contract() {
    let (server, contract) = (Server::start_scanning().await, contract());
    let owner = server.sign_in("owner").await;
    for (name, role) in [("adult", Role::Adult), ("kid", Role::Kids)] {
        let password = support::IntoSecret::into_secret(PASSWORD);
        owner
            .create_account(&NewAccount { name: name.into(), password: Some(password), role, picture: None })
            .await
            .unwrap();
    }
    for operation in OPERATIONS {
        let id = operation.id;
        if operation.auth != Auth::Public {
            assert_eq!(call(&server, &contract, operation, None).await.0, 401, "{id} without a token");
            assert_eq!(call(&server, &contract, operation, Some("made-up")).await.0, 401, "{id} with a made-up token");
        }
        let (kid, refused) = call(&server, &contract, operation, Some(&token(&server, "kid").await)).await;
        assert_eq!(refused, matches!(operation.auth, Auth::Adult | Auth::Admin), "{id} for a child: {kid}");
        let (adult, refused) = call(&server, &contract, operation, Some(&token(&server, "adult").await)).await;
        assert_eq!(refused, operation.auth == Auth::Admin, "{id} for an adult: {adult}");
        let (owner, _) = call(&server, &contract, operation, Some(&token(&server, "owner").await)).await;
        assert_eq!(owner == 501, operation.planned, "{id} for the owner: {owner}");
        // 503 is an area this server was started without (the answer is the shared `unavailable` problem).
        assert!(owner < 500 || owner == 501 || owner == 503, "{id} for the owner: {owner}");
    }
}

#[tokio::test]
async fn a_wrong_body_is_refused_and_never_repeated() {
    let server = Server::start().await;
    let path = "/api/v2/sessions";
    let json = "application/json";
    let long = format!(r#"{{"name":"{}"}}"#, "x".repeat(20_000));
    let secret = "do-not-repeat-me";
    let cases = [
        (json, "", 400, "unreadable"),
        (json, "{} {}", 400, "unreadable"),
        (json, r#"{"name":"a","password":"do-not-repeat-me","device":7}"#, 400, "unreadable"),
        (json, r#"{"name":"a","password":["do-not-repeat-me"],"device":"d"}"#, 400, "unreadable"),
        (json, r#"{"name":"a","password":"do-not-repeat-me","device":"d","extra":1}"#, 400, "unreadable"),
        (json, r#"{"name":"","password":"do-not-repeat-me","device":"d"}"#, 400, "invalid"),
        (json, &long, 413, "too_large"),
        ("text/plain", r#"{"name":"a","password":"do-not-repeat-me","device":"d"}"#, 415, "not_json"),
    ];
    for (kind, body, status, code) in cases {
        let (got, _, text) = server.raw("POST", path, None, Some((kind, body))).await;
        let body: String = body.chars().take(80).collect();
        assert_eq!(got.as_u16(), status, "{body}: {text}");
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["code"], code, "{body}");
        assert!(!text.contains(secret), "{text}");
    }
}

#[tokio::test]
async fn an_address_that_leads_nowhere_answers_like_everything_else() {
    let server = Server::start().await;
    for (method, path, status) in [
        ("GET", "/api/v2/nothing", 404),
        ("GET", "/nothing.js", 404),
        ("GET", "/assets/nothing.js", 404),
        ("POST", "/", 404),
        ("GET", "/api/v1/status", 404),
        ("PUT", "/api/v2/health", 405),
    ] {
        let (got, headers, _) = server.raw(method, path, None, None).await;
        assert_eq!(
            (got.as_u16(), &headers["content-type"]),
            (status, &"application/problem+json".parse().unwrap()),
            "{path}"
        );
    }
}

/// A body that was not wanted is answered, and the answer arrives, however much of it the sender is still sending
/// (a connection that ends with it unread is reset on Windows, which threw the answer away).
#[tokio::test]
async fn a_refused_body_is_still_answered() {
    let server = Server::start().await;
    let path = "/api/v2/sessions";
    for size in [0, 100, 100_000, 600_000] {
        for _ in 0..5 {
            let body = "x".repeat(size);
            let (status, _, text) = server.raw("POST", path, None, Some(("text/plain", &body))).await;
            assert_eq!(status.as_u16(), 415, "{size}: {text}");
            assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["code"], "not_json", "{size}");
        }
    }
}
