// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What an app needs to run a module's views: the list of them, short-lived signed addresses for what a view's frame
//! loads without a session, and what each person keeps and sets for a module.
//!
//! An address is signed for one app session, module, view and use. It says nothing about the person: whoever answers
//! it looks up the session as it is then, so an address dies with the sign-in it was made in. The key is made at every
//! start.

use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::{Arc, PoisonError},
    time::{Duration, Instant},
};

use axum::{
    body::Body,
    http::{Request, Response},
};
use jiff::Timestamp;
use serde_json::{Value, json};
use witty_api::{Problem, module::Person};
use witty_doc::Op;
use witty_hostkit::{
    routes::{self, Auth},
    socket::{self, Opened, Wanted},
    token::Claims,
};
use witty_manifest::{Manifest, SettingsPage};

use crate::{
    Actor, Came, Modules, PLAYLIST, ROUTE_TIME, Running, Want, asked, data,
    guard::{self, Guards},
    library_calls::picture_type,
    routes::hides_parts,
    rows, schema, transcode,
};

/// The largest picture of a module's that a page shows, in bytes.
const MOST_PICTURE: usize = 2 << 20;

/// How long an address for a view's files, or for media, works.
pub const FILES: Duration = Duration::from_secs(3600);

/// Something about the modules that apps show changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Changed {
    /// A module was installed, removed, turned on or off, or updated.
    Module(String),
    /// A module's settings: a person's own, or the server's when there is none.
    Settings {
        /// The module.
        module: String,
        /// Whose.
        account: Option<i64>,
    },
}

/// The views of a module that is on.
#[derive(Debug, Clone)]
pub struct Views {
    /// The module: its views, and which open items and books.
    pub manifest: Manifest,
    /// The routes this person may call.
    pub operations: Vec<Op>,
}

/// Where addresses of books are, under a module's own routes. No view can be called this.
pub const BOOKS: &str = "~book";

/// What a view asks an address for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Use {
    /// The view's own files.
    Files,
    /// A WebSocket to a route of the module, filled in and with its query.
    Socket(String),
    /// Audio, video or a picture a route of the module answers.
    Media(String),
    /// A picture for a card on a page, which a route of the module answers.
    Image(String),
    /// A stream the module started, by its id: the playlist and everything it names.
    Stream(String),
    /// A picture of a title of the library. The server answers it, not the module.
    Picture {
        /// The title.
        item: i64,
        /// Which: `poster`, `backdrop`, `logo`, `thumbnail` or `motion`.
        role: String,
        /// The width wanted, in pixels; 0 for as wide as it is kept.
        width: i32,
    },
    /// One part of one book, for a reader view. The server answers it, not the module.
    Book {
        /// The book.
        item: i64,
        /// Which part of it.
        part: BookPart,
    },
}

/// What of a book an address opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BookPart {
    /// A page of a comic, from 0.
    Page(u32),
    /// A chapter, or what a chapter names, by its path in the book.
    Chapter(String),
    /// The file itself.
    File,
}

/// Where addresses of streams are, under a module's own routes. No view can be called this.
pub const STREAMS: &str = "~stream";

/// Where addresses of titles' pictures are, under a module's own routes. No view can be called this.
pub const PICTURES: &str = "~picture";

/// How long an address for a stream works: longer than anyone watches at once. The stream itself ends before, and its
/// person's sign-in and limits are looked at for every file.
const STREAM: Duration = Duration::from_secs(24 * 3600);

/// How long an address for part of a book works.
pub const BOOK: Duration = Duration::from_secs(600);

/// A signed address, without what comes before the module's own routes (`/api/v2/modules/<id>`).
#[derive(Debug, Clone)]
pub struct Address {
    /// The path, and the query.
    pub path: String,
    /// When it stops working.
    pub expires: Timestamp,
}

/// What a good address was made for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pass {
    /// The view.
    pub view: String,
    /// The app session it was made in.
    pub session: i64,
    /// What it opens.
    pub what: Use,
}

/// A module's settings, of the server or of one person.
#[derive(Debug, Clone)]
pub struct Sheet {
    /// The schema of these settings only.
    pub schema: Value,
    /// The pages they are drawn on.
    pub pages: Vec<SettingsPage>,
    /// Every value, defaults included. Secrets are left out.
    pub values: BTreeMap<String, Value>,
    /// Which are set, secrets included.
    pub set: Vec<String>,
}

/// A module's settings pages.
struct Pages {
    all: Vec<SettingsPage>,
    /// Those that are there for whoever asks.
    theirs: Vec<SettingsPage>,
}

impl Pages {
    /// The page a setting is on: one that names none is on the first.
    fn of<'a>(&'a self, setting: &'a Value) -> Option<&'a str> {
        setting["x-witty-page"].as_str().or_else(|| self.all.first().map(|p| p.id.as_str()))
    }

    /// Whether a setting is on a page that is off for whoever asks.
    fn hides(&self, setting: &Value) -> bool {
        let is = |pages: &[SettingsPage], id: &str| pages.iter().any(|p| p.id == id);
        self.of(setting).is_some_and(|id| is(&self.all, id) && !is(&self.theirs, id))
    }
}

fn refused(why: &str) -> Problem {
    Problem::new(403, "WM2009", "This address doesn't open that", why).fix("Ask for a new one.")
}

pub(crate) fn off(id: &str) -> Problem {
    Problem::new(404, "WM5004", "The module is off", format!("{id} isn't installed, or is turned off"))
}

fn db(e: impl Into<crate::Error>) -> Problem {
    data::Failed::Db(e.into()).into()
}

/// The addresses of sockets that were connected to, until they'd have run out anyway.
#[derive(Debug, Default)]
pub(crate) struct Used(std::sync::Mutex<HashMap<String, Instant>>);

impl Used {
    /// Whether this is the first time.
    fn first(&self, ticket: &str) -> bool {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|_, at| at.elapsed() <= socket::CONNECT);
        all.insert(ticket.to_owned(), Instant::now()).is_none()
    }
}

/// Reads a filled-in route such as `/rooms/4/live?since=x` as a call of `op`.
fn wanted(view: &str, op: &Op, target: &str) -> Result<Wanted, Problem> {
    let whole = url::Url::parse(&format!("http://m{target}")).map_err(|e| Problem::mismatch(e.to_string()))?;
    let plain = |s: &str| {
        let text = s.replace('+', "%2B");
        url::form_urlencoded::parse(text.as_bytes()).next().map(|(k, _)| k.into_owned()).unwrap_or_default()
    };
    let names = op.path.split('/').zip(whole.path().split('/'));
    let path = names
        .filter_map(|(t, v)| Some((t.strip_prefix('{')?.strip_suffix('}')?.to_owned(), plain(v))))
        .collect::<BTreeMap<_, _>>();
    let query = whole.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
    Ok(Wanted { view: view.to_owned(), operation: op.id.clone(), path, query })
}

/// Checks that a route is written as one: a path from the root, with nothing that means another when it's read.
fn target_fits(target: &str) -> Result<&str, Problem> {
    let path = target.split('?').next().unwrap_or_default();
    let odd = target.chars().any(|c| c.is_control() || c.is_whitespace() || matches!(c, '#' | '\\'))
        || hides_parts(path)
        || path.contains("//")
        || target.contains("signed=");
    if !path.starts_with('/') || odd || target.parse::<axum::http::Uri>().is_err() {
        return Err(Problem::mismatch("path is one of the module's routes, filled in, such as /rooms/4/live?since=x"));
    }
    Ok(path)
}

impl Modules {
    /// Hears what changes about the modules, for the apps. The first one given stays.
    pub fn on_change(&self, f: impl Fn(Changed) + Send + Sync + 'static) {
        let _ = self.0.heard.set(Box::new(f));
    }

    pub(crate) fn module_on(&self, id: &str) -> Result<Arc<Running>, Problem> {
        self.0.running.read().unwrap_or_else(PoisonError::into_inner).get(id).cloned().ok_or_else(|| off(id))
    }

    /// The views of every module that is on and has some this person may open, in the order the modules were installed.
    pub async fn views(&self, person: &Person) -> Result<Vec<Views>, crate::Error> {
        let order = self.0.db.read(|c| {
            let mut q = c.prepare_cached("SELECT id FROM modules WHERE enabled = 1 ORDER BY installed_at, id")?;
            let ids = q.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
            Ok::<_, crate::Error>(ids)
        });
        let order = order.await?;
        let running = self.0.running.read().unwrap_or_else(PoisonError::into_inner);
        let on = order.iter().filter_map(|id| running.get(id)).filter(|m| !m.manifest.views.is_empty());
        let has = |op: &&Op| match routes::auth(op) {
            Auth::User | Auth::Ticket => true,
            Auth::Admin => person.admin,
            Auth::Host => false,
        };
        let theirs = |m: &Arc<Running>| {
            let all = m.routes.iter().flat_map(|r| r.all()).filter(has);
            let there = |op: &&Op| m.guards.allow(&crate::guard::parts_off(person), Want::Operation(&op.id));
            Views {
                manifest: m.guards.manifest_for(&m.manifest, &crate::guard::parts_off(person)),
                operations: all.filter(there).cloned().collect(),
            }
        };
        Ok(on.map(theirs).filter(|v| !v.manifest.views.is_empty()).collect())
    }

    /// Makes an address for a view, for a person in their app session.
    pub fn sign_view(
        &self,
        id: &str,
        view: &str,
        session: i64,
        person: &Person,
        what: &Use,
    ) -> Result<Address, Problem> {
        let m = self.module_on(id)?;
        if !m.manifest.views.contains_key(view) {
            return Err(Problem::new(404, "WM4001", "It isn't there", format!("{id} has no view {view}")));
        }
        self.may_use(id, person, Want::View(view))?;
        let about;
        let (kind, target, lasts) = match what {
            Use::Files => ("files", "", FILES),
            Use::Socket(t) => ("socket", t.as_str(), socket::CONNECT),
            Use::Media(t) => ("media", t.as_str(), FILES),
            Use::Image(t) => ("image", t.as_str(), FILES),
            Use::Picture { item, role, width } => {
                about = format!("{item}/{role}/{width}");
                ("picture", about.as_str(), FILES)
            }
            Use::Stream(stream) => {
                self.streams_own(id, stream)?;
                ("stream", stream.as_str(), STREAM)
            }
            Use::Book { item, part } => {
                if !m.manifest.extends.readers.iter().any(|r| r.view == view) {
                    return Err(refused("the view reads no books"));
                }
                let (kind, part) = match part {
                    BookPart::Page(n) => ("page", n.to_string()),
                    BookPart::Chapter(path) => ("chapter", path.clone()),
                    BookPart::File => ("file", String::new()),
                };
                about = format!("{item}/{part}");
                (kind, about.as_str(), BOOK)
            }
        };
        if matches!(what, Use::Socket(_) | Use::Media(_) | Use::Image(_)) {
            let path = target_fits(target)?;
            let none = || Problem::new(404, "WM3007", "There is no such operation", format!("GET {path}"));
            let op = m.routes.as_ref().ok_or_else(none)?.allow("GET", path, Some(person), |_| true)?;
            self.may_use(id, person, Want::Operation(&op.id))?;
            if socket::is_socket(op) != (kind == "socket") {
                let why = if kind == "socket" { "isn't a socket" } else { "is a socket, not media" };
                return Err(Problem::mismatch(format!("{} {why}", op.id)));
            }
            // An address says who asked, never that they just gave their password.
            routes::confirmed(routes::confirms(op), None)?;
        }
        let made = [kind, target, &session.to_string(), &witty_hostkit::secret()[..12]].map(str::to_owned);
        let lasts = if matches!(what, Use::Book { .. }) { *self.0.book_lasts.get().unwrap_or(&lasts) } else { lasts };
        let claims = Claims { module: id.into(), process: view.into(), person: None, capabilities: made.into() };
        let (ticket, expires) = self.0.views.mint(claims, lasts);
        let path = match what {
            Use::Files => format!("/views/{view}/{ticket}/"),
            Use::Socket(_) | Use::Media(_) => {
                format!("{target}{}signed={ticket}", if target.contains('?') { '&' } else { '?' })
            }
            Use::Image(target) => {
                format!("{target}{}signed={ticket}", if target.contains('?') { '&' } else { '?' })
            }
            Use::Picture { .. } => format!("/views/{PICTURES}/{ticket}"),
            Use::Stream(_) => format!("/views/{STREAMS}/{ticket}/{PLAYLIST}"),
            Use::Book { .. } => format!("/views/{BOOKS}/{ticket}"),
        };
        Ok(Address { path, expires })
    }

    /// An address for a picture a route of the module answers, for one app session. None for what is no route.
    pub(crate) fn sign_picture(&self, id: &str, session: i64, target: &str) -> Option<String> {
        target_fits(target).ok()?;
        let made = ["image", target, &session.to_string(), &witty_hostkit::secret()[..12]].map(str::to_owned);
        let claims = Claims { module: id.into(), process: String::new(), person: None, capabilities: made.into() };
        let ticket = self.0.views.mint(claims, FILES).0;
        Some(format!("{target}{}signed={ticket}", if target.contains('?') { '&' } else { '?' }))
    }

    /// Refused unless the stream is one this module started.
    pub fn streams_own(&self, id: &str, stream: &str) -> Result<(), Problem> {
        let all = self.0.transcodes.lock().unwrap_or_else(PoisonError::into_inner);
        if all.get(stream).is_some_and(|s| s.module == id) { Ok(()) } else { Err(transcode::none("the stream")) }
    }

    /// The stream an address a module was given for one names: its playlist, and nothing else.
    pub fn stream_named(address: &str) -> Option<&str> {
        let (stream, file) = address.strip_prefix(transcode::SERVED_AT)?.strip_prefix('/')?.split_once('/')?;
        (file == PLAYLIST && !stream.is_empty()).then_some(stream)
    }

    /// Reads the signed part of an address: what it was made for, if it is good still.
    pub fn view_pass(&self, id: &str, ticket: &str) -> Result<Pass, Problem> {
        let c = self.0.views.verify(ticket).map_err(|p| refused(&p.detail))?;
        if c.module != id {
            return Err(refused("it was made for another module"));
        }
        let [kind, target, session, _] = c.capabilities.as_slice() else { return Err(refused("it can't be read")) };
        let what = match kind.as_str() {
            "files" => Use::Files,
            "socket" => Use::Socket(target.clone()),
            "media" => Use::Media(target.clone()),
            "image" => Use::Image(target.clone()),
            "stream" => Use::Stream(target.clone()),
            "picture" => {
                let cant = || refused("it can't be read");
                let mut parts = target.splitn(3, '/');
                let mut next = || parts.next().ok_or_else(cant);
                let item = next()?.parse().map_err(|_| cant())?;
                let (role, width) = (next()?.to_owned(), next()?.parse().map_err(|_| cant())?);
                Use::Picture { item, role, width }
            }
            _ => {
                let cant = || refused("it can't be read");
                let (item, rest) = target.split_once('/').ok_or_else(cant)?;
                let part = match kind.as_str() {
                    "page" => BookPart::Page(rest.parse().map_err(|_| cant())?),
                    "chapter" => BookPart::Chapter(rest.to_owned()),
                    "file" => BookPart::File,
                    _ => return Err(cant()),
                };
                Use::Book { item: item.parse().map_err(|_| cant())?, part }
            }
        };
        let session = session.parse().map_err(|_| refused("it can't be read"))?;
        Ok(Pass { view: c.process, session, what })
    }

    /// Whether a view of a module that is on is a reader of books of this format, for this person.
    pub fn reads_format(&self, id: &str, view: &str, format: &str, person: &Person) -> bool {
        self.module_on(id).is_ok_and(|m| {
            let theirs = m.guards.manifest_for(&m.manifest, &crate::guard::parts_off(person));
            let mut entries = theirs.extends.readers.iter().filter(|r| r.view == view);
            entries.any(|r| r.formats.iter().any(|f| f.trim_start_matches('.').eq_ignore_ascii_case(format)))
        })
    }

    /// Whether a view is one of the module's readers.
    pub fn is_reader(&self, id: &str, view: &str) -> bool {
        self.module_on(id).is_ok_and(|m| m.manifest.extends.readers.iter().any(|r| r.view == view))
    }

    /// Changes how long addresses for books work, for a test that waits one out. The first one given stays.
    pub fn book_addresses_last(&self, lasts: Duration) {
        let _ = self.0.book_lasts.set(lasts);
    }

    /// The folder of a view's files, for a person who may open it.
    pub fn view_folder(&self, id: &str, view: &str, person: &Person) -> Result<PathBuf, Problem> {
        let m = self.module_on(id)?;
        let v = m.manifest.views.get(view).ok_or_else(|| off(id))?;
        self.may_use(id, person, Want::View(view))?;
        Ok(m.dir.join(&v.root))
    }

    /// The origins outside a view may show pictures from, as they are now: the manifest's, and those of the addresses
    /// an administrator saved in its `imageSettings`. An address that isn't fine to load from is left out.
    pub async fn view_pictures(&self, id: &str, view: &str) -> Result<Vec<String>, Problem> {
        let m = self.module_on(id)?;
        let v = m.manifest.views.get(view).ok_or_else(|| off(id))?;
        let mut from = v.images.clone();
        let Some(schema) = m.settings.clone().filter(|_| !v.image_settings.is_empty()) else { return Ok(from) };
        let (module, asked) = (id.to_owned(), Arc::clone(&schema));
        let now = self.0.db.read(move |c| data::settings(c, &module, Some(&*asked), None)).await?;
        for k in &v.image_settings {
            let Some(address) = now.values.get(k).and_then(Value::as_str) else { continue };
            let template = crate::host::is_template(&schema, k);
            for o in witty_manifest::picture_origins(address, template).unwrap_or_default() {
                if !from.contains(&o) {
                    from.push(o);
                }
            }
        }
        Ok(from)
    }

    /// What this server can do that not every one can, for the views' `hello`.
    pub async fn can(&self) -> Vec<String> {
        self.0.can().await
    }

    /// Answers a request that came with an address signed for media, whose route may be one for tickets.
    pub async fn signed_request(
        &self,
        id: &str,
        person: Person,
        came: Came,
        r: Request<Body>,
    ) -> Result<Response<Body>, Problem> {
        self.pass_on(id, Some(person), came, r, true).await
    }

    /// The same for a picture of a card: what the module answers has to be a PNG, JPEG or WebP of at most 2 MB.
    pub async fn picture_request(
        &self,
        id: &str,
        person: Person,
        came: Came,
        r: Request<Body>,
    ) -> Result<Response<Body>, Problem> {
        let answer = self.signed_request(id, person, came, r).await?;
        let none = || Problem::new(404, "WM4001", "It isn't there", "the module gave no picture");
        if !answer.status().is_success() {
            return Err(none());
        }
        let bytes = axum::body::to_bytes(answer.into_body(), MOST_PICTURE).await.map_err(|_| none())?;
        let (kind, _) = picture_type(&bytes).ok_or_else(none)?;
        Response::builder()
            .header("content-type", kind)
            .header("x-content-type-options", "nosniff")
            .header("cache-control", "private, max-age=3600")
            .body(Body::from(bytes))
            .map_err(|_| none())
    }

    /// Opens the module's side of a socket a view was given `ticket` for, which works once.
    pub async fn open_socket(
        &self,
        id: &str,
        person: Person,
        came: Came,
        pass: &Pass,
        ticket: &str,
    ) -> Result<Opened, Problem> {
        let Use::Socket(target) = &pass.what else { return Err(refused("it isn't for a socket")) };
        let m = self.module_on(id)?;
        let none = || Problem::new(404, "WM3007", "There is no such operation", target.clone());
        let path = target.split('?').next().unwrap_or_default();
        // Looked at again: the person may have changed since, and so may the module.
        let op = m.routes.as_ref().ok_or_else(none)?.allow("GET", path, Some(&person), |_| true)?;
        if !socket::is_socket(op) {
            return Err(refused("the route isn't a socket any more"));
        }
        routes::confirmed(routes::confirms(op), None)?;
        self.may_use(id, &person, Want::View(&pass.view))?;
        self.may_use(id, &person, Want::Operation(&op.id))?;
        let wanted = wanted(&pass.view, op, target)?;
        let slot = m.sockets.slot()?;
        if !self.0.used.first(ticket) {
            return Err(refused("it was used already"));
        }
        let main = m.manifest.main().unwrap_or("main").to_owned();
        let process = Some(routes::process(op)).filter(|p| !p.is_empty()).unwrap_or(&main);
        let p = m.processes.get(process).ok_or_else(|| off(id))?;
        let asked = asked(&self.0, id, &m, Some(person), came, process, ROUTE_TIME);
        self.0.made_for(&asked, &m.guards, Want::Operation(&op.id));
        socket::open(p.acquire().await?, slot, &asked, op, &wanted, m.sockets.limits()).await
    }

    /// The keys a person keeps for a module, in order, and the bytes they take.
    pub async fn kept_keys(&self, id: &str, account: i64) -> Result<(Vec<String>, i64), Problem> {
        self.module_on(id)?;
        let module = id.to_owned();
        Ok(self.0.db.read(move |c| data::person_keys(c, &module, account)).await?)
    }

    /// A value a person keeps for a module, as JSON.
    pub async fn kept_value(&self, id: &str, account: i64, key: &str) -> Result<String, Problem> {
        self.module_on(id)?;
        let (module, key) = (id.to_owned(), key.to_owned());
        Ok(self.0.db.read(move |c| data::person_value(c, &module, account, &key)).await?)
    }

    /// Keeps a value, given as JSON, for a person of a module.
    pub async fn keep_value(&self, id: &str, account: i64, key: &str, json: &str) -> Result<(), Problem> {
        self.module_on(id)?;
        data::key_fits(key)?;
        let value: Value =
            serde_json::from_str(json).map_err(|e| Problem::mismatch(format!("the value isn't JSON: {e}")))?;
        let (module, key) = (id.to_owned(), key.to_owned());
        Ok(self.0.db.write(move |tx| data::put_person_value(tx, &module, account, &key, &value)).await?)
    }

    /// Removes a value a person keeps for a module. One that isn't there is no error.
    pub async fn drop_value(&self, id: &str, account: i64, key: &str) -> Result<(), Problem> {
        self.module_on(id)?;
        let (module, key) = (id.to_owned(), key.to_owned());
        Ok(self.0.db.write(move |tx| data::remove_person_value(tx, &module, account, &key)).await?)
    }

    /// The settings schema of an installed module, on or off, and its pages: all of them, and those this person may
    /// open.
    async fn installed_schema(&self, id: &str, person: &Person) -> Result<(Option<Arc<data::Schema>>, Pages), Problem> {
        let asked = id.to_owned();
        let row = self.0.db.read(move |c| rows(c, Some(&asked))).await.map_err(db)?.pop();
        let row =
            row.ok_or_else(|| Problem::new(404, "WM4001", "It isn't there", format!("there is no module {id}")))?;
        let m = self.manifest(id, &row.version).map_err(db)?;
        let dir = self.0.root.join(id).join(&row.version);
        let s = schema(&dir, &m).map_err(db)?;
        let routes = guard::routes(&dir, &m).map_err(db)?;
        let guards = Guards::new(&m, routes.as_ref(), &guard::screens(&dir, &m));
        let theirs = guards.manifest_for(&m, &crate::guard::parts_off(person)).settings_pages;
        Ok((s.map(Arc::new), Pages { all: m.settings_pages, theirs }))
    }

    /// A module's settings: `account`'s own, or the server's, as `person` gets them. The settings on a page that is off
    /// for them aren't in it.
    pub async fn sheet(&self, id: &str, account: Option<i64>, person: &Person) -> Result<Sheet, Problem> {
        let (schema, pages) = self.installed_schema(id, person).await?;
        let Some(s) = schema else {
            let schema = json!({ "type": "object", "properties": {} });
            return Ok(Sheet { schema, pages: Vec::new(), values: BTreeMap::new(), set: Vec::new() });
        };
        let (module, asked) = (id.to_owned(), Arc::clone(&s));
        let (mut values, mut set) = self.0.db.read(move |c| data::half(c, &module, &asked, account)).await?;
        let (server, person) = witty_schemas::split_settings(&s.0);
        let mut schema = if account.is_some() { person } else { server };
        if let Some(all) = schema.get_mut("properties").and_then(Value::as_object_mut) {
            all.retain(|_, v| !pages.hides(v));
            values.retain(|name, _| all.contains_key(name));
            set.retain(|name| all.contains_key(name));
        }
        let of = schema["properties"].as_object().into_iter().flatten();
        let used: Vec<&str> = of.filter_map(|(_, v)| pages.of(v)).collect();
        let shown = pages.theirs.iter().filter(|p| used.contains(&p.id.as_str())).cloned().collect();
        Ok(Sheet { schema, pages: shown, values, set })
    }

    /// Changes a module's settings, `account`'s own or the server's: all of these, or none. `by` is who asked, and
    /// `person` the same one as modules are told of them.
    pub async fn change_sheet(
        &self,
        id: &str,
        account: Option<i64>,
        values: BTreeMap<String, Value>,
        by: Actor,
        person: &Person,
    ) -> Result<Sheet, Problem> {
        let (schema, pages) = self.installed_schema(id, person).await?;
        let of = |name: &str| schema.as_ref().map(|s| &s.0["properties"][name]);
        if let Some(name) = values.keys().find(|name| of(name).is_some_and(|v| pages.hides(v))) {
            return Err(Problem::mismatch(format!("{name} isn't one of the module's settings")));
        }
        match account {
            Some(a) => self.0.set_person_settings(id, schema, a, values).await?,
            None => self.0.set_settings(id, schema, values, Some(by)).await?,
        }
        self.sheet(id, account, person).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plain_route_is_one() {
        for good in ["/rooms/4", "/rooms/a%20b/live?since=x&n=1", "/", "/rooms/a..b/100%25?at=%2Fa%2F..", "/rooms/..."]
        {
            target_fits(good).expect(good);
        }
        for bad in ["", "rooms", "//evil.example/x", "/a/../b", "/a b", "/a#b", "/a\\b", "/a?signed=x", "/a\n"] {
            assert_eq!(target_fits(bad).expect_err(bad).code, "WM3002", "{bad:?}");
        }
    }

    #[test]
    fn a_route_that_reads_as_another_isnt_one() {
        for bad in [
            "/a/./b",
            "/a/%2e%2e/b",
            "/a/%2E%2e/b",
            "/a/.%2E/b?n=1",
            "/a/%2e",
            "/a/%252e%252E/b",
            "/a/%25252e./b",
            "/a%2Fb",
            "/a%2f..%2fb",
            "/a%5Cb",
            "/a%252fb",
            "/a%255cb",
        ] {
            assert_eq!(target_fits(bad).expect_err(bad).code, "WM3002", "{bad:?}");
        }
    }

    #[test]
    fn a_socket_address_is_used_once() {
        let used = Used::default();
        assert!(used.first("a") && used.first("b"));
        assert!(!used.first("a"));
    }
}
