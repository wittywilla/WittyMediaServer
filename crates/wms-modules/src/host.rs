// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The Host API, as modules call it. What isn't answered here yet answers that it isn't (RUST-SERVER.md, RS5).

use crate::{
    Actor, Came, Error, Inner, Running,
    data::{self, Failed, Schema},
    events, folders, scan_files,
    server_calls::account,
};
use axum::{
    body::Body,
    extract::Request,
    http::{HeaderMap, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, PoisonError, Weak},
};
use witty_api::{
    Problem,
    host::{
        ActivityPut, Allowed, AllowedRequest, AuditEntry, AuditPage, ContainerEngine, EmitEvent, EncoderList, Feature,
        FeatureAnswer, FeatureCall, Folder, FolderSpace, GetItemParams, GetStatsHistoryParams, GetStatsNowParams,
        Grant, Grants, HistoryPut, HostApi, HostInfo, Item, ItemFacets, ItemLocation, ItemPage, ItemPatch,
        ItemReaction, Libraries, Library, LibraryEntries, LibraryFileWritten, LibraryItemIds, LibraryNew,
        LibraryRename, LibraryScan, ListAuditParams, ListFacetsParams, ListFolderParams, ListItemsParams,
        ListStoreParams, NativeFile, NativePath, Notification, OpenSocketParams, PersonSettings, PictureMade, Places,
        PlayChange, PlayRoute, PlaySession, PlayStart, PlayingNow, Progress, PutLibraryFileParams, PutStoreParams,
        RatingValue, RatingsAllowed, RatingsAllowedRequest, ReadItemFileParams, ReadScanFileParams, RoomStart,
        RoomStarted, RoomSupport, RouteTicket, ScanStarted, Secret, ServerInfo, Settings, SettingsPut, StatsCatalog,
        StatsDrives, StatsHistory, StatsNow, StatsReport, StoreList, StorePut, StoreValue, TaskMade, TaskNew,
        TaskPatch, TicketRequest, Token, Tools, TranscodeLimits, TranscodeRequest, TranscodeStream, Users,
        VersionReport, WakePut,
    },
    module::{Person, PersonLimits},
};
use witty_hostkit::token::{self, Claims};

use crate::Changed;

/// What a module is told of someone's limits when it asks: the same as in the [`Person`] of a call for them, taken from
/// that, so the two can't differ. Every field is named, so that one the SDK adds later doesn't build until it is here.
fn limits_of(module: &str, person: Person) -> PersonLimits {
    // Seeing where photos were taken is no limit of age or kind: it is said of the person only.
    let Person {
        id: _,
        name: _,
        admin: _,
        profile: _,
        sees_places: _,
        limits,
        limited,
        max_age,
        kinds_off,
        channels_off,
    } = crate::told_to(module, person);
    PersonLimits { limits, limited, max_age, kinds_off, channels_off }
}

/// The Host API. It holds the modules only weakly, so they can go.
pub(crate) struct Api(pub(crate) Weak<Inner>);

/// Who calls, by their token.
pub(crate) struct Call {
    pub(crate) claims: Claims,
    /// The app session of the person the call acts for, when the host made the token for one of their requests.
    pub(crate) session: Option<i64>,
    /// How that request came, for whatever hears of it next.
    came: Came,
}

impl Call {
    pub(crate) fn of(claims: Claims, came: Came) -> Call {
        Call { claims, session: came.session, came }
    }

    /// How the request came that the call is made for: another process, or another module, is told the same.
    pub(crate) fn came(&self) -> Came {
        self.came.clone()
    }
}

impl std::ops::Deref for Call {
    type Target = Claims;

    fn deref(&self) -> &Claims {
        &self.claims
    }
}

tokio::task_local! {
    /// The token the call that is being answered came with.
    static TOKEN: String;
}

/// The token a request to the Host API brought.
pub(crate) fn token_of(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ")
}

/// The token of the call to the Host API that is being answered.
pub(crate) fn token_now() -> Option<String> {
    TOKEN.try_with(Clone::clone).ok()
}

/// Answers a call with its token at hand ([`TOKEN`]).
pub(crate) async fn with_token(r: Request, next: Next) -> Response {
    let token = token_of(r.headers()).unwrap_or_default().to_owned();
    TOKEN.scope(token, next.run(r)).await
}

fn gone() -> Problem {
    Problem::new(503, "WM5004", "The module is off", "the server is stopping")
}

impl Api {
    fn inner(&self) -> Result<Arc<Inner>, Problem> {
        self.0.upgrade().ok_or_else(gone)
    }

    /// The server's modules, and the one that calls.
    fn module(&self, c: &Claims) -> Result<(Arc<Inner>, Arc<Running>), Problem> {
        let inner = self.inner()?;
        let m = inner.module_of(c)?;
        Ok((inner, m))
    }
}

impl Inner {
    /// The module that calls, as it runs.
    pub(crate) fn module_of(&self, c: &Claims) -> Result<Arc<Running>, Problem> {
        let m = self.running.read().unwrap_or_else(PoisonError::into_inner).get(&c.module).cloned();
        m.ok_or_else(|| Problem::new(503, "WM5004", "The module is off", format!("{} is off", c.module)))
    }

    /// Changes a module's settings for the server, and tells it which changed. `by` is who changed them, when it wasn't
    /// the module itself.
    pub(crate) async fn set_settings(
        self: &Arc<Self>,
        id: &str,
        schema: Option<Arc<Schema>>,
        changed: BTreeMap<String, Value>,
        by: Option<Actor>,
    ) -> Result<(), Failed> {
        self.check_folders(schema.as_deref().map(|s| &s.0), &changed).await?;
        self.check_picture_hosts(id, schema.as_deref(), &changed).await?;
        let keys: Vec<String> = changed.keys().cloned().collect();
        let folders = schema.as_ref().is_some_and(|s| keys.iter().any(|k| folders::access(&s.0, k).is_some()));
        let module = id.to_owned();
        data::hide_secrets(schema.as_deref(), &changed);
        self.db.write(move |tx| data::set_settings(tx, &module, schema.as_deref(), &changed, by.as_ref())).await?;
        if !keys.is_empty() {
            self.tell(id, witty_api::host::events::SETTINGS_CHANGED, json!({ "keys": keys }));
            self.say(Changed::Settings { module: id.to_owned(), account: None });
        }
        if folders && self.launcher.is_some() {
            crate::Modules(self.clone()).start_again(id);
        }
        Ok(())
    }

    /// Checks the addresses that views load pictures from (`imageSettings`), and every address template: only a host on
    /// the internet may get into a view's content rules.
    async fn check_picture_hosts(
        self: &Arc<Self>,
        id: &str,
        schema: Option<&Schema>,
        changed: &BTreeMap<String, Value>,
    ) -> Result<(), Failed> {
        let given = |v: &Value| v.as_str().filter(|a| !a.trim().is_empty()).map(str::to_owned);
        let given: Vec<(&String, String)> = changed.iter().filter_map(|(k, v)| Some((k, given(v)?))).collect();
        if given.is_empty() {
            return Ok(());
        }
        let here = self.running.read().unwrap_or_else(PoisonError::into_inner).get(id).cloned();
        let named: Vec<String> = match here {
            Some(m) => image_settings(&m.manifest),
            None => {
                let asked = id.to_owned();
                let row = self.db.read(move |c| crate::rows(c, Some(&asked))).await?.pop();
                let Some(row) = row else { return Ok(()) };
                image_settings(&crate::Modules(self.clone()).manifest(id, &row.version)?)
            }
        };
        for (k, address) in given {
            let template = schema.is_some_and(|s| is_template(s, k));
            if !template && !named.contains(k) {
                continue;
            }
            if let Err(why) = witty_hostkit::egress::picture_hosts(&address, template).await {
                let why = format!("{k}: {address:?} {why}");
                return Err(Problem::new(400, "WM4057", "Pictures can't come from there", why)
                    .fix("Give the https address of a host on the internet, by its name.")
                    .into());
            }
        }
        Ok(())
    }

    /// What this server can do that not every one can, for a module that asks and for its views. Only what works: it
    /// casts nothing of a view's to another device, and has no share dialog to hand things to.
    pub(crate) async fn can(&self) -> Vec<String> {
        // Counted here: a module asks as it starts, which may be before the server is ready to answer.
        let count = self.db.read(|c| Ok::<_, Error>(c.query_row("SELECT count(*) FROM accounts", [], |r| r.get(0))?));
        let people: i64 = count.await.unwrap_or_else(|error| {
            tracing::warn!(%error, "how many people there are couldn't be read");
            0
        });
        (people > 1).then(|| "people".to_owned()).into_iter().collect()
    }

    /// Changes what a person set for themselves, and tells the module which changed.
    pub(crate) async fn set_person_settings(
        &self,
        id: &str,
        schema: Option<Arc<Schema>>,
        account: i64,
        changed: BTreeMap<String, Value>,
    ) -> Result<(), Failed> {
        let keys: Vec<String> = changed.keys().cloned().collect();
        let module = id.to_owned();
        data::hide_secrets(schema.as_deref(), &changed);
        let write = move |tx: &rusqlite::Transaction<'_>| {
            data::set_person_settings(tx, &module, schema.as_deref(), account, &changed)
        };
        self.db.write(write).await?;
        if !keys.is_empty() {
            self.tell(id, witty_api::host::events::SETTINGS_CHANGED, json!({ "keys": keys }));
            self.say(Changed::Settings { module: id.to_owned(), account: Some(account) });
        }
        Ok(())
    }
}

/// The settings that say where a module's views load pictures from.
fn image_settings(m: &witty_manifest::Manifest) -> Vec<String> {
    m.views.values().flat_map(|v| v.image_settings.iter().cloned()).collect()
}

/// Whether a setting holds an address template.
pub(crate) fn is_template(schema: &Schema, key: &str) -> bool {
    schema.0["properties"][key]["format"] == "address-template"
}

/// Reads a JSON file of the module's package.
pub(crate) fn read(dir: &Path, name: &str) -> Result<Value, Problem> {
    let text = std::fs::read_to_string(dir.join(name)).map_err(|e| Problem::mismatch(format!("{name}: {e}")))?;
    serde_json::from_str(&text).map_err(|e| Problem::mismatch(format!("{name}: {e}")))
}

impl HostApi for Api {
    type Ctx = Call;

    async fn hello(&self, Call { claims: c, .. }: Call) -> Result<HostInfo, Problem> {
        let inner = self.0.upgrade().ok_or_else(gone)?;
        Ok(HostInfo {
            can: inner.can().await,
            host: "WittyMediaServer".into(),
            version: inner.version.clone(),
            api: witty_schemas::API.into(),
            module: c.module,
            process: c.process,
            capabilities: c.capabilities,
        })
    }

    async fn renew_token(&self, Call { claims: c, .. }: Call) -> Result<Token, Problem> {
        let (token, expires) = self.0.upgrade().ok_or_else(gone)?.signer.mint(c, token::PROCESS);
        Ok(Token { token, expires })
    }

    async fn get_container_engine(&self, Call { claims: c, .. }: Call) -> Result<ContainerEngine, Problem> {
        let inner = self.0.upgrade().ok_or_else(gone)?;
        let m =
            inner.running.read().unwrap_or_else(PoisonError::into_inner).get(&c.module).cloned().ok_or_else(gone)?;
        let engines = m.manifest.permission("containers").map(|p| p.engines.clone()).unwrap_or_default();
        let found = witty_hostkit::containers::find(&engines).await;
        // Its box was made with the engine that answered then: it can't reach another one.
        if inner.launcher.is_some() && found.there && found.address != m.engine {
            let why = "The container engine started after the module did. Turn the module off and on again to use it.";
            return Ok(ContainerEngine { there: false, why: Some(why.into()), ..Default::default() });
        }
        Ok(found)
    }

    async fn grants(&self, Call { claims: c, .. }: Call) -> Result<Grants, Problem> {
        let inner = self.0.upgrade().ok_or_else(gone)?;
        let running =
            inner.running.read().unwrap_or_else(PoisonError::into_inner).get(&c.module).cloned().ok_or_else(gone)?;
        let one = |p: &witty_manifest::Permission| Grant {
            capability: p.capability.clone(),
            granted: c.capabilities.contains(&p.capability),
            hosts: p.hosts.clone(),
            programs: p.programs.clone(),
            devices: p.devices.clone(),
            images: p.images.clone(),
            features: p.features.clone(),
            // The ports the manifest asked for; an administrator moving them comes with RS5d.
            ports: p
                .ports
                .iter()
                .map(|r| witty_api::host::PortRange {
                    protocol: if r.protocol == "tcp" {
                        witty_api::host::PortRangeProtocol::Tcp
                    } else {
                        witty_api::host::PortRangeProtocol::Udp
                    },
                    from: i64::from(r.from),
                    to: i64::from(r.to),
                })
                .collect(),
        };
        Ok(Grants { grants: running.manifest.permissions.iter().map(one).collect() })
    }

    async fn list_libraries(&self, c: Call) -> Result<Libraries, Problem> {
        let server = self.inner()?.server().await?;
        let person = c.person.as_ref().map(|p| account(&p.id)).transpose()?;
        let mut libraries = server.libraries(person).await?;
        // One it holds has no folder of its own to show.
        let module = c.module.clone();
        let inner = self.inner()?;
        let held = inner.db.read(move |db| {
            let mut q = db.prepare_cached("SELECT library FROM module_libraries WHERE module = ?1")?;
            let held = q.query_map([module], |r| r.get::<_, i64>(0))?.collect::<Result<Vec<_>, _>>()?;
            Ok::<_, Failed>(held)
        });
        let held: Vec<String> = held.await?.iter().map(i64::to_string).collect();
        libraries.iter_mut().filter(|l| held.contains(&l.id)).for_each(|l| l.paths.clear());
        // Where they are is only for who may change them.
        if !c.capabilities.iter().any(|x| x == "library.write") {
            libraries.iter_mut().for_each(|l| l.paths.clear());
        }
        if let Some(scans) = self.inner()?.scans.get() {
            for l in &mut libraries {
                l.scanning = l.id.parse().is_ok_and(|id| scans.now(id).running);
            }
        }
        Ok(Libraries { libraries })
    }

    async fn list_users(&self, _: Call) -> Result<Users, Problem> {
        Ok(Users { users: self.inner()?.server().await?.users().await? })
    }

    async fn get_user_limits(&self, c: Call, id: String) -> Result<PersonLimits, Problem> {
        let inner = self.inner()?;
        // A call for someone may ask about nobody else. The limits are as they are now, not as when the call was made.
        inner.acting_for(&c, &id).await?;
        let person = inner.server().await?.person(account(&id)?).await?;
        Ok(limits_of(&c.claims.module, person))
    }

    async fn get_server(&self, _: Call) -> Result<ServerInfo, Problem> {
        self.inner()?.server().await?.info().await
    }

    async fn get_settings(&self, Call { claims: c, .. }: Call) -> Result<Settings, Problem> {
        let (inner, m) = self.module(&c)?;
        let person = c.person.as_ref().map(|p| account(&p.id)).transpose()?;
        let module = c.module;
        let schema = m.settings.clone();
        Ok(inner.db.read(move |db| data::settings(db, &module, schema.as_deref(), person)).await?)
    }

    async fn put_settings(&self, Call { claims: c, .. }: Call, b: SettingsPut) -> Result<(), Problem> {
        if c.person.as_ref().is_some_and(|p| !p.admin) {
            return Err(Problem::new(403, "WM2007", "This account may not do that", "putSettings"));
        }
        let (inner, m) = self.module(&c)?;
        // Its program may use the folders that are picked, so it can't pick them itself.
        let folder = |k: &&String| m.settings.as_ref().is_some_and(|s| folders::access(&s.0, k).is_some());
        if let Some(k) = b.values.keys().find(folder).filter(|_| c.person.is_none()) {
            let why = format!("{k} is a folder, which an administrator picks");
            return Err(Problem::new(403, "WM2007", "This account may not do that", why)
                .fix("Save it in a call an administrator makes."));
        }
        Ok(inner.set_settings(&c.module, m.settings.clone(), b.values, None).await?)
    }

    async fn put_my_settings(&self, Call { claims: c, .. }: Call, b: PersonSettings) -> Result<(), Problem> {
        let Some(person) = &c.person else {
            return Err(Problem::new(
                403,
                "WM4003",
                "No person",
                "putMySettings changes a person's own settings, and this call acts for nobody",
            )
            .fix("Call it with a person's token: from a route a person called, not from a job or an event."));
        };
        let (person, (inner, m)) = (account(&person.id)?, self.module(&c)?);
        Ok(inner.set_person_settings(&c.module, m.settings.clone(), person, b.values).await?)
    }

    async fn get_secret(&self, Call { claims: c, .. }: Call, name: String) -> Result<Secret, Problem> {
        let (inner, m) = self.module(&c)?;
        let (module, schema, asked) = (c.module, m.settings.clone(), name.clone());
        let value = inner.db.read(move |db| data::secret(db, &module, schema.as_deref(), &asked)).await?;
        Ok(Secret { name, value })
    }

    async fn list_store(&self, Call { claims: c, .. }: Call, q: ListStoreParams) -> Result<StoreList, Problem> {
        let inner = self.inner()?;
        let (prefix, cursor) = (q.prefix.unwrap_or_default(), q.cursor.unwrap_or_default());
        Ok(inner.db.read(move |db| data::list(db, &c.module, &prefix, &cursor)).await?)
    }

    async fn get_store(&self, Call { claims: c, .. }: Call, key: String) -> Result<StoreValue, Problem> {
        data::key_fits(&key)?;
        let inner = self.inner()?;
        Ok(inner.db.read(move |db| data::get(db, &c.module, &key)).await?)
    }

    async fn put_store(
        &self,
        Call { claims: c, .. }: Call,
        key: String,
        q: PutStoreParams,
        b: StorePut,
    ) -> Result<StoreValue, Problem> {
        data::key_fits(&key)?;
        let inner = self.inner()?;
        Ok(inner.db.write(move |tx| data::put(tx, &c.module, &key, q.if_match.as_deref(), &b.value)).await?)
    }

    async fn delete_store(&self, Call { claims: c, .. }: Call, key: String) -> Result<(), Problem> {
        data::key_fits(&key)?;
        let inner = self.inner()?;
        Ok(inner.db.write(move |tx| data::delete(tx, &c.module, &key)).await?)
    }

    async fn notify(&self, Call { claims: c, .. }: Call, b: Notification) -> Result<(), Problem> {
        let (inner, m) = self.module(&c)?;
        if !m.manifest.declares.notify_kinds.iter().any(|k| k.id == b.kind) {
            return Err(Problem::mismatch(format!("witty.json's declares.notifyKinds has no {}", b.kind)));
        }
        if b.title.trim().is_empty() {
            return Err(Problem::missing("title"));
        }
        // Nobody named is the administrators.
        let to =
            if b.to.is_empty() { inner.db.read(|c| Ok::<_, Failed>(crate::administrators(c)?)).await? } else { b.to };
        // The module's own words, which the server has no translation of.
        let theirs = |text: &str| wms_words::isolate(&wms_words::plain(text.trim()));
        // A module that records says so by the name of the server's own kind, so that a person chooses once.
        // One that failed has a kind of its own, as it may come over a film.
        let kind = match b.kind.as_str() {
            "recording" | "recording-failed" => wms_notify::Kind::Recordings,
            _ => wms_notify::Kind::Messages,
        };
        let mut note = wms_notify::Note::new(kind, theirs(&b.title));
        note.body = theirs(&b.body.unwrap_or_default());
        note.urgent = b.kind == "recording-failed";
        // A page of the module's own.
        note.link = b.link.map(|l| format!("/modules/{}/{}", c.module, l.trim_start_matches('/'))).unwrap_or_default();
        inner.notes.send(&to, note, "").await.map_err(|e| {
            tracing::error!(module = c.module, error = %e, "a module's notification couldn't be kept");
            Problem::new(500, "WM5010", "The host couldn't keep it", "the server's notifications failed")
        })?;
        Ok(())
    }

    async fn job_progress(&self, Call { claims: c, .. }: Call, b: Progress) -> Result<(), Problem> {
        let inner = self.inner()?;
        if b.done.is_some_and(|d| !(0.0..=1.0).contains(&d)) {
            return Err(Problem::mismatch("done is from 0 to 1"));
        }
        let report = {
            let runs = inner.runs.lock().unwrap_or_else(PoisonError::into_inner);
            runs.get(&b.run).filter(|r| r.module == c.module).map(|r| r.report.clone())
        };
        let report = report.ok_or_else(|| {
            Problem::new(404, "WM4001", "It isn't there", format!("there is no job run {:?} going on", b.run))
        })?;
        report(b.done, b.note);
        Ok(())
    }

    async fn emit_event(&self, Call { claims: c, .. }: Call, b: EmitEvent) -> Result<(), Problem> {
        let (inner, m) = self.module(&c)?;
        // One of the module's own events, <module>.<type>; or one of the contract of a feature it provides, which
        // goes out as <feature>.<type>.
        let (kind, schema) = match m.manifest.events.emit.iter().find(|e| e.r#type == b.r#type) {
            Some(declared) => (format!("{}.{}", m.manifest.id, b.r#type), read(&m.dir, &declared.schema)?),
            None => {
                let mut found = None;
                for p in &m.manifest.provides {
                    if let Some(s) = witty_schemas::feature_event(&read(&m.dir, &p.contract)?, &b.r#type) {
                        found = Some((format!("{}.{}", p.name, b.r#type), s.clone()));
                        break;
                    }
                }
                found.ok_or_else(|| {
                    Problem::mismatch(format!(
                        "witty.json's events.emit has no {}, and no feature the module provides has that event",
                        b.r#type
                    ))
                })?
            }
        };
        let v = witty_schemas::compile(&schema).map_err(Problem::mismatch)?;
        if let Some(w) = witty_schemas::mismatches(&v, &b.data).first() {
            return Err(Problem::mismatch(format!("the event's data{}: {}", w.pointer, w.message)));
        }
        inner.broadcast(&events::event(&m.manifest.id, kind, b.data));
        Ok(())
    }

    async fn get_item(&self, c: Call, id: String, q: GetItemParams) -> Result<Item, Problem> {
        self.inner()?.get_item_watched(&c, &id, q.detail == Some(true), q.watched_by.as_deref()).await
    }

    async fn read_scan_file(
        &self,
        Call { claims: c, .. }: Call,
        _: HeaderMap,
        q: ReadScanFileParams,
    ) -> Result<Response, Problem> {
        let (from, to) = scan_files::range(&q.range)?;
        let allowed = self.inner()?.scan_files.allowed(&c.module, &q.library, &q.path);
        let allowed = allowed.ok_or_else(|| scan_files::missing(&q.path))?;
        // A share that hangs keeps a thread waiting, never the server.
        let part = tokio::task::spawn_blocking(move || allowed.read(from, to)).await;
        let part = part.map_err(|e| Problem::new(500, "WM3004", "Something went wrong", e.to_string()))??;
        let last = part.from + part.bytes.len() as u64 - 1;
        let kind = (header::CONTENT_TYPE, "application/octet-stream".to_owned());
        let range = (header::CONTENT_RANGE, format!("bytes {}-{last}/{}", part.from, part.size));
        Ok((StatusCode::PARTIAL_CONTENT, [kind, range], part.bytes).into_response())
    }

    async fn transcode(&self, c: Call, b: TranscodeRequest) -> Result<TranscodeStream, Problem> {
        let inner = self.inner()?;
        // Not what a playout lists: each of those is asked about when it comes on, and may be hours away.
        let items = b.item.clone().into_iter().collect();
        let made = inner.transcode(&c, b).await?;
        // A still has no session, and its address says which it is.
        let still = made.url.strip_suffix(crate::STILL).and_then(|u| u.trim_end_matches('/').rsplit('/').next());
        // What the module was asked for when it started this may be turned off while someone watches.
        if let (Some(id), Some(token)) = (made.session.as_deref().or(still), token_now()) {
            inner.stream_made(id, &token, items);
            inner.judged(&c, id).await?;
        }
        Ok(made)
    }

    async fn get_transcode(&self, c: Call, session: String) -> Result<(), Problem> {
        self.inner()?.runs(&c, &session)
    }

    async fn end_transcode(&self, c: Call, session: String) -> Result<(), Problem> {
        self.inner()?.end_transcode(&c, &session).await
    }

    async fn change_transcode(&self, c: Call, session: String, b: TranscodeLimits) -> Result<(), Problem> {
        let inner = self.inner()?;
        // Whoever comes to watch is held to the part of the module they came through, as whoever started it is.
        if inner.change_transcode(&c, &session, &b).await?
            && let Some(token) = token_now()
        {
            inner.stream_made(&session, &token, Vec::new());
            inner.judged(&c, &session).await?;
        }
        Ok(())
    }

    async fn get_feature(&self, c: Call, name: String) -> Result<Feature, Problem> {
        self.inner()?.get_feature(&c, name)
    }

    async fn call_feature(
        &self,
        c: Call,
        name: String,
        call: String,
        b: FeatureCall,
    ) -> Result<FeatureAnswer, Problem> {
        self.inner()?.call_feature(&c, &name, &call, &b).await
    }

    async fn list_tools(&self, c: Call) -> Result<Tools, Problem> {
        self.inner()?.list_tools(&c).await
    }

    async fn verify_native(&self, c: Call, b: NativeFile) -> Result<NativePath, Problem> {
        Ok(NativePath { path: self.inner()?.verify_native(&c, b.file).await? })
    }

    async fn remove_native(&self, c: Call, name: String) -> Result<(), Problem> {
        self.inner()?.remove_native(&c, name).await
    }

    async fn get_room_support(&self, _: Call) -> Result<RoomSupport, Problem> {
        Ok(self.inner()?.room_support().await)
    }

    async fn start_room(&self, c: Call, b: RoomStart) -> Result<RoomStarted, Problem> {
        self.inner()?.start_room(&c, b).await
    }

    async fn stop_room(&self, c: Call, id: String) -> Result<(), Problem> {
        self.inner()?.stop_room(&c, &id).await
    }

    async fn create_ticket(&self, c: Call, b: TicketRequest) -> Result<RouteTicket, Problem> {
        self.inner()?.create_ticket(&c, b).await
    }

    async fn open_socket(
        &self,
        c: Call,
        operation: String,
        q: OpenSocketParams,
        upgrade: axum::extract::ws::WebSocketUpgrade,
    ) -> Result<Response, Problem> {
        self.inner()?.open_socket(&c, &operation, q.witty_socket.as_deref(), upgrade).await
    }

    async fn put_wake(&self, c: Call, key: String, b: WakePut) -> Result<(), Problem> {
        self.inner()?.put_wake(&c, key, b).await
    }

    async fn delete_wake(&self, c: Call, key: String) -> Result<(), Problem> {
        self.inner()?.delete_wake(&c, key).await
    }

    async fn get_activity(&self, _: Call) -> Result<PlayingNow, Problem> {
        let playing = self.inner()?.server().await?.playing();
        Ok(PlayingNow { playing: i64::try_from(playing).unwrap_or(i64::MAX) })
    }

    async fn put_activity(&self, c: Call, key: String, b: ActivityPut) -> Result<(), Problem> {
        self.inner()?.put_activity(&c, key, b).await
    }

    async fn delete_activity(&self, c: Call, key: String) -> Result<(), Problem> {
        self.inner()?.delete_activity(&c, key);
        Ok(())
    }

    async fn add_audit(&self, c: Call, b: AuditEntry) -> Result<(), Problem> {
        self.inner()?.add_audit(&c, b).await
    }

    async fn list_audit(&self, c: Call, q: ListAuditParams) -> Result<AuditPage, Problem> {
        self.inner()?.list_audit(&c, q).await
    }

    async fn items_allowed(&self, c: Call, b: AllowedRequest) -> Result<Allowed, Problem> {
        self.inner()?.items_allowed(&c, b).await
    }

    async fn ratings_allowed(&self, c: Call, b: RatingsAllowedRequest) -> Result<RatingsAllowed, Problem> {
        self.inner()?.ratings_allowed(&c, b).await
    }

    async fn list_places(&self, c: Call) -> Result<Places, Problem> {
        self.inner()?.list_places(&c).await
    }

    async fn list_folder(&self, c: Call, q: ListFolderParams) -> Result<Folder, Problem> {
        self.inner()?.list_folder(&c, q).await
    }

    async fn get_folder_space(&self, c: Call, setting: String) -> Result<FolderSpace, Problem> {
        self.inner()?.folder_space(&c, setting).await
    }

    async fn start_session(&self, c: Call, b: PlayStart) -> Result<PlaySession, Problem> {
        self.inner()?.start_session(&c, b).await
    }

    async fn change_session(&self, c: Call, id: String, b: PlayChange) -> Result<(), Problem> {
        self.inner()?.change_session(&c, &id, &b)
    }

    async fn end_session(&self, c: Call, id: String) -> Result<(), Problem> {
        self.inner()?.end_session(&c, &id)
    }

    async fn get_stats_catalog(&self, c: Call) -> Result<StatsCatalog, Problem> {
        self.inner()?.stats_catalog(&c).await
    }

    async fn get_stats_now(&self, c: Call, q: GetStatsNowParams) -> Result<StatsNow, Problem> {
        self.inner()?.stats_now(&c, q.sections).await
    }

    async fn get_stats_history(&self, c: Call, q: GetStatsHistoryParams) -> Result<StatsHistory, Problem> {
        self.inner()?.stats_history(&c, q.range, q.series).await
    }

    async fn get_stats_drives(&self, c: Call) -> Result<StatsDrives, Problem> {
        self.inner()?.stats_drives(&c).await
    }

    async fn get_stats_report(&self, c: Call) -> Result<StatsReport, Problem> {
        self.inner()?.stats_report(&c).await
    }

    async fn list_items(&self, c: Call, q: ListItemsParams) -> Result<ItemPage, Problem> {
        self.inner()?.list_items(&c, q).await
    }

    async fn list_facets(&self, c: Call, q: ListFacetsParams) -> Result<ItemFacets, Problem> {
        self.inner()?.list_facets(&c, q).await
    }

    async fn read_upload(&self, c: Call, headers: HeaderMap, id: String) -> Result<Response, Problem> {
        self.inner()?.read_upload(&c, &headers, &id).await
    }

    async fn put_item_reaction(&self, c: Call, id: String, b: ItemReaction) -> Result<(), Problem> {
        self.inner()?.put_item_reaction(&c, &id, b.value).await
    }

    async fn update_item(&self, c: Call, id: String, b: ItemPatch) -> Result<Item, Problem> {
        self.inner()?.update_item(&c, &id, b).await
    }

    async fn delete_item(&self, c: Call, id: String) -> Result<(), Problem> {
        self.inner()?.delete_item(&c, &id).await
    }

    async fn set_play_route(&self, c: Call, id: String, b: PlayRoute) -> Result<(), Problem> {
        self.inner()?.set_play_route(&c, &id, b.route).await
    }

    async fn put_history(&self, c: Call, item: String, b: HistoryPut) -> Result<(), Problem> {
        self.inner()?.put_history(&c, item, b).await
    }

    async fn rescan_library(&self, c: Call, id: String) -> Result<ScanStarted, Problem> {
        self.inner()?.rescan_library(&c, &id).await
    }

    async fn get_library_scan(&self, c: Call, id: String) -> Result<LibraryScan, Problem> {
        self.inner()?.library_scan(&c, &id).await
    }

    async fn cancel_library_scan(&self, c: Call, id: String) -> Result<(), Problem> {
        self.inner()?.cancel_library_scan(&c, &id).await
    }

    async fn create_library(&self, c: Call, b: LibraryNew) -> Result<Library, Problem> {
        self.inner()?.create_library(&c, b).await
    }

    async fn rename_library(&self, c: Call, id: String, b: LibraryRename) -> Result<Library, Problem> {
        self.inner()?.rename_library(&c, id, &b.name).await
    }

    async fn delete_library(&self, c: Call, id: String) -> Result<(), Problem> {
        self.inner()?.delete_library(&c, id).await
    }

    async fn put_library_items(&self, c: Call, id: String, b: LibraryEntries) -> Result<LibraryItemIds, Problem> {
        self.inner()?.put_library_items(&c, id, b).await
    }

    async fn put_item_picture(
        &self,
        c: Call,
        headers: HeaderMap,
        id: String,
        kind: String,
        data: Vec<u8>,
    ) -> Result<PictureMade, Problem> {
        self.inner()?.put_item_picture(&c, &headers, id, kind, data).await
    }

    async fn delete_item_picture(&self, c: Call, id: String, kind: String) -> Result<(), Problem> {
        self.inner()?.delete_item_picture(&c, id, kind).await
    }

    async fn get_picture(&self, c: Call, headers: HeaderMap, id: String) -> Result<Response, Problem> {
        self.inner()?.get_picture(&c, &headers, &id).await
    }

    async fn read_item_file(
        &self,
        c: Call,
        headers: HeaderMap,
        id: String,
        index: i64,
        q: ReadItemFileParams,
    ) -> Result<Response, Problem> {
        self.inner()?.read_item_file(&c, &headers, &id, index, q.path).await
    }

    async fn report_version(&self, c: Call, b: VersionReport) -> Result<(), Problem> {
        self.inner()?.report_version(&c, b).await
    }

    async fn put_library_file(
        &self,
        c: Call,
        headers: HeaderMap,
        id: String,
        path: String,
        q: PutLibraryFileParams,
        data: Body,
    ) -> Result<(u16, LibraryFileWritten), Problem> {
        let rating = match (q.rating_system, q.rating) {
            (Some(system), Some(value)) => {
                let mut r = RatingValue { system, value };
                crate::library_calls::check_rating(&mut r).map_err(Problem::mismatch)?;
                Some(r)
            }
            (None, None) => None,
            _ => return Err(Problem::mismatch("ratingSystem and rating go together")),
        };
        self.inner()?.put_library_file(&c, &headers, &id, &path, rating, data).await
    }

    async fn delete_library_file(&self, c: Call, id: String, path: String) -> Result<(), Problem> {
        self.inner()?.delete_library_file(&c, &id, &path).await
    }

    async fn create_task(&self, c: Call, b: TaskNew) -> Result<TaskMade, Problem> {
        self.inner()?.create_task(&c, b).await
    }

    async fn patch_task(&self, c: Call, id: String, b: TaskPatch) -> Result<(), Problem> {
        self.inner()?.patch_task(&c, &id, b).await
    }

    async fn write_beside(
        &self,
        c: Call,
        _: HeaderMap,
        id: String,
        name: String,
        data: Vec<u8>,
    ) -> Result<(), Problem> {
        self.inner()?.write_beside(&c, id, name, data).await
    }

    async fn read_beside(&self, c: Call, _: HeaderMap, id: String, name: String) -> Result<Response, Problem> {
        self.inner()?.read_beside(&c, id, name).await
    }

    async fn delete_beside(&self, c: Call, id: String, name: String) -> Result<(), Problem> {
        self.inner()?.delete_beside(&c, id, name).await
    }

    async fn get_item_location(&self, c: Call, id: String) -> Result<ItemLocation, Problem> {
        self.inner()?.item_location(&c, id).await
    }

    async fn get_encoders(&self, _: Call) -> Result<EncoderList, Problem> {
        self.inner()?.encoders()
    }
}

#[cfg(test)]
mod tests {
    use super::{Person, limits_of};
    use serde_json::json;

    #[test]
    fn someones_limits_are_told_as_in_their_person() {
        let off = ["wittytv.live-tv".to_owned(), "other.shop".to_owned()];
        let kim = Person { limits: off.into(), limited: true, max_age: Some(7), ..Default::default() };
        let told = serde_json::to_value(limits_of("wittytv", kim)).expect("json");
        assert_eq!((&told["limits"], &told["maxAge"]), (&json!(["wittytv.live-tv"]), &json!(7)));
        assert_eq!(told["limited"], json!(true));
    }
}
