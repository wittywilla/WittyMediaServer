// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Forgetting what was downloaded (LIB-126), so a library can be matched again from its file names. Files: only what
//! the server saved beside the media is removed (NFOs marked as its own, its artwork, each recorded when written).
//! Details: titles go back to what their file names say, keeping their numbers (so what people watched stays), their
//! history, and every field a person set or locked.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use wms_db::rusqlite::{Connection, params};
use wms_metadata::Source;
use wms_metadata::merge::{MatchState, TitleKind, field_names};
use wms_pictures::THUMB_WIDTHS;
use wms_scan::sidecars::forget::{FilesIn, ForgetResult, Saved, forget_files, forgets_details};

use super::run::read_inputs;
use super::store::{self, ART_FIELDS};
use super::{Sources, credits};
use crate::title_cast::BY_HAND;
use crate::{Error, Library};

/// What to forget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForgetWhat {
    /// Remove what the server saved beside the media.
    pub files: bool,
    /// Put the details back to what the file names say.
    pub details: bool,
}

fn personal(t: &store::Title, f: &str) -> bool {
    t.state.meta.locks.contains(f) || t.state.meta.sources.get(f) == Some(&Source::You)
}

/// Whether anything else points at a cached picture.
fn cache_in_use(c: &Connection, location: &str) -> Result<bool, Error> {
    Ok(c.query_row("SELECT EXISTS (SELECT 1 FROM item_pictures WHERE location = ?1)", [location], |r| r.get(0))?)
}

impl Library {
    /// Forgets what was downloaded for one library, or for all of them (`None`): LIB-126. A library of a kind whose
    /// details aren't looked up this way (music, books, photos, games) keeps its own and is listed in the answer.
    pub async fn forget(&self, library: Option<i64>, what: ForgetWhat, s: &Sources) -> Result<ForgetResult, Error> {
        let ids: Vec<i64> = self
            .db
            .read(move |c| {
                let mut stmt = c.prepare("SELECT id FROM libraries WHERE (?1 IS NULL OR id = ?1) ORDER BY id")?;
                let ids: Vec<i64> = stmt.query_map([library], |r| r.get(0))?.collect::<Result<_, _>>()?;
                if library.is_some() && ids.is_empty() {
                    return Err(Error::NotFound);
                }
                Ok::<_, Error>(ids)
            })
            .await?;
        let mut res = ForgetResult::default();
        for id in ids {
            self.forget_library(id, what, s, &mut res).await?;
            res.libraries += 1;
            self.core.tell(wms_core::Change::Items { library: id });
        }
        Ok(res)
    }

    async fn forget_library(
        &self,
        library: i64,
        what: ForgetWhat,
        s: &Sources,
        res: &mut ForgetResult,
    ) -> Result<(), Error> {
        let images = s.images.clone();
        let country = s.meta.config().rating_country.clone();
        let mut r = std::mem::take(res);
        let r = self
            .db
            .write(move |tx| {
                let lib = super::lib_ctx(tx, library, &country)?;
                if what.files {
                    let tracked: Vec<Saved> = tx
                        .prepare("SELECT path, written_at, size FROM written_files WHERE library_id = ?1")?
                        .query_map([library], |row| {
                            Ok(Saved { path: PathBuf::from(row.get::<_, String>(0)?), written_at: row.get(1)?, size: row.get::<_, i64>(2)? as u64 })
                        })?
                        .collect::<Result<_, _>>()?;
                    let dir = images.dir().to_path_buf();
                    let small = move |p: &Path, at: i64| -> Vec<PathBuf> {
                        let when = SystemTime::UNIX_EPOCH + Duration::from_secs(at.max(0) as u64);
                        THUMB_WIDTHS
                            .iter()
                            .map(|w| dir.join(wms_pictures::small_copy_name(&p.to_string_lossy(), when, *w)))
                            .collect()
                    };
                    let inp = FilesIn { roots: lib.roots.clone(), tracked, small_copies: Some(&small) };
                    let out = forget_files(&inp, &mut r);
                    for p in &out.forget_records {
                        tx.execute("DELETE FROM written_files WHERE path = ?1", [p.to_string_lossy()])?;
                    }
                    // Titles pointing at what was removed go without a picture until scanned again.
                    for p in &out.removed {
                        tx.execute(
                            "DELETE FROM item_pictures WHERE location = ?1 AND item_id IN (SELECT id FROM items WHERE library_id = ?2)",
                            params![p.to_string_lossy(), library],
                        )?;
                    }
                }
                if what.details {
                    if !forgets_details(lib.kind) {
                        r.not_reset.push(lib.name.clone());
                    } else {
                        forget_details(tx, library, &images, &country, &mut r)?;
                        let logos = tx.execute("DELETE FROM logos WHERE source NOT IN ('', 'you')", [])?;
                        r.logos += logos;
                    }
                }
                Ok::<_, Error>(r)
            })
            .await?;
        *res = r;
        Ok(())
    }
}

fn forget_details(
    tx: &Connection,
    library: i64,
    images: &wms_pictures::ImageCache,
    country: &str,
    res: &mut ForgetResult,
) -> Result<(), Error> {
    let ids: Vec<i64> = tx
        .prepare(
            "SELECT id FROM items WHERE library_id = ?1 AND kind IN ('movie', 'video', 'show', 'episode')
             ORDER BY CASE kind WHEN 'show' THEN 0 ELSE 1 END, id",
        )?
        .query_map([library], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for id in ids {
        let inp = read_inputs(tx, id)?;
        let film_title = super::run::told_apart(tx, &inp)?;
        let mut t = inp.title;
        let kind = t.state.kind;
        let fields: Vec<&str> = field_names(kind).to_vec();
        let owned: Vec<&str> = fields.iter().copied().filter(|f| personal(&t, f)).collect();
        res.locked_kept += owned.len();
        let keep: std::collections::BTreeMap<String, String> =
            owned.iter().map(|f| ((*f).to_string(), t.state.field(f).to_string())).collect();
        let numbers: Vec<(&str, String)> = ["season", "episode", "episodeEnd"]
            .iter()
            .filter(|f| t.state.has_field(f))
            .map(|f| (*f, t.state.field(f).to_string()))
            .collect();
        let old_pictures: Vec<(String, String)> = tx
            .prepare("SELECT role, location FROM item_pictures WHERE item_id = ?1 AND source NOT IN ('beside', 'embedded', 'module', 'you')")?
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        // A clean title, from its file name.
        let file_title = match kind {
            TitleKind::Episode => t.state.field("title").to_string(),
            TitleKind::Film => film_title,
            TitleKind::Show => inp.file_name.clone(),
        };
        for f in &fields {
            t.state.fields.insert((*f).to_string(), String::new());
        }
        t.state.meta.sources.retain(|f, _| keep.contains_key(f));
        t.state.meta.baseline.retain(|f, _| keep.contains_key(f));
        let _ = t.state.set_field("title", &file_title);
        if kind != TitleKind::Episode {
            t.state.fields.insert("year".into(), inp.file_year.map(|y| y.to_string()).unwrap_or_default());
        }
        for (f, v) in &numbers {
            t.state.fields.insert((*f).to_string(), v.clone());
        }
        for (f, v) in &keep {
            t.state.fields.insert(f.clone(), v.clone());
        }
        let sort = wms_metadata::text::sort_title(t.state.field("title"));
        if !keep.contains_key("sortTitle") {
            t.state.fields.insert("sortTitle".into(), sort);
        }
        for f in ["title", "year"] {
            if !keep.contains_key(f) && !t.state.field(f).is_empty() {
                t.state.meta.sources.insert(f.into(), Source::File);
            }
        }
        t.state.provider = None;
        t.state.meta.match_state = MatchState::Auto;
        t.state.meta.suggestions.clear();
        t.state.meta.suggested_at = 0;
        t.ids.clear();
        t.facts_asked = false;
        for k in ["director", "network", "status", "airDays", "airTime", "artCredits"] {
            if !keep.contains_key(k) {
                t.extra.remove(k);
            }
        }
        // Pictures a service or the server made, except ones a person chose.
        for (role, loc) in &old_pictures {
            let field_kept = ART_FIELDS.iter().any(|f| keep.contains_key(*f) && store::role_of(kind, f) == role);
            if field_kept {
                continue;
            }
            tx.execute("DELETE FROM item_pictures WHERE item_id = ?1 AND role = ?2", params![id, role])?;
            if let Some(name) = loc.strip_prefix("cache:")
                && !cache_in_use(tx, loc)?
                && let Ok(p) = images.path_of(name)
                && std::fs::remove_file(p).is_ok()
            {
                res.cached += 1;
            }
        }
        for f in ART_FIELDS {
            if !keep.contains_key(f) && t.state.has_field(f) {
                t.state.fields.insert(f.into(), String::new());
            }
        }
        // Keep what the file still says beside it.
        for r in tx
            .prepare("SELECT role, source, location FROM item_pictures WHERE item_id = ?1")?
            .query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?
        {
            let (role, source, location) = r?;
            for f in ART_FIELDS {
                if store::role_of(kind, f) == role && !keep.contains_key(f) && t.state.has_field(f) {
                    t.state.fields.insert(f.into(), location.clone());
                    t.state
                        .meta
                        .sources
                        .insert(f.into(), if source == "embedded" { Source::Probe } else { Source::Local });
                }
            }
        }
        credits::drop_other_services(tx, id, "")?;
        // A cast someone wrote by hand is theirs, like a locked field.
        tx.execute("DELETE FROM credits WHERE item_id = ?1 AND source <> ?2", params![id, BY_HAND])?;
        credits::prune_people(tx)?;
        store::save(tx, &mut t, country)?;
        if kind == TitleKind::Show {
            res.shows += 1;
        } else {
            res.titles += 1;
        }
    }
    Ok(())
}
