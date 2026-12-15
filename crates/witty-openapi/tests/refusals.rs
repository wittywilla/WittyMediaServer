// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A mistake in a contract, or something the generator doesn't know, stops it and is named.

#![allow(clippy::unwrap_used)]

use serde_json::{Value, json};
use witty_openapi::{Api, client, server, types};

fn contract() -> Value {
    let problem = json!({ "$ref": "#/components/responses/Problem" });
    let thing = json!({ "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Thing" } } } });
    json!({
        "openapi": "3.1.0",
        "info": { "version": "1" },
        "paths": { "/things/{thingId}": { "put": {
            "operationId": "putThing", "tags": ["things"], "x-witty-auth": "user",
            "parameters": [{ "name": "thingId", "in": "path", "required": true, "schema": { "type": "string" } }],
            "requestBody": { "required": true, "content": thing["content"] },
            "responses": { "200": thing, "default": problem }
        } } },
        "components": { "schemas": { "Thing": {
            "type": "object", "required": ["type"],
            "properties": { "type": { "type": "string", "maxLength": 5 }, "size": { "type": "integer", "format": "int32" } }
        } } }
    })
}

#[test]
fn a_contract_becomes_code() {
    let api = Api::parse(&contract()).unwrap();
    let types = types(&api).unwrap();
    assert!(types.contains("pub r#type: String"), "{types}");
    assert!(types.contains("pub size: Option<i32>"), "{types}");
    assert!(server(&api).unwrap().contains("fn put_thing("));
    assert!(client(&api).unwrap().contains("pub async fn put_thing(&self, thing_id: &str, body: &Thing)"));
}

#[test]
fn what_it_does_not_know_is_named() {
    let op = "/paths/~1things~1{thingId}/put";
    let schema = "/components/schemas/Thing";
    let cases = [
        (schema, "oneOf", json!([]), "`oneOf`"),
        (&format!("{schema}/properties/type"), "pattern", json!("^a"), "`pattern`"),
        (&format!("{schema}/properties/size"), "format", json!("int8"), "int32 or int64"),
        (&format!("{schema}/properties/size"), "$ref", json!("#/components/schemas/Missing"), "`type`"),
        (schema, "required", json!(["colour"]), "`colour`"),
        (op, "x-witty-auth", json!("everyone"), "x-witty-auth"),
        (op, "deprecated", json!(true), "`deprecated`"),
        (op, "parameters", json!([]), "path parameters"),
        (&format!("{op}/responses"), "201", json!({}), "exactly one response"),
        (&format!("{op}/responses"), "default", json!({}), "default response"),
        (
            &format!("{op}/requestBody/content/application~1json/schema"),
            "$ref",
            json!("#/components/schemas/No"),
            "`No`",
        ),
    ];
    for (at, key, value, named) in cases {
        let mut contract = contract();
        contract.pointer_mut(at).unwrap()[key] = value;
        let error = Api::parse(&contract).expect_err(named).to_string();
        assert!(error.contains(named), "{at}/{key}: {error}");
    }
}
