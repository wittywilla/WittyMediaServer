// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Asking a module for a book: which module reads a format, and the call to one of the routes it keeps for the server
//! (`x-witty-auth: host`). The caller has checked that the person may open the book. Only the module that reads the
//! format is asked, and its answer is bounded in size and in time.

use crate::{Modules, ROUTE_TIME, Want};
use axum::{
    body::{Body, to_bytes},
    http::{Request, Response, header},
};
use serde_json::Value;
use std::{sync::PoisonError, time::Instant};
use witty_api::{Problem, module::Person};
use witty_hostkit::routes::{self, Auth};
use witty_manifest::Manifest;

/// The operation a module that takes books apart itself has.
const TAKES_APART: &str = "readerInfo";

/// The most of a module's problem that is read.
const MOST_PROBLEM: usize = 8 << 10;

/// The module that reads a format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookReader {
    /// Its id.
    pub module: String,
    /// Its version.
    pub version: String,
    /// Whether it takes books apart itself: what a book has, its pages, chapters and word search are asked of it.
    pub takes_apart: bool,
}

/// What a module answered about a book.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookAnswer {
    /// Its `Content-Type`, in lower case and without parameters.
    pub content_type: String,
    /// The answer.
    pub body: Vec<u8>,
}

/// What to tell someone who opens a book that nothing reads: which module to add, or whom to ask.
fn add_a_reader(format: &str, may_install: bool) -> String {
    let format = format.to_ascii_lowercase();
    let module = match format.as_str() {
        "epub" => "WittyEbook",
        "cbz" | "cbr" => "WittyComics",
        "pdf" => "WittyPDF",
        _ => return format!("no installed module reads .{format} books"),
    };
    if may_install {
        format!("Add {module} from the module store to read .{format} books.")
    } else {
        format!("Ask whoever runs this server to add {module}.")
    }
}

fn reads(m: &Manifest, format: &str) -> bool {
    m.extends.readers.iter().any(|r| r.formats.iter().any(|f| f.eq_ignore_ascii_case(format)))
}

impl Modules {
    /// The running module whose `extends.readers` lists `format`: `prefer` when it is one (the module that identified
    /// the book), else one that takes books apart, else the first by id. When only a module that is off lists it, the
    /// problem says which to turn on. One whose readers are turned off for this person is passed over, and none of it is
    /// said.
    pub async fn book_reader(
        &self,
        format: &str,
        prefer: Option<&str>,
        person: &Person,
    ) -> Result<BookReader, Problem> {
        let first = {
            let running = self.0.running.read().unwrap_or_else(PoisonError::into_inner);
            running
                .iter()
                .filter(|(_, m)| !crate::guard::kept_out(&m.manifest, person))
                .filter(|(_, m)| reads(&m.guards.manifest_for(&m.manifest, &crate::guard::parts_off(person)), format))
                .map(|(id, m)| BookReader {
                    module: id.clone(),
                    version: m.manifest.version.to_string(),
                    takes_apart: m
                        .routes
                        .as_ref()
                        .and_then(|r| r.named(TAKES_APART))
                        .is_some_and(|op| routes::auth(op) == Auth::Host),
                })
                .min_by_key(|r| (prefer != Some(r.module.as_str()), !r.takes_apart, r.module.clone()))
        };
        if let Some(r) = first {
            return Ok(r);
        }
        let failed = |e: crate::Error| Problem::new(500, "WM5000", "The server failed", e.to_string());
        for m in self.list().await.map_err(failed)?.into_iter().filter(|m| self.module_on(&m.id).is_err()) {
            if self.manifest(&m.id, &m.version).is_ok_and(|manifest| reads(&manifest, format)) {
                let why = format!("{} reads .{format} books, and is turned off or could not start", m.name);
                return Err(Problem::new(404, "WM5004", "The module is off", why));
            }
        }
        Err(Problem::new(404, "WM4019", "Nothing here reads this book", add_a_reader(format, person.admin)))
    }

    /// Asks `module` the reader route it declares as `operation`, for `person`. `fill` gives the values of the
    /// route's `{name}` parts, `query` its parameters. An answer over `most` bytes, or one later than a route may
    /// take, is an error.
    pub async fn ask_book(
        &self,
        module: &str,
        person: Person,
        operation: &str,
        fill: &[(&str, &str)],
        query: &[(&str, &str)],
        most: usize,
    ) -> Result<BookAnswer, Problem> {
        let asked = self.ask_host_route(module, person, operation, fill, query, most);
        tokio::time::timeout(ROUTE_TIME, asked).await.map_err(|_| {
            let why = format!("{module} didn't answer in {} seconds", ROUTE_TIME.as_secs());
            Problem::unreachable(why)
        })?
    }

    async fn ask_host_route(
        &self,
        id: &str,
        person: Person,
        operation: &str,
        fill: &[(&str, &str)],
        query: &[(&str, &str)],
        most: usize,
    ) -> Result<BookAnswer, Problem> {
        let off =
            || Problem::new(404, "WM5004", "The module is off", format!("{id} isn't installed, or is turned off"));
        let m = self.0.running.read().unwrap_or_else(PoisonError::into_inner).get(id).cloned().ok_or_else(off)?;
        let op = m
            .routes
            .as_ref()
            .and_then(|r| r.named(operation))
            // Only a route kept for the server: one a person may call has its own checks, which this would skip.
            .filter(|op| op.method.eq_ignore_ascii_case("GET") && routes::auth(op) == Auth::Host)
            .ok_or_else(|| {
                let why = format!("{id} has no {operation} route for the server");
                Problem::new(502, "WM3007", "The module can't answer this", why)
            })?;
        self.may_use(id, &person, Want::Operation(&op.id))?;
        let mut uri = op.path.clone();
        for (name, value) in fill {
            uri = uri.replace(&format!("{{{name}}}"), &escaped(value));
        }
        for (n, (name, value)) in query.iter().enumerate() {
            uri.push(if n == 0 { '?' } else { '&' });
            uri.push_str(name);
            uri.push('=');
            uri.push_str(&escaped(value));
        }
        let request = Request::get(uri)
            .body(Body::empty())
            .map_err(|_| Problem::new(400, "WM3002", "That can't be asked", "the address isn't valid"))?;
        let name = match routes::process(op) {
            "" => m.manifest.main().unwrap_or("main"),
            named => named,
        };
        let p = m.processes.get(name).ok_or_else(off)?;
        let asked = crate::asked(&self.0, id, &m, Some(person), None, name, ROUTE_TIME);
        let (lease, began) = (p.acquire().await?, Instant::now());
        let answer = match routes::forward(lease, &asked, request).await {
            Ok(answer) => answer,
            Err(e) => return Err(crate::failure::explain(p, began, ROUTE_TIME, e).await),
        };
        read(id, answer, most).await
    }
}

/// A module's answer, read up to `most` bytes; or what it said went wrong.
async fn read(id: &str, answer: Response<Body>, most: usize) -> Result<BookAnswer, Problem> {
    let (parts, body) = answer.into_parts();
    let status = parts.status.as_u16();
    if !parts.status.is_success() {
        let said: Value =
            to_bytes(body, MOST_PROBLEM).await.ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let word = |name: &str| said[name].as_str().map(|w| w.chars().take(300).collect::<String>());
        // A refusal the module gives a title for goes on as it is, and so does what the reader can act on without one.
        // Anything else is the module failing. A 401 would tell the person to sign in here, which they have done.
        let refused = (400..500).contains(&status) && status != 401 && word("title").is_some();
        if refused || matches!(status, 404 | 409 | 413 | 422 | 503) {
            return Err(Problem::new(
                status,
                word("code").as_deref().unwrap_or("WM3000"),
                word("title").as_deref().unwrap_or("The module couldn't do that"),
                word("detail").unwrap_or_default(),
            ));
        }
        return Err(Problem::new(502, "WM3000", "The module failed", format!("{id} answered {status}")));
    }
    let content_type = parts
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let body = to_bytes(body, most).await.map_err(|_| {
        let why = format!("{id}'s answer is over {most} bytes, or stopped part way");
        Problem::new(502, "WM3006", "The module's answer can't be used", why)
    })?;
    Ok(BookAnswer { content_type, body: body.into() })
}

/// A value as part of an address: everything but letters, digits and `-._~` escaped.
fn escaped(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::escaped;

    #[test]
    fn a_value_cannot_leave_its_part_of_the_address() {
        assert_eq!(escaped("a/b?c=d&e#f %"), "a%2Fb%3Fc%3Dd%26e%23f%20%25");
        assert_eq!(escaped("OPS/ch-1.xhtml"), "OPS%2Fch-1.xhtml");
    }
}
