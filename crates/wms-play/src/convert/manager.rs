// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Handing files to the transcode manager and watching what it does (LIB2-120 to LIB2-123). The connection is a small client over a
//! transport trait, so everything here is tested against fixtures and no network is used. The real transport belongs to the
//! server; it must follow no redirects (they would carry the API key elsewhere) and must refuse addresses [`dialable`]
//! says no to when it connects.

use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// A boxed future, so the transport can be a trait object.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// How long one request may take.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// The most of an answer that is read.
pub const MAX_ANSWER: usize = 16 << 20;
/// Failed polls in a row after which what the transcode manager was doing is declared unknown.
pub const MISSES_BEFORE_GIVING_UP: u32 = 3;

/// Why talking to the transcode manager failed, in a sentence for a person.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManagerError {
    /// Not an address this can use.
    #[error(
        "that isn't an address this can use: it needs to start with http:// or https://, with no user name or password in it"
    )]
    BadAddress,
    /// Nothing answered.
    #[error(
        "nothing answered at that address. Check that the transcode manager is running, and that the address and its server port (8266 by default) are right"
    )]
    Unreachable,
    /// Something else answered.
    #[error("something answered at that address, but it doesn't look like a transcode manager server")]
    NotManager,
    /// The key was refused.
    #[error("The transcode manager refused the API key. Make one in the transcode manager under Tools, API Keys")]
    Key,
    /// A request was turned down.
    #[error("The transcode manager said no to that request ({0})")]
    Refused(u16),
    /// A setting isn't allowed.
    #[error("{0}")]
    Invalid(&'static str),
}

/// An HTTP method the transcode manager's API needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// Read.
    Get,
    /// Write.
    Post,
}

/// A request to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    /// The method.
    pub method: Method,
    /// The whole address.
    pub url: String,
    /// Header names and values (`x-api-key`, `Accept`, `Content-Type`).
    pub headers: Vec<(String, String)>,
    /// The body, JSON.
    pub body: Option<Vec<u8>>,
}

/// An answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    /// The status code. A redirect is given as it is, never followed.
    pub status: u16,
    /// What came back, at most [`MAX_ANSWER`] bytes.
    pub body: Vec<u8>,
}

/// Sends requests. A failure to connect or an answer that took too long is `Err(())`.
pub trait Transport: Send + Sync {
    /// Sends one request.
    fn send(&self, req: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, ()>>;
}

/// Whether the transport may connect to this address (LIB2-123): private networks are fine, since the transcode manager usually runs on
/// one; link-local addresses (where cloud metadata lives), multicast and unspecified ones are not, nor an IPv6 address
/// that wraps a link-local IPv4 one (NAT64 and 6to4).
pub fn dialable(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => !(v4.is_link_local() || v4.is_multicast() || v4.is_unspecified()),
        IpAddr::V6(v6) => {
            if v6.is_multicast() || v6.is_unspecified() || is_unicast_link_local_v6(v6) {
                return false;
            }
            !wraps_link_local(v6)
        }
    }
}

fn is_unicast_link_local_v6(v6: Ipv6Addr) -> bool {
    v6.segments()[0] & 0xffc0 == 0xfe80
}

/// An IPv6 address that carries a link-local IPv4 one: 64:ff9b::/96 (NAT64) or 2002::/16 (6to4), and the v4-mapped form.
pub fn wraps_link_local(v6: Ipv6Addr) -> bool {
    let b = v6.octets();
    let v4 = |o: [u8; 4]| Ipv4Addr::from(o).is_link_local();
    if let Some(m) = v6.to_ipv4_mapped() {
        return m.is_link_local() || m.is_multicast() || m.is_unspecified();
    }
    if b[0] == 0x00 && b[1] == 0x64 && b[2] == 0xff && b[3] == 0x9b {
        return v4([b[12], b[13], b[14], b[15]]);
    }
    if b[0] == 0x20 && b[1] == 0x02 {
        return v4([b[2], b[3], b[4], b[5]]);
    }
    false
}

/// Checks and tidies an address: http or https, a host, no user name, no query, no fragment; no trailing slash. A bare
/// `host:8266` gets `http://`.
///
/// # Errors
/// [`ManagerError::BadAddress`].
pub fn clean_address(address: &str) -> Result<String, ManagerError> {
    let a = address.trim();
    if a.is_empty() || a.len() > 512 {
        return Err(ManagerError::BadAddress);
    }
    let a = if a.contains("://") { a.to_string() } else { format!("http://{a}") };
    let (scheme, rest) = a.split_once("://").ok_or(ManagerError::BadAddress)?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return Err(ManagerError::BadAddress);
    }
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    if host.is_empty()
        || host.contains('@')
        || host.contains(char::is_whitespace)
        || rest.contains('?')
        || rest.contains('#')
    {
        return Err(ManagerError::BadAddress);
    }
    if let Some((_, port)) = host.rsplit_once(':')
        && !host.ends_with(']')
        && (port.is_empty() || !port.chars().all(|c| c.is_ascii_digit()))
    {
        return Err(ManagerError::BadAddress);
    }
    Ok(format!("{}://{}{}", scheme.to_ascii_lowercase(), host.to_ascii_lowercase(), path)
        .trim_end_matches('/')
        .to_string())
}

/// The host part of a cleaned address, as an IP if it is one.
fn literal_ip(base: &str) -> Option<IpAddr> {
    let rest = base.split_once("://")?.1;
    let host = rest.split('/').next()?;
    let host = match host.strip_prefix('[') {
        Some(h) => h.split(']').next()?,
        None => host.rsplit_once(':').map_or(host, |(h, _)| h),
    };
    host.parse().ok()
}

/// A transcode manager server and how to ask it.
pub struct Client {
    base: String,
    key: String,
    transport: Arc<dyn Transport>,
}

impl Client {
    /// A client for an address, with an API key (empty for none).
    ///
    /// # Errors
    /// [`ManagerError::BadAddress`].
    pub fn new(address: &str, key: &str, transport: Arc<dyn Transport>) -> Result<Client, ManagerError> {
        Ok(Client { base: clean_address(address)?, key: key.to_string(), transport })
    }

    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> Result<Value, ManagerError> {
        if literal_ip(&self.base).is_some_and(|ip| !dialable(ip)) {
            return Err(ManagerError::Unreachable);
        }
        let mut headers = vec![("Accept".to_string(), "application/json".to_string())];
        if body.is_some() {
            headers.push(("Content-Type".into(), "application/json".into()));
        }
        if !self.key.is_empty() {
            headers.push(("x-api-key".into(), self.key.clone()));
        }
        let req = HttpRequest {
            method,
            url: format!("{}{path}", self.base),
            headers,
            body: body.map(|b| b.to_string().into_bytes()),
        };
        let resp = tokio::time::timeout(REQUEST_TIMEOUT, self.transport.send(req))
            .await
            .map_err(|_| ManagerError::Unreachable)?
            .map_err(|()| ManagerError::Unreachable)?;
        match resp.status {
            401 | 403 => return Err(ManagerError::Key),
            404 => return Err(ManagerError::NotManager),
            s if s >= 300 => return Err(ManagerError::Refused(s)),
            _ => {}
        }
        if resp.body.is_empty() {
            return Ok(Value::Null);
        }
        if resp.body.len() > MAX_ANSWER {
            return Err(ManagerError::NotManager);
        }
        serde_json::from_slice(&resp.body).map_err(|_| ManagerError::NotManager)
    }

    /// Asks how the server is.
    ///
    /// # Errors
    /// See [`ManagerError`].
    pub async fn status(&self) -> Result<Status, ManagerError> {
        let v = self.call(Method::Get, "/api/v2/status", None).await?;
        let o = v.as_object().ok_or(ManagerError::NotManager)?;
        if !o.contains_key("status") && !o.contains_key("version") {
            return Err(ManagerError::NotManager);
        }
        Ok(Status {
            status: text(o.get("status")),
            version: text(o.get("version")),
            os: text(o.get("os")),
            uptime: o.get("uptime").and_then(Value::as_f64).unwrap_or(0.0) as i64,
        })
    }

    /// Lists its nodes and what their workers are doing.
    ///
    /// # Errors
    /// See [`ManagerError`].
    pub async fn nodes(&self) -> Result<Vec<Node>, ManagerError> {
        let v = self.call(Method::Get, "/api/v2/get-nodes", None).await?;
        let o = v.as_object().ok_or(ManagerError::NotManager)?;
        let mut out = Vec::new();
        for (id, n) in o {
            let Some(m) = n.as_object() else { continue };
            let mut workers = Vec::new();
            if let Some(ws) = m.get("workers").and_then(Value::as_object) {
                for (wid, w) in ws {
                    let Some(wm) = w.as_object() else { continue };
                    workers.push(Worker {
                        id: wid.clone(),
                        file: text(wm.get("file")),
                        percent: num(wm.get("percentage")),
                        mode: or_text(text(wm.get("mode")), text(wm.get("workerType"))),
                        fps: num(wm.get("fps")),
                        eta: text(wm.get("ETA")),
                    });
                }
            }
            workers.sort_by(|a, b| a.id.cmp(&b.id));
            out.push(Node {
                id: or_text(text(m.get("_id")), id.clone()),
                name: or_text(text(m.get("nodeName")), id.clone()),
                paused: m.get("nodePaused") == Some(&Value::Bool(true)),
                workers,
            });
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    /// Lists its libraries.
    ///
    /// # Errors
    /// See [`ManagerError`].
    pub async fn libraries(&self) -> Result<Vec<Library>, ManagerError> {
        let body = json!({"data": {"collection": "LibrarySettingsJSONDB", "mode": "getAll"}});
        let v = self.call(Method::Post, "/api/v2/cruddb", Some(body)).await?;
        let list = v.as_array().ok_or(ManagerError::NotManager)?;
        let mut out: Vec<Library> = list
            .iter()
            .filter_map(Value::as_object)
            .map(|m| Library {
                id: text(m.get("_id")),
                name: or_text(text(m.get("name")), text(m.get("_id"))),
                folder: text(m.get("folder")),
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    /// Asks it to look through a library's folder for files it hasn't seen.
    ///
    /// # Errors
    /// See [`ManagerError`].
    pub async fn scan_library(&self, id: &str, folder: &str) -> Result<(), ManagerError> {
        let body = json!({"data": {"scanConfig": {"dbID": id, "arrayOrPath": folder, "mode": "scanFindNew"}}});
        self.call(Method::Post, "/api/v2/scan-files", Some(body)).await.map(|_| ())
    }

    /// Hands it these files.
    ///
    /// # Errors
    /// See [`ManagerError`].
    pub async fn send_files(&self, id: &str, paths: &[String]) -> Result<(), ManagerError> {
        let body = json!({"data": {"scanConfig": {"dbID": id, "arrayOrPath": paths, "mode": "scanFolderWatcher"}}});
        self.call(Method::Post, "/api/v2/scan-files", Some(body)).await.map(|_| ())
    }
}

fn text(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.chars().take(2048).collect(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn num(v: Option<&Value>) -> f64 {
    match v {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

fn or_text(a: String, b: String) -> String {
    if a.is_empty() { b } else { a }
}

/// How the server is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// Its word for it.
    pub status: String,
    /// Its version.
    pub version: String,
    /// Its system.
    pub os: String,
    /// Seconds up.
    pub uptime: i64,
}

/// A machine that does the transcode manager's work.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    /// Its id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Paused.
    pub paused: bool,
    /// What its workers are doing.
    pub workers: Vec<Worker>,
}

/// One worker on a node. An idle one has no file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Worker {
    /// Its id.
    pub id: String,
    /// The file, in the transcode manager's terms.
    pub file: String,
    /// 0 to 100.
    pub percent: f64,
    /// What it is doing.
    pub mode: String,
    /// Frames a second.
    pub fps: f64,
    /// Time left, as the transcode manager says it.
    pub eta: String,
}

/// One of the transcode manager's libraries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Library {
    /// Its id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Its folder, in the transcode manager's terms.
    pub folder: String,
}

/// Names a path the way the transcode manager sees it (LIB2-122): `from` is replaced by `to`, whole folders only, either slash. With
/// neither set the path stays. None when the path isn't under `from`.
pub fn translate(path: &str, from: &str, to: &str) -> Option<String> {
    if from.is_empty() && to.is_empty() {
        return Some(path.to_string());
    }
    let p = path.replace('\\', "/");
    let f = from.replace('\\', "/");
    let f = f.trim_end_matches('/');
    if p != f && !p.starts_with(&format!("{f}/")) {
        return None;
    }
    Some(format!("{}{}", to.trim_end_matches(['/', '\\']), &p[f.len()..]))
}

// ------------------------------------------------------------------ the link

/// Which of a library's folders is which of the transcode manager's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mapping {
    /// The library.
    pub library_id: i64,
    /// The transcode manager's library; empty for none yet.
    pub manager_id: String,
    /// The folder here.
    pub from: String,
    /// What the transcode manager calls it.
    pub to: String,
}

/// The connection's settings. The API key is kept apart and never appears here.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    /// Following and sending is on.
    pub enabled: bool,
    /// The transcode manager's address.
    pub url: String,
    /// A key is stored (set by whoever loads the settings; not stored with them).
    #[serde(default)]
    pub key_set: bool,
    /// The libraries.
    #[serde(default)]
    pub mappings: Vec<Mapping>,
}

/// What to do with the stored key when settings are saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyChange {
    /// Leave it.
    Keep,
    /// Forget it.
    Clear,
    /// Store this one.
    Set(String),
}

/// Checks settings from a person (LIB2-120) and says what to do with the key: a new address clears an old key unless a
/// new one comes with it, so a key is never sent to somewhere it wasn't given for.
///
/// # Errors
/// [`ManagerError`] with the reason.
pub fn validate_link(
    mut s: Link,
    key: &str,
    clear: bool,
    current_url: &str,
) -> Result<(Link, KeyChange), ManagerError> {
    if !s.url.is_empty() {
        s.url = clean_address(&s.url)?;
    }
    if s.enabled && s.url.is_empty() {
        return Err(ManagerError::Invalid("enter the transcode manager's address first"));
    }
    if s.mappings.len() > 256 {
        return Err(ManagerError::Invalid("too many libraries"));
    }
    if s.mappings.iter().any(|m| m.manager_id.len() > 256 || m.from.len() > 2048 || m.to.len() > 2048) {
        return Err(ManagerError::Invalid("that library setting is too long"));
    }
    if key.len() > 512 {
        return Err(ManagerError::Invalid("that API key is too long"));
    }
    let clear = clear || (key.is_empty() && s.url != current_url);
    s.key_set = false;
    let change = if clear && key.is_empty() {
        KeyChange::Clear
    } else if !key.is_empty() {
        KeyChange::Set(key.to_string())
    } else {
        KeyChange::Keep
    };
    Ok((s, change))
}

/// Which address a request goes to and with which key: given values for a try-out, else the saved ones; the saved key is
/// used only for the saved address.
pub fn credentials(saved: &Link, saved_key: &str, address: &str, key: &str) -> (String, String) {
    let addr = if address.is_empty() { saved.url.clone() } else { address.to_string() };
    let key = if key.is_empty() && clean_address(&addr).is_ok_and(|b| b == saved.url) {
        saved_key.to_string()
    } else {
        key.to_string()
    };
    (addr, key)
}

/// What a look at the transcode manager found, for the settings page.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Report {
    /// It answered.
    pub ok: bool,
    /// What went wrong.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// Its version.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub version: String,
    /// Its word for how it is.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub status: String,
    /// Its nodes.
    pub nodes: Vec<Node>,
    /// Its libraries.
    pub libraries: Vec<Library>,
}

/// Looks at the transcode manager: status, nodes and libraries. A failure of the last two leaves the first in place with the error.
pub async fn look(client: Result<Client, ManagerError>) -> Report {
    let mut r = Report::default();
    let c = match client {
        Ok(c) => c,
        Err(e) => {
            r.error = e.to_string();
            return r;
        }
    };
    match c.status().await {
        Ok(st) => (r.ok, r.version, r.status) = (true, st.version, st.status),
        Err(e) => {
            r.error = e.to_string();
            return r;
        }
    }
    match c.nodes().await {
        Ok(n) => r.nodes = n,
        Err(e) => r.error = e.to_string(),
    }
    match c.libraries().await {
        Ok(l) => r.libraries = l,
        Err(e) if r.error.is_empty() => r.error = e.to_string(),
        Err(_) => {}
    }
    r
}

/// A file of a library, for sending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendItem {
    /// The library's id for it.
    pub id: i64,
    /// Where it is.
    pub path: String,
    /// It is a video (not a disc image or a folder).
    pub video: bool,
}

/// Sends files, or asks for a scan (LIB2-121). With no `items` the transcode manager is asked to look through the library's first folder;
/// else the chosen files, named in the transcode manager's terms.
///
/// # Errors
/// A sentence for a person.
pub async fn send_to_manager(
    link: &Link,
    client: &Client,
    library_id: i64,
    first_folder: &str,
    all: &[SendItem],
    items: &[i64],
) -> Result<String, ManagerError> {
    if !link.enabled {
        return Err(ManagerError::Invalid("connect the transcode manager first"));
    }
    let m = link
        .mappings
        .iter()
        .rev()
        .find(|m| m.library_id == library_id && !m.manager_id.is_empty())
        .ok_or(ManagerError::Invalid("choose which of the transcode manager's libraries this one goes to first"))?;
    if items.is_empty() {
        let folder = translate(first_folder, &m.from, &m.to).unwrap_or_default();
        client.scan_library(&m.manager_id, &folder).await?;
        return Ok("The transcode manager has been asked to look through this library for files it hasn't seen.".into());
    }
    let (mut paths, mut skipped) = (Vec::new(), 0);
    for it in all.iter().filter(|it| items.contains(&it.id)) {
        match translate(&it.path, &m.from, &m.to) {
            Some(p) if it.video => paths.push(p),
            _ => skipped += 1,
        }
    }
    if paths.is_empty() {
        return Err(ManagerError::Invalid(
            "none of those files could be named in the transcode manager's terms. Check the folder names for this library",
        ));
    }
    client.send_files(&m.manager_id, &paths).await?;
    Ok(if skipped > 0 {
        format!(
            "Sent {} files to the transcode manager. {skipped} couldn't be named in the transcode manager's terms and were left out.",
            paths.len()
        )
    } else {
        format!("Sent {} files to the transcode manager.", paths.len())
    })
}

/// What the transcode manager's workers are doing: how many have a file, the average progress, and the first file's name and path.
pub fn activity(nodes: &[Node]) -> (usize, f64, String, String) {
    let (mut active, mut sum, mut item, mut path) = (0usize, 0.0, String::new(), String::new());
    for w in nodes.iter().flat_map(|n| &n.workers).filter(|w| !w.file.is_empty()) {
        active += 1;
        sum += w.percent;
        if item.is_empty() {
            path = w.file.clone();
            item = w.file.replace('\\', "/").rsplit('/').next().unwrap_or("").to_string();
        }
    }
    (active, if active > 0 { sum / active as f64 } else { 0.0 }, item, path)
}

/// "2 files on 1 node".
pub fn phase_words(active: usize, nodes: usize) -> String {
    format!(
        "{active} {} on {nodes} {}",
        if active == 1 { "file" } else { "files" },
        if nodes == 1 { "node" } else { "nodes" }
    )
}

/// What the follower wants the activity panel to show next.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Nothing changes.
    None,
    /// Show (start) this activity.
    Working {
        /// "2 files on 1 node".
        phase: String,
        /// Average progress.
        percent: f64,
        /// The first file's name.
        item: String,
        /// Its path.
        path: String,
    },
    /// End the activity with this result.
    Finished(&'static str),
}

/// Following what the transcode manager is doing (LIB2-122). Each poll's answer goes into [`Follower::step`]; how long to wait before the
/// next is [`Follower::wait`].
#[derive(Debug, Default)]
pub struct Follower {
    misses: u32,
    shown: bool,
}

impl Follower {
    /// A follower with nothing shown.
    pub fn new() -> Follower {
        Follower::default()
    }

    /// Takes one poll's answer.
    pub fn step(&mut self, answer: Result<&[Node], ()>) -> Event {
        match answer {
            Err(()) => {
                self.misses += 1;
                if self.misses == MISSES_BEFORE_GIVING_UP && self.shown {
                    self.shown = false;
                    return Event::Finished(
                        "The transcode manager stopped answering, so there's no telling what it's doing now.",
                    );
                }
                Event::None
            }
            Ok(nodes) => {
                self.misses = 0;
                let (active, percent, item, path) = activity(nodes);
                if active == 0 {
                    if self.shown {
                        self.shown = false;
                        return Event::Finished("The transcode manager finished what it was doing.");
                    }
                    return Event::None;
                }
                self.shown = true;
                Event::Working { phase: phase_words(active, nodes.len()), percent, item, path }
            }
        }
    }

    /// How long to wait before the next poll: two minutes, or twenty seconds while someone watches or the transcode manager is working.
    pub fn wait(&self, watchers: bool, over: Option<Duration>) -> Duration {
        over.unwrap_or(if watchers || self.shown { Duration::from_secs(20) } else { Duration::from_secs(120) })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// A transcode manager that answers from fixtures and remembers what it was asked.
    struct Fake {
        seen: Mutex<Vec<HttpRequest>>,
        answers: Mutex<Vec<(String, Result<HttpResponse, ()>)>>,
    }

    impl Fake {
        fn new(answers: Vec<(&str, u16, &str)>) -> Arc<Fake> {
            Arc::new(Fake {
                seen: Mutex::new(vec![]),
                answers: Mutex::new(
                    answers
                        .into_iter()
                        .map(|(p, s, b)| (p.to_string(), Ok(HttpResponse { status: s, body: b.as_bytes().to_vec() })))
                        .collect(),
                ),
            })
        }
    }

    impl Transport for Fake {
        fn send(&self, req: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, ()>> {
            let r = self
                .answers
                .lock()
                .unwrap()
                .iter()
                .find(|(p, _)| req.url.ends_with(p.as_str()))
                .map(|(_, a)| a.clone())
                .unwrap_or(Err(()));
            self.seen.lock().unwrap().push(req);
            Box::pin(async move { r })
        }
    }

    const NODES: &str = r#"{"n1":{"_id":"n1","nodeName":"Basement","nodePaused":false,"workers":{"w2":{"file":"/media/b.mkv","percentage":"50.5","mode":"transcode","fps":24},"w1":{"file":"","percentage":0,"workerType":"idle"}}},"n2":{"nodeName":"Attic","workers":{}}}"#;

    fn fixtures() -> Arc<Fake> {
        Fake::new(vec![
            ("/api/v2/status", 200, r#"{"status":"good","version":"2.30","os":"linux","uptime":99.5}"#),
            ("/api/v2/get-nodes", 200, NODES),
            (
                "/api/v2/cruddb",
                200,
                r#"[{"_id":"L2","name":"Shows","folder":"/media/shows"},{"_id":"L1","folder":"/media/films"}]"#,
            ),
            ("/api/v2/scan-files", 200, "{}"),
        ])
    }

    #[tokio::test]
    async fn the_client_reads_the_managers_answers() {
        let f = fixtures();
        let c = Client::new("manager.lan:8266/", "secret", f.clone()).unwrap();
        let st = c.status().await.unwrap();
        assert_eq!((st.status.as_str(), st.version.as_str(), st.uptime), ("good", "2.30", 99));
        let nodes = c.nodes().await.unwrap();
        assert_eq!(nodes.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["Attic", "Basement"]);
        let b = &nodes[1];
        assert_eq!(
            (b.workers[0].id.as_str(), b.workers[1].file.as_str(), b.workers[1].percent, b.workers[1].mode.as_str()),
            ("w1", "/media/b.mkv", 50.5, "transcode")
        );
        assert_eq!(b.workers[0].mode, "idle");
        let libs = c.libraries().await.unwrap();
        assert_eq!(
            libs.iter().map(|l| (l.id.as_str(), l.name.as_str())).collect::<Vec<_>>(),
            [("L1", "L1"), ("L2", "Shows")]
        );
        // The key travels in the header, and the address was cleaned.
        let seen = f.seen.lock().unwrap();
        assert!(seen.iter().all(|r| r.url.starts_with("http://manager.lan:8266/api/v2/")));
        assert!(seen.iter().all(|r| r.headers.contains(&("x-api-key".into(), "secret".into()))));
        let q = seen.iter().find(|r| r.url.ends_with("cruddb")).unwrap();
        assert_eq!(q.method, Method::Post);
        assert_eq!(
            serde_json::from_slice::<Value>(q.body.as_ref().unwrap()).unwrap()["data"]["collection"],
            "LibrarySettingsJSONDB"
        );
    }

    #[tokio::test]
    async fn scans_and_sends_use_the_right_modes() {
        let f = fixtures();
        let c = Client::new("http://manager:8266", "", f.clone()).unwrap();
        c.scan_library("L1", "/media/films").await.unwrap();
        c.send_files("L1", &["/media/a.mkv".into()]).await.unwrap();
        let seen = f.seen.lock().unwrap();
        let body = |i: usize| {
            serde_json::from_slice::<Value>(seen[i].body.as_ref().unwrap()).unwrap()["data"]["scanConfig"].clone()
        };
        assert_eq!(
            (body(0)["mode"].as_str(), body(0)["arrayOrPath"].as_str()),
            (Some("scanFindNew"), Some("/media/films"))
        );
        assert_eq!(
            (body(1)["mode"].as_str(), body(1)["arrayOrPath"][0].as_str()),
            (Some("scanFolderWatcher"), Some("/media/a.mkv"))
        );
        assert!(seen[0].headers.iter().all(|(k, _)| k != "x-api-key"), "no key set, none sent");
    }

    /// Port of TestProblems and TestRedirectsAreNotFollowedWithTheKey.
    #[tokio::test]
    async fn problems_are_named() {
        for (status, body, want) in [
            (401, "", ManagerError::Key),
            (403, "", ManagerError::Key),
            (404, "", ManagerError::NotManager),
            (500, "", ManagerError::Refused(500)),
            (302, "", ManagerError::Refused(302)),
            (200, "<html>", ManagerError::NotManager),
            (200, "{\"hello\":1}", ManagerError::NotManager),
        ] {
            let f = Fake::new(vec![("/api/v2/status", status, body)]);
            let c = Client::new("http://t:8266", "k", f).unwrap();
            assert_eq!(c.status().await.unwrap_err(), want, "{status} {body}");
        }
        let nothing = Fake::new(vec![]);
        assert_eq!(
            Client::new("http://t:8266", "k", nothing).unwrap().status().await.unwrap_err(),
            ManagerError::Unreachable
        );
        assert!(ManagerError::Unreachable.to_string().contains("8266"));
        // A 3xx is never followed: the client only ever makes the one request.
        let f = Fake::new(vec![("/api/v2/status", 307, "")]);
        let c = Client::new("http://t:8266", "k", f.clone()).unwrap();
        assert!(c.status().await.is_err());
        assert_eq!(f.seen.lock().unwrap().len(), 1);
    }

    /// Port of TestCleanAddress.
    #[test]
    fn addresses() {
        for (i, w) in [
            ("manager:8266", "http://manager:8266"),
            (" HTTPS://T.lan/ ", "https://t.lan"),
            ("http://10.0.0.5:8265/manager/", "http://10.0.0.5:8265/manager"),
            ("http://[fd00::5]:8266", "http://[fd00::5]:8266"),
        ] {
            assert_eq!(clean_address(i).unwrap(), w, "{i}");
        }
        for bad in [
            "",
            "ftp://x",
            "http://user:pw@host",
            "http://h?x=1",
            "http://h#f",
            "http://",
            "http://h:port",
            "file:///etc/passwd",
            &"a".repeat(600),
        ] {
            assert_eq!(clean_address(bad), Err(ManagerError::BadAddress), "{bad}");
        }
    }

    /// LIB2-123: private networks are allowed; link-local, multicast, unspecified and wrapped ones are not.
    #[tokio::test]
    async fn metadata_addresses_are_refused() {
        for ok in ["192.168.1.5", "10.0.0.2", "172.16.0.9", "127.0.0.1", "fd00::5", "2001:db8::1", "::1"] {
            assert!(dialable(ok.parse().unwrap()), "{ok}");
        }
        for bad in [
            "169.254.169.254",
            "169.254.0.1",
            "224.0.0.1",
            "0.0.0.0",
            "fe80::1",
            "ff02::1",
            "::",
            "64:ff9b::a9fe:a9fe",
            "2002:a9fe:a9fe::1",
            "::ffff:169.254.169.254",
        ] {
            assert!(!dialable(bad.parse().unwrap()), "{bad}");
        }
        let f = fixtures();
        for addr in ["http://169.254.169.254", "http://[fe80::1]:8266", "http://[64:ff9b::a9fe:a9fe]"] {
            let c = Client::new(addr, "k", f.clone()).unwrap();
            assert_eq!(c.status().await.unwrap_err(), ManagerError::Unreachable, "{addr}");
        }
        assert!(f.seen.lock().unwrap().is_empty(), "nothing was sent to them");
        assert!(Client::new("http://192.168.1.5:8266", "", f).is_ok());
    }

    /// Port of TestTranslate.
    #[test]
    fn translating_paths() {
        for (p, from, to, want) in [
            ("/srv/films/a.mkv", "/srv/films", "/media", "/media/a.mkv"),
            ("/srv/films/x/a.mkv", "/srv/films/", "/media/", "/media/x/a.mkv"),
            (r"D:\Films\a.mkv", "D:/Films", "/media", "/media/a.mkv"),
            ("/srv/films", "/srv/films", "/m", "/m"),
            ("/a/b.mkv", "", "", "/a/b.mkv"),
        ] {
            assert_eq!(translate(p, from, to).as_deref(), Some(want), "{p}");
        }
        assert_eq!(translate("/srv/filmsmore/a.mkv", "/srv/films", "/media"), None);
    }

    /// LIB2-120: settings checks, and the key follows the address.
    #[test]
    fn saving_settings() {
        let s = |url: &str, enabled| Link { enabled, url: url.into(), key_set: true, mappings: vec![] };
        let (got, key) = validate_link(s("manager:8266", true), "", false, "http://manager:8266").unwrap();
        assert_eq!((got.url.as_str(), got.key_set, key), ("http://manager:8266", false, KeyChange::Keep));
        let (_, key) = validate_link(s("other:8266", true), "", false, "http://manager:8266").unwrap();
        assert_eq!(key, KeyChange::Clear, "a new address forgets the old key");
        let (_, key) = validate_link(s("other:8266", true), "new", false, "http://manager:8266").unwrap();
        assert_eq!(key, KeyChange::Set("new".into()));
        assert_eq!(validate_link(s("manager", false), "", true, "http://manager").unwrap().1, KeyChange::Clear);
        assert!(validate_link(s("", true), "", false, "").is_err());
        assert!(validate_link(s("ftp://x", false), "", false, "").is_err());
        assert!(validate_link(s("manager", true), &"k".repeat(513), false, "").is_err());
        let mut many = s("manager", true);
        many.mappings = (0..257)
            .map(|i| Mapping { library_id: i, manager_id: "x".into(), from: String::new(), to: String::new() })
            .collect();
        assert!(validate_link(many, "", false, "").is_err());
        let mut long = s("manager", true);
        long.mappings =
            vec![Mapping { library_id: 1, manager_id: "x".repeat(257), from: String::new(), to: String::new() }];
        assert!(validate_link(long, "", false, "").is_err());
        // The saved key goes only to the saved address.
        let saved = Link { url: "http://manager:8266".into(), ..Link::default() };
        assert_eq!(credentials(&saved, "secret", "", ""), ("http://manager:8266".into(), "secret".into()));
        assert_eq!(credentials(&saved, "secret", "manager:8266", "").1, "secret");
        assert_eq!(credentials(&saved, "secret", "evil:80", "").1, "");
        assert_eq!(credentials(&saved, "secret", "evil:80", "typed").1, "typed");
        assert!(!serde_json::to_string(&saved).unwrap().contains("secret"));
    }

    #[tokio::test]
    async fn looking_and_sending() {
        let f = fixtures();
        let r = look(Client::new("manager:8266", "k", f.clone())).await;
        assert!(r.ok && r.version == "2.30" && r.nodes.len() == 2 && r.libraries.len() == 2 && r.error.is_empty());
        let r = look(Client::new("ftp://x", "", f.clone())).await;
        assert!(!r.ok && !r.error.is_empty() && r.nodes.is_empty());
        let down = look(Client::new("manager:8266", "", Fake::new(vec![]))).await;
        assert!(!down.ok && down.error.contains("nothing answered"));
        // Sending.
        let c = Client::new("manager:8266", "k", f.clone()).unwrap();
        let link = Link {
            enabled: true,
            url: "http://manager:8266".into(),
            key_set: true,
            mappings: vec![Mapping {
                library_id: 7,
                manager_id: "L1".into(),
                from: "/srv/films".into(),
                to: "/media".into(),
            }],
        };
        let all = vec![
            SendItem { id: 1, path: "/srv/films/a.mkv".into(), video: true },
            SendItem { id: 2, path: "/elsewhere/b.mkv".into(), video: true },
            SendItem { id: 3, path: "/srv/films/disc".into(), video: false },
        ];
        assert_eq!(
            send_to_manager(&link, &c, 7, "/srv/films", &all, &[1]).await.unwrap(),
            "Sent 1 files to the transcode manager."
        );
        assert!(
            send_to_manager(&link, &c, 7, "/srv/films", &all, &[1, 2, 3])
                .await
                .unwrap()
                .ends_with("2 couldn't be named in the transcode manager's terms and were left out.")
        );
        assert!(
            send_to_manager(&link, &c, 7, "/srv/films", &all, &[2])
                .await
                .unwrap_err()
                .to_string()
                .contains("none of those files")
        );
        assert!(
            send_to_manager(&link, &c, 7, "/srv/films", &all, &[]).await.unwrap().contains("look through this library")
        );
        assert!(
            send_to_manager(&link, &c, 8, "/x", &all, &[1])
                .await
                .unwrap_err()
                .to_string()
                .contains("choose which of the transcode manager's libraries")
        );
        let off = Link { enabled: false, ..link };
        assert!(
            send_to_manager(&off, &c, 7, "/x", &all, &[1])
                .await
                .unwrap_err()
                .to_string()
                .contains("connect the transcode manager first")
        );
        let seen = f.seen.lock().unwrap();
        let scan = seen
            .iter()
            .rev()
            .find(|r| {
                r.url.ends_with("scan-files")
                    && String::from_utf8_lossy(r.body.as_ref().unwrap()).contains("scanFindNew")
            })
            .unwrap();
        assert!(String::from_utf8_lossy(scan.body.as_ref().unwrap()).contains("/media"));
    }

    fn node(files: &[(&str, f64)]) -> Node {
        Node {
            id: "n".into(),
            name: "n".into(),
            paused: false,
            workers: files
                .iter()
                .map(|(f, p)| Worker {
                    id: "w".into(),
                    file: (*f).into(),
                    percent: *p,
                    mode: String::new(),
                    fps: 0.0,
                    eta: String::new(),
                })
                .collect(),
        }
    }

    /// LIB2-122: following the transcode manager: activity, polling rhythm, and giving up after three failed polls.
    #[test]
    fn following_manager() {
        let busy = [node(&[(r"D:\films\a.mkv", 20.0), ("", 0.0), ("/m/b.mkv", 60.0)])];
        assert_eq!(activity(&busy), (2, 40.0, "a.mkv".into(), r"D:\films\a.mkv".into()));
        assert_eq!(phase_words(1, 1), "1 file on 1 node");
        assert_eq!(phase_words(2, 3), "2 files on 3 nodes");
        assert_eq!(
            (REQUEST_TIMEOUT, MISSES_BEFORE_GIVING_UP),
            (Duration::from_secs(15), 3),
            "the request timeout and the misses"
        );
        let mut f = Follower::new();
        assert_eq!(f.wait(false, None), Duration::from_secs(120));
        assert_eq!(f.wait(true, None), Duration::from_secs(20));
        assert_eq!(f.wait(false, Some(Duration::from_millis(5))), Duration::from_millis(5));
        assert_eq!(f.step(Ok(&[node(&[("", 0.0)])])), Event::None);
        let Event::Working { phase, percent, item, .. } = f.step(Ok(&busy)) else { panic!("should be working") };
        assert_eq!((phase.as_str(), percent, item.as_str()), ("2 files on 1 node", 40.0, "a.mkv"));
        assert_eq!(f.wait(false, None), Duration::from_secs(20), "20 seconds while the transcode manager is working");
        // Two missed polls say nothing; a third says it stopped answering.
        assert_eq!(f.step(Err(())), Event::None);
        assert_eq!(f.step(Err(())), Event::None);
        assert_eq!(
            f.step(Err(())),
            Event::Finished("The transcode manager stopped answering, so there's no telling what it's doing now.")
        );
        assert_eq!(f.step(Err(())), Event::None);
        // A good poll resets the count; when the work ends it says so.
        f.step(Ok(&busy));
        f.step(Err(()));
        f.step(Ok(&busy));
        f.step(Err(()));
        assert_eq!(f.step(Err(())), Event::None, "the count started over");
        assert_eq!(
            f.step(Ok(&[node(&[("", 0.0)])])),
            Event::Finished("The transcode manager finished what it was doing.")
        );
        assert_eq!(f.step(Ok(&[])), Event::None);
    }
}
