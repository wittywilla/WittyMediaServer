// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A library's naming rules (LIB-030, LIB-031): listed, replaced as a whole, and tried on the library's files before
//! they are saved. The scan reads them from the same table.

use std::path::{Path, PathBuf};

use wms_db::rusqlite::{OptionalExtension, params};
use wms_scan::names::MatchRule;
use wms_scan::names::rules::{RuleError, RuleSet, RuleTry, root_for};

use crate::{Error, Library};

/// How many of a library's files a try looks at.
pub const TRY_FILES: usize = 200;

fn refused(e: RuleError) -> Error {
    Error::invalid("rules", e.to_string())
}

impl Library {
    /// A library's rules, in the order they run.
    pub async fn match_rules(&self, library: i64) -> Result<Vec<MatchRule>, Error> {
        self.db
            .read(move |c| {
                c.query_row("SELECT 1 FROM libraries WHERE id = ?1", [library], |_| Ok(()))
                    .optional()?
                    .ok_or(Error::NotFound)?;
                rules_of(c, library)
            })
            .await
    }

    /// Replaces a library's rules, in the order given. Every rule is checked first; nothing is kept when one is wrong.
    /// Gives the rules as kept.
    pub async fn set_match_rules(&self, library: i64, rules: Vec<MatchRule>) -> Result<Vec<MatchRule>, Error> {
        let checked = RuleSet::new(Vec::new(), rules).map_err(refused)?;
        let rules: Vec<MatchRule> = checked.rules().cloned().collect();
        self.db
            .write(move |tx| {
                tx.query_row("SELECT 1 FROM libraries WHERE id = ?1", [library], |_| Ok(()))
                    .optional()?
                    .ok_or(Error::NotFound)?;
                tx.execute("DELETE FROM library_rules WHERE library_id = ?1", [library])?;
                for (i, r) in rules.iter().enumerate() {
                    tx.execute(
                        "INSERT INTO library_rules (library_id, position, pattern, lookup, tags, extra, enabled)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                        params![
                            library,
                            i64::try_from(i).unwrap_or(i64::MAX),
                            r.pattern,
                            r.lookup,
                            serde_json::to_string(&r.tags).unwrap_or_else(|_| "[]".into()),
                            r.extra.map_or("", |e| e.as_str()),
                            i64::from(r.enabled),
                        ],
                    )?;
                }
                rules_of(tx, library)
            })
            .await
    }

    /// What some rules would do to a library's files, without changing anything: the first
    /// [`TRY_FILES`] files, with the paths relative to the library's folder.
    pub async fn try_match_rules(&self, library: i64, rules: Vec<MatchRule>) -> Result<Vec<RuleTry>, Error> {
        let folders = self.core.library_for_server(library).await.map_err(|_| Error::NotFound)?.folders;
        let roots: Vec<PathBuf> = folders.iter().map(PathBuf::from).collect();
        let set = RuleSet::new(roots.clone(), rules).map_err(refused)?;
        let paths: Vec<String> = self
            .db
            .read(move |c| {
                let mut q = c.prepare(
                    "SELECT m.path FROM media_files m JOIN items i ON i.id = m.item_id
                     WHERE i.library_id = ?1 ORDER BY m.id LIMIT ?2",
                )?;
                let rows = q.query_map(params![library, i64::try_from(TRY_FILES).unwrap_or(200)], |r| r.get(0))?;
                Ok::<_, Error>(rows.collect::<Result<Vec<String>, _>>()?)
            })
            .await?;
        let relative: Vec<String> = paths
            .iter()
            .map(|p| {
                let root = root_for(&roots, Path::new(p));
                Path::new(p).strip_prefix(&root).unwrap_or(Path::new(p)).to_string_lossy().replace('\\', "/")
            })
            .collect();
        let samples: Vec<&str> = relative.iter().map(String::as_str).collect();
        Ok(set.try_paths(&samples))
    }
}

pub(crate) fn rules_of(c: &wms_db::rusqlite::Connection, library: i64) -> Result<Vec<MatchRule>, Error> {
    let mut q = c.prepare(
        "SELECT id, position, pattern, lookup, tags, extra, enabled FROM library_rules WHERE library_id = ?1
         ORDER BY position, id",
    )?;
    let rows = q.query_map([library], |r| {
        let tags: String = r.get(4)?;
        let extra: String = r.get(5)?;
        Ok(MatchRule {
            id: r.get(0)?,
            position: r.get(1)?,
            pattern: r.get(2)?,
            lookup: r.get(3)?,
            tags: serde_json::from_str(&tags).unwrap_or_default(),
            extra: wms_scan::names::ExtraType::parse(&extra),
            enabled: r.get::<_, i64>(6)? != 0,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}
