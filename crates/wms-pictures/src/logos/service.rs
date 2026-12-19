// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The service: the consent gate, the queue of names to look for, the runs after each scan and at start, an
//! administrator's own versions, and the redraw when the matte version changes.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{
    CONSENT_VERSION, Clock, Drawing, Found, Logo, LogoCandidate, LogoDir, LogoError, LogoKind, LogoSource, LogoStatus,
    LogoStore, LogoVariants, MATTE_VERSION, SETTING_CONSENT, SETTING_CONSENT_AT, SETTING_MATTE_VERSION, SOURCE_OWNER,
    brand_key, clean_brand_name, make_variants, with_clear_margin,
};

/// What the owner decided about downloads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Consent {
    /// Agreed to the current wording.
    Yes,
    /// Declined.
    No,
    /// Not asked yet (or the wording changed, and they are to be asked again).
    #[serde(rename = "")]
    Unasked,
}

/// One thing asked about in a lookup.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogoRef {
    /// `studio`, `network` or `platform`.
    pub kind: String,
    /// The name.
    pub name: String,
}

/// What one run of the queue did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkReport {
    /// How many names were looked for.
    pub looked_up: usize,
    /// If the source could not be reached: the name it stopped at, and why. The next scan or lookup starts again.
    pub stopped: Option<(String, String)>,
}

const VARIANT_NAMES: [&str; 2] = ["white", "dark"];

/// The logo service.
pub struct Logos<S, R, C> {
    store: S,
    dir: LogoDir,
    source: R,
    clock: C,
    gap: Duration,
    running: AtomicBool,
    again: AtomicBool,
    me: Weak<Self>,
}

impl<S, R, C> std::fmt::Debug for Logos<S, R, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Logos").field("dir", &self.dir).finish_non_exhaustive()
    }
}

/// Clears the running mark however a run ends, even by a panic.
struct Running<'a>(&'a AtomicBool);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl<S: LogoStore, R: LogoSource, C: Clock> Logos<S, R, C> {
    /// The service over a store, a folder for the pictures, a source (use [`super::NoSource`] for none) and a
    /// clock. `gap` is the pause between lookups, so a first run over a big library asks gently (a second is
    /// usual).
    pub fn new(store: S, dir: LogoDir, source: R, clock: C, gap: Duration) -> Arc<Self> {
        Arc::new_cyclic(|me| Logos {
            store,
            dir,
            source,
            clock,
            gap,
            running: AtomicBool::new(false),
            again: AtomicBool::new(false),
            me: me.clone(),
        })
    }

    /// The store.
    pub fn store(&self) -> &S {
        &self.store
    }

    /// The folder the pictures are in.
    pub fn dir(&self) -> &LogoDir {
        &self.dir
    }

    fn now(&self) -> i64 {
        self.clock.now_ms() / 1000
    }

    // ---------------------------------------------------------------------------------------------------------
    // Consent
    // ---------------------------------------------------------------------------------------------------------

    /// What the owner decided.
    pub async fn consent(&self) -> Result<Consent, LogoError> {
        Ok(match self.store.setting(SETTING_CONSENT).await?.as_deref() {
            Some(v) if v == CONSENT_VERSION => Consent::Yes,
            Some("0") => Consent::No,
            _ => Consent::Unasked,
        })
    }

    async fn downloads_allowed(&self) -> bool {
        self.consent().await.is_ok_and(|c| c == Consent::Yes)
    }

    /// Records the owner's answer. Agreeing starts the downloads; declining stops them, and drops what was
    /// downloaded when asked to. A logo the owner uploaded is theirs, and stays.
    pub async fn set_consent(&self, accepted: bool, remove_downloaded: bool) -> Result<(), LogoError> {
        let v = if accepted { CONSENT_VERSION } else { "0" };
        self.store.set_setting(SETTING_CONSENT, v).await?;
        self.store.set_setting(SETTING_CONSENT_AT, &self.now().to_string()).await?;
        if accepted {
            // What was given up on while declined can be looked for now.
            self.store.reopen_given_up().await?;
            self.kick();
            return Ok(());
        }
        if remove_downloaded {
            self.forget_downloaded(None).await?;
        }
        Ok(())
    }

    /// Drops every logo that was downloaded, files and all, and says how many. Each is looked for again, as on a
    /// new server. A logo the owner uploaded is theirs, and stays, as does their choice of the name alone. Only
    /// one kind with `Some`.
    pub async fn forget_downloaded(&self, kind: Option<LogoKind>) -> Result<usize, LogoError> {
        let files = self.store.forget_downloaded(kind).await?;
        for f in &files {
            self.dir.remove_files(f);
        }
        Ok(files.len())
    }

    // ---------------------------------------------------------------------------------------------------------
    // Rows
    // ---------------------------------------------------------------------------------------------------------

    /// One row.
    pub async fn by_id(&self, id: i64) -> Result<Logo, LogoError> {
        self.store.by_id(id).await?.ok_or(LogoError::NotFound)
    }

    /// The row for a name, or `None` if nobody has asked about it.
    pub async fn logo_for(&self, kind: LogoKind, name: &str) -> Result<Option<Logo>, LogoError> {
        self.store.by_key(kind, &brand_key(name)).await
    }

    /// Makes sure a name has a row, so the service looks for it. This is what other parts of the server call when
    /// they find a studio or a network. It contacts nobody by itself.
    pub async fn ensure(&self, kind: LogoKind, name: &str) -> Result<Logo, LogoError> {
        let name = clean_brand_name(name);
        let key = brand_key(&name);
        if key.is_empty() {
            return Err(LogoError::Invalid("not a name".into()));
        }
        self.store.ensure(kind, &key, &name).await
    }

    /// Answers for many names at once, in the order asked. `create` says the asker may add names nobody has asked
    /// about yet. A name without a row still gets an answer, with no id and no picture. A name of a kind the
    /// service does not know, or with no name in it, is left out.
    pub async fn lookup(&self, refs: &[LogoRef], create: bool) -> Result<Vec<Logo>, LogoError> {
        let mut out = Vec::with_capacity(refs.len());
        let mut added = false;
        for r in refs {
            let name = clean_brand_name(&r.name);
            let Some(kind) = LogoKind::parse(&r.kind) else { continue };
            if brand_key(&name).is_empty() {
                continue;
            }
            let mut g = self.logo_for(kind, &name).await?;
            if g.is_none() && create {
                g = Some(self.ensure(kind, &name).await?);
                added = true;
            }
            out.push(match g {
                // As this screen wrote it.
                Some(g) => Logo { name, ..g },
                None => Logo::blank(kind, &name),
            });
        }
        if added {
            self.kick();
        }
        Ok(out)
    }

    /// A page of the names the service knows, for an administrator to find one, and how many there are in all.
    /// `query` is words from the name. `limit` is 1 to 200 (100 otherwise).
    pub async fn list(
        &self,
        kind: Option<LogoKind>,
        query: &str,
        limit: usize,
        offset: usize,
    ) -> Result<(Vec<Logo>, usize), LogoError> {
        let limit = if (1..=200).contains(&limit) { limit } else { 100 };
        self.store.list(kind, &brand_key(query), limit, offset).await
    }

    /// Where every downloaded logo came from: its source, licence and author, which is what the licences of those
    /// files ask for.
    pub async fn credits(&self) -> Result<Vec<Logo>, LogoError> {
        self.store.credits().await
    }

    /// How far the service has got: how many rows are in each status.
    pub async fn counts(&self) -> Result<Vec<(LogoStatus, usize)>, LogoError> {
        self.store.counts().await
    }

    /// The logos of one kind already downloaded here (not uploaded), to reuse for another name without asking a
    /// source again: a studio's logo for its other name, say.
    pub async fn downloaded(&self, kind: LogoKind, except: i64) -> Result<Vec<Logo>, LogoError> {
        self.store.downloaded(kind, except).await
    }

    // ---------------------------------------------------------------------------------------------------------
    // Looking for logos
    // ---------------------------------------------------------------------------------------------------------

    /// Starts looking for what is pending, if the owner agreed. It returns at once. A kick while a run is going
    /// makes that run look again when it ends. Does nothing without a source or outside a runtime.
    pub fn kick(&self) {
        if !self.source.available() {
            return;
        }
        let Some(me) = self.me.upgrade() else { return };
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        self.again.store(true, Ordering::SeqCst);
        if self.running.swap(true, Ordering::SeqCst) {
            return;
        }
        runtime.spawn(async move {
            let _running = Running(&me.running);
            while me.again.swap(false, Ordering::SeqCst) {
                let report = me.work().await;
                if let Some((name, why)) = report.stopped {
                    tracing::warn!(name, why, "could not look for a logo");
                }
            }
        });
    }

    /// Whether a run is going.
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    /// The run after each scan: looks for the names the scan found.
    pub fn after_scan(&self) {
        self.kick();
    }

    /// The run at start: logos kept before the pictures were drawn a better way are drawn again, and the names
    /// that are pending are looked for. Returns at once.
    pub fn at_start(&self) {
        let Some(me) = self.me.upgrade() else { return };
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        runtime.spawn(async move {
            if let Err(error) = me.remake_variants().await {
                tracing::warn!(%error, "could not redraw the kept logos");
            }
            me.kick();
        });
    }

    /// Looks for every pending name, one after another with a pause between, until none is left, the owner has not
    /// agreed, or the source cannot be reached. What [`Logos::kick`] runs.
    pub async fn work(&self) -> WorkReport {
        let mut report = WorkReport::default();
        loop {
            if !self.downloads_allowed().await {
                return report;
            }
            let Ok(Some(g)) = self.store.next_pending().await else { return report };
            if let Err(e) = self.look_for(&g).await {
                // The source may be away. Stop here: the next scan or lookup starts again.
                let _ = self.store.mark_tried(g.id, None, self.now()).await;
                report.stopped = Some((g.name, e.to_string()));
                return report;
            }
            report.looked_up += 1;
            self.clock.sleep(self.gap).await;
        }
    }

    async fn look_for(&self, g: &Logo) -> Result<(), LogoError> {
        tokio::time::timeout(Duration::from_secs(60), self.look_for_inner(g))
            .await
            .unwrap_or_else(|_| Err(LogoError::Source("the source took too long".into())))
    }

    async fn look_for_inner(&self, g: &Logo) -> Result<(), LogoError> {
        for c in self.source.find(g.kind, &g.name).await? {
            if !c.exact {
                continue; // close isn't good enough to put on a title by itself: choosing offers these
            }
            let mut g = g.clone();
            match self.use_candidate(&mut g, &c).await {
                Ok(()) => return Ok(()),
                Err(error) => tracing::debug!(name = g.name, file = c.source_id, %error, "a logo couldn't be used"),
            }
        }
        self.store.mark_tried(g.id, Some(LogoStatus::None), self.now()).await
    }

    /// What a source has for a logo, for someone choosing by hand. Needs the owner's agreement.
    pub async fn candidates(&self, g: &Logo, query: &str) -> Result<Vec<LogoCandidate>, LogoError> {
        if !self.downloads_allowed().await {
            return Err(LogoError::NotAgreed);
        }
        let query = clean_brand_name(query);
        let query = if query.is_empty() { g.name.as_str() } else { query.as_str() };
        self.source.find(g.kind, query).await
    }

    /// Makes another downloaded logo of the same kind this one too, with its source, licence and credit, so the
    /// credits still say where it came from.
    pub async fn copy_from(&self, g: &Logo, from_id: i64) -> Result<Logo, LogoError> {
        if !self.downloads_allowed().await {
            return Err(LogoError::NotAgreed);
        }
        let from = self.store.by_id(from_id).await?.ok_or(LogoError::NotFound)?;
        if from.id == g.id || from.kind != g.kind || !from.has || from.source == SOURCE_OWNER || from.source.is_empty()
        {
            return Err(LogoError::NotFound);
        }
        let bytes = self.dir.read(&from.file, "original").map_err(|_| LogoError::NotFound)?;
        let c = LogoCandidate {
            source: from.source.clone(),
            source_id: format!("copy:{}", from.id),
            page_url: from.source_url.clone(),
            license: from.license.clone(),
            license_url: from.license_url.clone(),
            credit: from.credit.clone(),
            ..LogoCandidate::default()
        };
        let mut g = g.clone();
        self.keep(&mut g, bytes, &c).await?;
        self.by_id(g.id).await
    }

    /// Downloads a candidate and makes it this logo. The candidate comes from the browser, so only a fresh answer
    /// from the source is believed: a page must not be able to make the server fetch an address of its choosing,
    /// or claim a licence.
    pub async fn pick(&self, g: &Logo, query: &str, source_id: &str) -> Result<Logo, LogoError> {
        let candidates = self.candidates(g, query).await?;
        let c = candidates.iter().find(|c| c.source_id == source_id).ok_or(LogoError::NotFound)?;
        let mut g = g.clone();
        self.use_candidate(&mut g, c).await?;
        self.by_id(g.id).await
    }

    async fn use_candidate(&self, g: &mut Logo, c: &LogoCandidate) -> Result<(), LogoError> {
        let bytes = self.source.fetch(c).await?;
        self.keep(g, bytes, c).await
    }

    /// Makes a picture from the owner this logo. Needs no agreement.
    pub async fn upload(&self, g: &Logo, bytes: Vec<u8>) -> Result<Logo, LogoError> {
        let c = LogoCandidate {
            source: SOURCE_OWNER.into(),
            credit: "Uploaded by this server's owner".into(),
            ..LogoCandidate::default()
        };
        let mut g = g.clone();
        self.keep(&mut g, bytes, &c).await?;
        self.by_id(g.id).await
    }

    /// Handles "use the name alone" (`Text`) and "look again" (`Pending`).
    pub async fn set_status(&self, g: &Logo, status: LogoStatus) -> Result<Logo, LogoError> {
        if !matches!(status, LogoStatus::Text | LogoStatus::Pending) {
            return Err(LogoError::Invalid("status must be text or pending".into()));
        }
        self.dir.remove_files(&g.file);
        self.store.reset(g.id, status).await?;
        if status == LogoStatus::Pending {
            self.kick();
        }
        self.by_id(g.id).await
    }

    /// Reads a picture, writes it again as the server's own, and keeps it as the logo.
    pub(crate) async fn keep(&self, g: &mut Logo, bytes: Vec<u8>, c: &LogoCandidate) -> Result<(), LogoError> {
        let set = make(bytes, g.drawing()).await?;
        let version = g.version + 1;
        // The name is ours alone: nothing from a source is in it.
        let file = format!("{}-{version}", g.id);
        self.dir.write_variants(&file, &set)?;
        let found = Found { candidate: c.clone(), file: file.clone(), opaque: set.opaque, version, at: self.now() };
        if let Err(e) = self.store.save_found(g.id, &found).await {
            self.dir.remove_files(&file);
            return Err(e);
        }
        self.dir.remove_files(&g.file);
        g.version = version;
        g.file = file;
        Ok(())
    }

    // ---------------------------------------------------------------------------------------------------------
    // Drawing again
    // ---------------------------------------------------------------------------------------------------------

    /// Draws the white and dark pictures of every kept logo again from its original, once after the drawing
    /// changes (the matte version). Each logo's version goes up, so screens fetch the new pictures. It is quick and
    /// needs nothing from the internet.
    pub async fn remake_variants(&self) -> Result<(), LogoError> {
        if self.store.setting(SETTING_MATTE_VERSION).await?.as_deref() == Some(MATTE_VERSION) {
            return Ok(());
        }
        for g in self.store.with_files().await? {
            if let Err(error) = self.remake(&g, false).await {
                tracing::warn!(kind = g.kind.as_str(), name = g.name, %error, "could not redraw a logo");
            }
        }
        self.store.set_setting(SETTING_MATTE_VERSION, MATTE_VERSION).await
    }

    /// Draws a kept logo's white and dark versions again from its original, the way its drawing says. Only a logo
    /// cut out by its transparency changes when the drawing code does, so the redraw at start leaves the rest
    /// alone; `always` says to draw it anyway, after an administrator chose another drawing.
    async fn remake(&self, g: &Logo, always: bool) -> Result<(), LogoError> {
        let orig = self.dir.read(&g.file, "original")?;
        let bytes = match with_clear_margin(&orig)? {
            Some(b) => b,
            None if always => orig,
            None => return Ok(()),
        };
        let set = make(bytes, g.drawing()).await?;
        let version = g.version + 1;
        let file = format!("{}-{version}", g.id);
        self.dir.write_variants(&file, &set)?;
        match self.store.replace_file(g.id, &g.file, &file, set.opaque, version).await {
            Ok(true) => {
                self.dir.remove_files(&g.file);
                Ok(())
            }
            // Changed meanwhile: keep what is there now.
            Ok(false) => {
                self.dir.remove_files(&file);
                Ok(())
            }
            Err(e) => {
                self.dir.remove_files(&file);
                Err(e)
            }
        }
    }

    // ---------------------------------------------------------------------------------------------------------
    // Fixing a logo by hand: how it is drawn, or white and dark versions of one's own
    // ---------------------------------------------------------------------------------------------------------

    /// Where a picture of a logo is: `white` and `dark` are an administrator's own where there is one, `original`
    /// (and any other word) is the logo as kept. `None` if it has no picture.
    pub fn image_path(&self, g: &Logo, variant: &str) -> Option<PathBuf> {
        if !g.has {
            return None;
        }
        let variant = match variant {
            "white" | "dark" => {
                let own = self.dir.own_path(g.id, variant);
                if LogoDir::exists(&own) {
                    return Some(own);
                }
                variant
            }
            _ => "original",
        };
        Some(self.dir.path_for(&g.file, variant))
    }

    /// Fills in which versions of the logo are an administrator's own.
    pub fn with_own(&self, mut g: Logo) -> Logo {
        g.own = VARIANT_NAMES
            .iter()
            .filter(|v| LogoDir::exists(&self.dir.own_path(g.id, v)))
            .map(|v| (*v).to_string())
            .collect();
        g
    }

    /// A logo with which versions are an administrator's own: what the route for one logo answers.
    pub async fn get(&self, id: i64) -> Result<Logo, LogoError> {
        Ok(self.with_own(self.by_id(id).await?))
    }

    /// Chooses how the logo's white and dark versions are drawn (`draw` is `""`, `shape`, `invert` or `colour`;
    /// `cut` is 0 or 5 to 60), and draws them again from its original now. The choice stays through a new
    /// download and every redraw.
    pub async fn set_drawing(&self, g: &Logo, draw: &str, cut: i64) -> Result<Logo, LogoError> {
        let d = Drawing::valid(draw, cut)?;
        self.store.set_drawing(g.id, d).await?;
        let g = Logo { draw: d.draw, cut: d.cut, ..g.clone() };
        if g.has {
            self.remake(&g, true).await?;
        }
        self.get(g.id).await
    }

    /// Keeps an administrator's own white or dark version of the logo, made safe the way any picture is (only its
    /// pixels are kept), and trimmed and sized like a drawn one. The body is at most 8 MB.
    pub async fn set_own_variant(&self, g: &Logo, variant: &str, bytes: Vec<u8>) -> Result<Logo, LogoError> {
        check_variant(variant)?;
        if !g.has {
            return Err(LogoError::Invalid("this has no logo yet: choose or upload one first".into()));
        }
        let set = make(bytes, Drawing { draw: super::Draw::Colour, cut: 0 }).await?;
        self.dir.write_own(g.id, variant, &set.original)?;
        self.bumped(g.id).await
    }

    /// Goes back to the drawn white or dark version.
    pub async fn remove_own_variant(&self, g: &Logo, variant: &str) -> Result<Logo, LogoError> {
        check_variant(variant)?;
        self.dir.remove_own(g.id, variant)?;
        self.bumped(g.id).await
    }

    /// Moves the logo's version on, so screens fetch its pictures again.
    async fn bumped(&self, id: i64) -> Result<Logo, LogoError> {
        self.store.bump(id).await?;
        self.get(id).await
    }
}

fn check_variant(variant: &str) -> Result<(), LogoError> {
    if VARIANT_NAMES.contains(&variant) {
        Ok(())
    } else {
        Err(LogoError::Invalid("the version must be white or dark".into()))
    }
}

/// The picture work, off the async threads: it can take a moment on a big picture.
async fn make(bytes: Vec<u8>, d: Drawing) -> Result<LogoVariants, LogoError> {
    tokio::task::spawn_blocking(move || make_variants(&bytes, d))
        .await
        .unwrap_or_else(|_| Err(LogoError::Invalid("could not read this picture".into())))
}
