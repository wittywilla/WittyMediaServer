// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use serde_json::{Map, Value};

use crate::{Error, load::problem_response};

/// A contract, read and checked.
#[derive(Debug)]
pub struct Api {
    /// `info.version`.
    pub version: String,
    /// Every named schema, in the document's order.
    pub schemas: Vec<Schema>,
    /// Every operation, in the document's order.
    pub operations: Vec<Operation>,
}

/// A named schema.
#[derive(Debug)]
pub enum Schema {
    /// An object, which becomes a struct.
    Object(Object),
    /// A list of words, which becomes an enum.
    Enum(Enum),
}

/// An object with named properties.
#[derive(Debug)]
pub struct Object {
    /// Its name in the contract.
    pub name: String,
    /// Its description.
    pub description: String,
    /// Its properties.
    pub fields: Vec<Field>,
    /// Whether a property that isn't listed is refused.
    pub closed: bool,
}

/// A property, or a parameter.
#[derive(Debug)]
pub struct Field {
    /// Its name on the wire.
    pub name: String,
    /// Its description.
    pub description: String,
    /// What it holds.
    pub kind: Type,
    /// Whether it has to be there.
    pub required: bool,
    /// Limits on its value.
    pub limits: Constraints,
}

/// A string that is one of a list.
#[derive(Debug)]
pub struct Enum {
    /// Its name in the contract.
    pub name: String,
    /// Its description.
    pub description: String,
    /// The words.
    pub values: Vec<String>,
}

/// What a value is.
#[derive(Debug, Clone, PartialEq)]
pub enum Type {
    /// Text.
    String,
    /// Text that must never be shown or logged (`format: password`).
    Secret,
    /// True or false.
    Bool,
    /// A 32-bit integer.
    I32,
    /// A 64-bit integer.
    I64,
    /// A floating-point number.
    F64,
    /// Any JSON object.
    Json,
    /// A list, with the limits on each entry.
    Array(Box<Type>, Box<Constraints>),
    /// A named schema.
    Ref(String),
}

/// Limits on a value, from JSON Schema.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Constraints {
    /// `minLength`, or `minItems` of a list.
    pub min_len: Option<u64>,
    /// `maxLength`, or `maxItems` of a list.
    pub max_len: Option<u64>,
    /// `minimum`.
    pub min: Option<i64>,
    /// `maximum`.
    pub max: Option<i64>,
}

/// Who may call an operation (`x-witty-auth`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auth {
    /// Anyone.
    Public,
    /// Anyone signed in.
    User,
    /// An adult or an administrator.
    Adult,
    /// An administrator.
    Admin,
}

/// One method on one path.
#[derive(Debug)]
pub struct Operation {
    /// `operationId`, in camelCase.
    pub id: String,
    /// `GET`, `POST`, `PUT`, `PATCH` or `DELETE`.
    pub method: String,
    /// The path, with `{name}` for its parameters.
    pub path: String,
    /// Its one tag, which decides the server trait it's in.
    pub tag: String,
    /// What it does.
    pub summary: String,
    /// Who may call it.
    pub auth: Auth,
    /// Agreed but not built (`x-witty-status: planned`).
    pub planned: bool,
    /// Its answer isn't JSON from a schema: a stream, a file or a document (`x-witty-raw`).
    pub raw: bool,
    /// The largest body it takes, in bytes (`x-witty-max-body`).
    pub max_body: Option<u64>,
    /// Names of the parameters in the path.
    pub path_params: Vec<String>,
    /// Parameters in the query.
    pub query: Vec<Field>,
    /// The schema of the body it takes.
    pub body: Option<String>,
    /// The status when it works.
    pub status: u16,
    /// The schema it answers with.
    pub answer: Option<String>,
}

const METHODS: [&str; 5] = ["get", "post", "put", "patch", "delete"];

impl Api {
    /// Reads a whole OpenAPI document.
    pub fn parse(document: &Value) -> Result<Api, Error> {
        let version = text(document.pointer("/info/version"));
        if !text(document.get("openapi")).starts_with("3.1.") {
            return Err(Error::at("openapi", "must be 3.1"));
        }
        let mut schemas = Vec::new();
        for (name, schema) in object(document.pointer("/components/schemas"), "/components/schemas")? {
            schemas.push(named(name, schema)?);
        }
        let mut operations: Vec<Operation> = Vec::new();
        for (path, item) in object(document.get("paths"), "/paths")? {
            let item = object(Some(item), path)?;
            known(item, &METHODS, path)?;
            for (method, op) in item {
                let op = operation(path, method, object(Some(op), path)?)?;
                if operations.iter().any(|o| o.id == op.id) {
                    return Err(Error::at(&op.id, "is the operationId of two operations"));
                }
                operations.push(op);
            }
        }
        let api = Api { version, schemas, operations };
        api.check_refs()?;
        Ok(api)
    }

    /// The tags, in the order they're first used.
    pub fn tags(&self) -> Vec<&str> {
        let mut tags: Vec<&str> = Vec::new();
        for op in &self.operations {
            if !tags.contains(&op.tag.as_str()) {
                tags.push(&op.tag);
            }
        }
        tags
    }

    fn check_refs(&self) -> Result<(), Error> {
        let exists = |name: &str| self.schemas.iter().any(|s| s.name() == name);
        let check = |kind: &Type, at: &str| {
            let mut kind = kind;
            while let Type::Array(inner, _) = kind {
                kind = inner;
            }
            match kind {
                Type::Ref(name) if !exists(name) => Err(Error::at(at, format!("there is no schema `{name}`"))),
                _ => Ok(()),
            }
        };
        for schema in &self.schemas {
            if let Schema::Object(o) = schema {
                for f in &o.fields {
                    check(&f.kind, &format!("{}.{}", o.name, f.name))?;
                }
            }
        }
        for op in &self.operations {
            for name in op.body.iter().chain(&op.answer) {
                check(&Type::Ref(name.clone()), &op.id)?;
            }
            for f in &op.query {
                check(&f.kind, &format!("{}?{}", op.id, f.name))?;
            }
        }
        Ok(())
    }
}

impl Schema {
    /// Its name in the contract.
    pub fn name(&self) -> &str {
        match self {
            Schema::Object(o) => &o.name,
            Schema::Enum(e) => &e.name,
        }
    }
}

fn named(name: &str, schema: &Value) -> Result<Schema, Error> {
    let s = object(Some(schema), name)?;
    let description = text(s.get("description"));
    match text(s.get("type")).as_str() {
        "string" if s.contains_key("enum") => {
            known(s, &["type", "description", "enum"], name)?;
            let values: Vec<String> = s["enum"].as_array().into_iter().flatten().map(|v| text(Some(v))).collect();
            if values.is_empty() || values.iter().any(|v| v.is_empty() || v == "unknown") {
                return Err(Error::at(
                    name,
                    "an enum lists words, and `unknown` is kept for values from newer servers",
                ));
            }
            Ok(Schema::Enum(Enum { name: name.into(), description, values }))
        }
        "object" => {
            known(s, &["type", "description", "required", "properties", "additionalProperties"], name)?;
            let closed = match s.get("additionalProperties") {
                None => false,
                Some(Value::Bool(false)) => true,
                Some(_) => return Err(Error::at(name, "additionalProperties can only be false")),
            };
            let required: Vec<String> =
                s.get("required").and_then(Value::as_array).into_iter().flatten().map(|v| text(Some(v))).collect();
            let mut fields = Vec::new();
            for (field, value) in object(s.get("properties"), name)? {
                let at = format!("{name}.{field}");
                let (kind, limits) = inline(value, &at)?;
                let description = text(value.get("description"));
                fields.push(Field {
                    name: field.clone(),
                    description,
                    kind,
                    required: required.contains(field),
                    limits,
                });
            }
            if let Some(missing) = required.iter().find(|r| !fields.iter().any(|f| f.name == **r)) {
                return Err(Error::at(name, format!("`{missing}` is required but isn't a property")));
            }
            Ok(Schema::Object(Object { name: name.into(), description, fields, closed }))
        }
        _ => Err(Error::at(name, "a named schema is an object or a list of words")),
    }
}

fn inline(schema: &Value, at: &str) -> Result<(Type, Constraints), Error> {
    let s = object(Some(schema), at)?;
    let mut limits = Constraints::default();
    if s.contains_key("$ref") {
        known(s, &["$ref", "description"], at)?;
        return Ok((Type::Ref(reference(schema, at)?), limits));
    }
    let count = |key: &str| s.get(key).and_then(Value::as_u64);
    let number = |key: &str| s.get(key).and_then(Value::as_i64);
    let format = text(s.get("format"));
    let kind = match text(s.get("type")).as_str() {
        "string" => {
            known(s, &["type", "description", "format", "minLength", "maxLength"], at)?;
            (limits.min_len, limits.max_len) = (count("minLength"), count("maxLength"));
            match format.as_str() {
                "" | "date-time" => Type::String,
                "password" => Type::Secret,
                other => return Err(Error::at(at, format!("format `{other}` isn't supported"))),
            }
        }
        "boolean" => {
            known(s, &["type", "description"], at)?;
            Type::Bool
        }
        "integer" => {
            known(s, &["type", "description", "format", "minimum", "maximum"], at)?;
            (limits.min, limits.max) = (number("minimum"), number("maximum"));
            match format.as_str() {
                "int32" => Type::I32,
                "int64" => Type::I64,
                _ => return Err(Error::at(at, "an integer says whether it is int32 or int64")),
            }
        }
        "number" => {
            known(s, &["type", "description"], at)?;
            Type::F64
        }
        "array" => {
            known(s, &["type", "description", "items", "minItems", "maxItems"], at)?;
            (limits.min_len, limits.max_len) = (count("minItems"), count("maxItems"));
            let items = s.get("items").ok_or_else(|| Error::at(at, "an array says what its items are"))?;
            let (kind, each) = inline(items, &format!("{at}[]"))?;
            Type::Array(Box::new(kind), Box::new(each))
        }
        "object" => {
            known(s, &["type", "description"], at)?;
            Type::Json
        }
        other => return Err(Error::at(at, format!("type `{other}` isn't supported here"))),
    };
    Ok((kind, limits))
}

fn operation(path: &str, method: &str, op: &Map<String, Value>) -> Result<Operation, Error> {
    let id = text(op.get("operationId"));
    let at = if id.is_empty() { format!("{method} {path}") } else { id.clone() };
    known(
        op,
        &[
            "operationId",
            "tags",
            "summary",
            "description",
            "parameters",
            "requestBody",
            "responses",
            "x-witty-auth",
            "x-witty-status",
            "x-witty-raw",
            "x-witty-max-body",
        ],
        &at,
    )?;
    if id.is_empty() {
        return Err(Error::at(at, "has no operationId"));
    }
    let auth = match text(op.get("x-witty-auth")).as_str() {
        "public" => Auth::Public,
        "user" => Auth::User,
        "adult" => Auth::Adult,
        "admin" => Auth::Admin,
        _ => return Err(Error::at(at, "x-witty-auth must say public, user, adult or admin")),
    };
    let planned = match op.get("x-witty-status").map(|v| text(Some(v))).as_deref() {
        None => false,
        Some("planned") => true,
        Some(_) => return Err(Error::at(at, "x-witty-status can only be planned")),
    };
    let tag = match op.get("tags").and_then(Value::as_array).map(Vec::as_slice) {
        Some([tag]) => text(Some(tag)),
        _ => return Err(Error::at(at, "has exactly one tag")),
    };

    let (mut path_params, mut query) = (Vec::new(), Vec::new());
    for p in op.get("parameters").and_then(Value::as_array).into_iter().flatten() {
        let p = object(Some(p), &at)?;
        known(p, &["name", "in", "required", "schema", "description"], &at)?;
        let name = text(p.get("name"));
        let here = format!("{at}?{name}");
        let (kind, limits) = inline(p.get("schema").unwrap_or(&Value::Null), &here)?;
        let required = p.get("required") == Some(&Value::Bool(true));
        match text(p.get("in")).as_str() {
            "path" if required && kind == Type::String => path_params.push(name),
            "path" => return Err(Error::at(here, "a path parameter is a required string")),
            "query" if matches!(kind, Type::Array(..) | Type::Json) => {
                return Err(Error::at(here, "a query parameter is one value"));
            }
            "query" => query.push(Field { name, description: text(p.get("description")), kind, required, limits }),
            _ => return Err(Error::at(here, "is in the path or the query")),
        }
    }
    let in_path: Vec<&str> = path.split('/').filter_map(|s| s.strip_prefix('{')?.strip_suffix('}')).collect();
    if in_path != path_params {
        return Err(Error::at(at, "its path and its path parameters don't match, or are in another order"));
    }

    let body = match op.get("requestBody") {
        None => None,
        Some(b) if b.get("required") == Some(&Value::Bool(true)) => Some(json_schema(b, &at)?),
        Some(_) => return Err(Error::at(at, "a requestBody is always required")),
    };

    let responses = object(op.get("responses"), &at)?;
    if responses.get("default") != Some(&problem_response()) {
        return Err(Error::at(at, "its default response must be #/components/responses/Problem"));
    }
    let raw = op.get("x-witty-raw") == Some(&Value::Bool(true));
    let mut worked = responses.iter().filter(|(status, _)| *status != "default");
    let (status, answer) = match (worked.next(), worked.next()) {
        (Some((status, answer)), None) if status.starts_with('2') => (status, answer),
        _ => return Err(Error::at(at, "has exactly one response besides default, and it is a 2xx")),
    };
    let status: u16 = status.parse().map_err(|_| Error::at(&at, format!("`{status}` isn't a status")))?;
    let answer = if raw || answer.get("content").is_none() { None } else { Some(json_schema(answer, &at)?) };
    if (status == 204) != (answer.is_none() && !raw) {
        return Err(Error::at(at, "204 has no content, and every other status has some"));
    }

    Ok(Operation {
        id,
        method: method.to_uppercase(),
        path: path.into(),
        tag,
        summary: text(op.get("summary")),
        auth,
        planned,
        raw,
        max_body: op.get("x-witty-max-body").and_then(Value::as_u64),
        path_params,
        query,
        body,
        status,
        answer,
    })
}

fn json_schema(holder: &Value, at: &str) -> Result<String, Error> {
    let schema = holder
        .pointer("/content/application~1json/schema")
        .ok_or_else(|| Error::at(at, "its content must be application/json, or x-witty-raw must be true"))?;
    reference(schema, at)
}

fn reference(schema: &Value, at: &str) -> Result<String, Error> {
    let target = text(schema.get("$ref"));
    match target.strip_prefix("#/components/schemas/") {
        Some(name) => Ok(name.into()),
        None => Err(Error::at(at, "must be a $ref to #/components/schemas/…")),
    }
}

fn known(map: &Map<String, Value>, keys: &[&str], at: &str) -> Result<(), Error> {
    match map.keys().find(|k| !keys.contains(&k.as_str())) {
        Some(key) => Err(Error::at(at, format!("the generator doesn't support `{key}` here"))),
        None => Ok(()),
    }
}

fn object<'a>(value: Option<&'a Value>, at: &str) -> Result<&'a Map<String, Value>, Error> {
    value.and_then(Value::as_object).ok_or_else(|| Error::at(at, "must be a mapping"))
}

fn text(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).unwrap_or_default().trim().to_owned()
}
