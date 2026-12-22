// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The logo service's rows: the SQL behind `wms_pictures::logos::LogoStore`.

use wms_db::Db;
use wms_db::rusqlite::{Connection, OptionalExtension, Row, ToSql, params};
use wms_pictures::logos::{
    CONSENT_VERSION, Draw, Drawing, Found, Logo, LogoError, LogoKind, LogoStatus, LogoStore, SETTING_CONSENT,
};

use crate::{Error, Library};

/// The columns of a logo's row, in the order [`logo_of`] reads them.
const COLS: &str =
    "id, kind, name, status, source, source_url, license, license_url, credit, file, opaque, version, draw, cut";

/// The logo service's store over the server's database.
#[derive(Debug, Clone)]
pub struct LogoRows {
    db: Db,
}

impl LogoRows {
    /// The store over an open database whose library tables are up to date ([`Library::start`] did that).
    pub fn new(db: Db) -> LogoRows {
        LogoRows { db }
    }

    /// Whether the owner agreed to logos being looked up outside. No answer, a no, or a database that can't be read
    /// all count as not agreed.
    pub async fn agreed(&self) -> bool {
        self.setting(SETTING_CONSENT).await.is_ok_and(|v| v.as_deref() == Some(CONSENT_VERSION))
    }

    async fn read<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, LogoError> {
        self.db.read(work).await.map_err(store_error)
    }

    async fn write<T: Send + 'static>(
        &self,
        work: impl FnOnce(&wms_db::rusqlite::Transaction<'_>) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, LogoError> {
        self.db.write(work).await.map_err(store_error)
    }
}

impl Library {
    /// The logo service's rows, in this library's database.
    pub fn logo_rows(&self) -> LogoRows {
        LogoRows::new(self.db.clone())
    }
}

fn store_error(e: Error) -> LogoError {
    LogoError::Store(e.to_string())
}

fn logo_of(r: &Row<'_>) -> Result<Logo, wms_db::rusqlite::Error> {
    let text = |i: usize| r.get::<_, String>(i);
    let kind: String = text(1)?;
    let status: String = text(3)?;
    Ok(Logo {
        id: r.get(0)?,
        // A row of a kind this build does not know is read as a studio's, so it still lists.
        kind: LogoKind::parse(&kind).unwrap_or(LogoKind::Studio),
        name: text(2)?,
        status: LogoStatus::parse(&status).unwrap_or(LogoStatus::Pending),
        has: false,
        version: r.get(11)?,
        opaque: r.get::<_, i64>(10)? != 0,
        draw: Draw::from_stored(&text(12)?),
        cut: u8::try_from(r.get::<_, i64>(13)?).unwrap_or(0),
        own: Vec::new(),
        source: text(4)?,
        source_url: text(5)?,
        license: text(6)?,
        license_url: text(7)?,
        credit: text(8)?,
        file: text(9)?,
    }
    .finish())
}

fn one(c: &Connection, sql: &str, args: &[&dyn ToSql]) -> Result<Option<Logo>, Error> {
    Ok(c.query_row(sql, args, logo_of).optional()?)
}

fn many(c: &Connection, sql: &str, args: &[&dyn ToSql]) -> Result<Vec<Logo>, Error> {
    let mut stmt = c.prepare(sql)?;
    let rows = stmt.query_map(args, logo_of)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Makes a word safe to put inside a LIKE pattern.
fn like_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

impl LogoStore for LogoRows {
    async fn setting(&self, key: &str) -> Result<Option<String>, LogoError> {
        let key = key.to_string();
        self.read(move |c| {
            Ok(c.query_row("SELECT value FROM logo_state WHERE key = ?1", [&key], |r| r.get(0)).optional()?)
        })
        .await
    }

    async fn set_setting(&self, key: &str, value: &str) -> Result<(), LogoError> {
        let (key, value) = (key.to_string(), value.to_string());
        self.write(move |tx| {
            tx.execute(
                "INSERT INTO logo_state (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2",
                [&key, &value],
            )?;
            Ok(())
        })
        .await
    }

    async fn ensure(&self, kind: LogoKind, key: &str, name: &str) -> Result<Logo, LogoError> {
        let (key, name) = (key.to_string(), name.to_string());
        self.write(move |tx| {
            tx.execute(
                "INSERT INTO logos (kind, key, name) VALUES (?1, ?2, ?3) ON CONFLICT (kind, key) DO NOTHING",
                params![kind.as_str(), key, name],
            )?;
            one(tx, &format!("SELECT {COLS} FROM logos WHERE kind = ?1 AND key = ?2"), &[&kind.as_str(), &key])?
                .ok_or(Error::NotFound)
        })
        .await
    }

    async fn by_id(&self, id: i64) -> Result<Option<Logo>, LogoError> {
        self.read(move |c| one(c, &format!("SELECT {COLS} FROM logos WHERE id = ?1"), &[&id])).await
    }

    async fn by_key(&self, kind: LogoKind, key: &str) -> Result<Option<Logo>, LogoError> {
        let key = key.to_string();
        self.read(move |c| {
            one(c, &format!("SELECT {COLS} FROM logos WHERE kind = ?1 AND key = ?2"), &[&kind.as_str(), &key])
        })
        .await
    }

    async fn list(
        &self,
        kind: Option<LogoKind>,
        key_part: &str,
        limit: usize,
        offset: usize,
    ) -> Result<(Vec<Logo>, usize), LogoError> {
        let pattern = format!("%{}%", like_escape(key_part));
        let kind = kind.map(|k| k.as_str().to_string());
        self.read(move |c| {
            let filter = "(?1 IS NULL OR kind = ?1) AND key LIKE ?2 ESCAPE '\\'";
            let total: i64 =
                c.query_row(&format!("SELECT count(*) FROM logos WHERE {filter}"), params![kind, pattern], |r| {
                    r.get(0)
                })?;
            let page = many(
                c,
                &format!("SELECT {COLS} FROM logos WHERE {filter} ORDER BY name COLLATE NOCASE, id LIMIT ?3 OFFSET ?4"),
                &[&kind, &pattern, &(limit as i64), &(offset as i64)],
            )?;
            Ok((page, usize::try_from(total).unwrap_or(0)))
        })
        .await
    }

    async fn credits(&self) -> Result<Vec<Logo>, LogoError> {
        self.read(|c| {
            many(c, &format!("SELECT {COLS} FROM logos WHERE status = 'found' ORDER BY name COLLATE NOCASE, id"), &[])
        })
        .await
    }

    async fn counts(&self) -> Result<Vec<(LogoStatus, usize)>, LogoError> {
        self.read(|c| {
            let mut stmt = c.prepare("SELECT status, count(*) FROM logos GROUP BY status")?;
            let found: Vec<(String, i64)> =
                stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
            Ok([LogoStatus::Pending, LogoStatus::Found, LogoStatus::None, LogoStatus::Text]
                .into_iter()
                .map(|s| {
                    let n = found.iter().find(|(k, _)| k == s.as_str()).map_or(0, |(_, n)| *n);
                    (s, usize::try_from(n).unwrap_or(0))
                })
                .collect())
        })
        .await
    }

    async fn next_pending(&self) -> Result<Option<Logo>, LogoError> {
        self.read(|c| one(c, &format!("SELECT {COLS} FROM logos WHERE status = 'pending' ORDER BY id LIMIT 1"), &[]))
            .await
    }

    async fn reopen_given_up(&self) -> Result<(), LogoError> {
        self.write(|tx| {
            tx.execute("UPDATE logos SET status = 'pending', tried_at = 0 WHERE status = 'none'", [])?;
            Ok(())
        })
        .await
    }

    async fn downloaded(&self, kind: LogoKind, except: i64) -> Result<Vec<Logo>, LogoError> {
        self.read(move |c| {
            many(
                c,
                &format!(
                    "SELECT {COLS} FROM logos WHERE kind = ?1 AND status = 'found' AND source NOT IN ('you', '') \
                     AND id <> ?2 ORDER BY name COLLATE NOCASE, id LIMIT 200"
                ),
                &[&kind.as_str(), &except],
            )
        })
        .await
    }

    async fn with_files(&self) -> Result<Vec<Logo>, LogoError> {
        self.read(|c| many(c, &format!("SELECT {COLS} FROM logos WHERE file != '' ORDER BY id"), &[])).await
    }

    async fn forget_downloaded(&self, kind: Option<LogoKind>) -> Result<Vec<String>, LogoError> {
        let kind = kind.map(|k| k.as_str().to_string());
        self.write(move |tx| {
            let filter = "status = 'found' AND source <> 'you' AND (?1 IS NULL OR kind = ?1)";
            let files: Vec<String> = tx
                .prepare(&format!("SELECT file FROM logos WHERE {filter}"))?
                .query_map([&kind], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            tx.execute(
                &format!(
                    "UPDATE logos SET status = 'pending', file = '', source = '', source_id = '', source_url = '', \
                     license = '', license_url = '', credit = '', opaque = 0, version = version + 1 WHERE {filter}"
                ),
                [&kind],
            )?;
            Ok(files)
        })
        .await
    }

    async fn save_found(&self, id: i64, f: &Found) -> Result<(), LogoError> {
        let f = f.clone();
        self.write(move |tx| {
            let c = &f.candidate;
            tx.execute(
                "UPDATE logos SET status = 'found', source = ?1, source_id = ?2, source_url = ?3, license = ?4, \
                 license_url = ?5, credit = ?6, file = ?7, opaque = ?8, version = ?9, tried_at = ?10 WHERE id = ?11",
                params![
                    c.source,
                    c.source_id,
                    c.page_url,
                    c.license,
                    c.license_url,
                    c.credit,
                    f.file,
                    f.opaque,
                    f.version,
                    f.at,
                    id
                ],
            )?;
            Ok(())
        })
        .await
    }

    async fn mark_tried(&self, id: i64, status: Option<LogoStatus>, at: i64) -> Result<(), LogoError> {
        self.write(move |tx| {
            match status {
                Some(s) => tx.execute(
                    "UPDATE logos SET status = ?1, tried_at = ?2 WHERE id = ?3",
                    params![s.as_str(), at, id],
                )?,
                None => tx.execute("UPDATE logos SET tried_at = ?1 WHERE id = ?2", params![at, id])?,
            };
            Ok(())
        })
        .await
    }

    async fn reset(&self, id: i64, status: LogoStatus) -> Result<(), LogoError> {
        self.write(move |tx| {
            tx.execute(
                "UPDATE logos SET status = ?1, file = '', source = '', source_id = '', source_url = '', license = '', \
                 license_url = '', credit = '', opaque = 0, tried_at = 0, version = version + 1 WHERE id = ?2",
                params![status.as_str(), id],
            )?;
            Ok(())
        })
        .await
    }

    async fn set_drawing(&self, id: i64, d: Drawing) -> Result<(), LogoError> {
        self.write(move |tx| {
            tx.execute("UPDATE logos SET draw = ?1, cut = ?2 WHERE id = ?3", params![d.draw.as_str(), d.cut, id])?;
            Ok(())
        })
        .await
    }

    async fn replace_file(
        &self,
        id: i64,
        old_file: &str,
        new_file: &str,
        opaque: bool,
        version: i64,
    ) -> Result<bool, LogoError> {
        let (old, new) = (old_file.to_string(), new_file.to_string());
        self.write(move |tx| {
            let n = tx.execute(
                "UPDATE logos SET file = ?1, opaque = ?2, version = ?3 WHERE id = ?4 AND file = ?5",
                params![new, opaque, version, id, old],
            )?;
            Ok(n > 0)
        })
        .await
    }

    async fn bump(&self, id: i64) -> Result<(), LogoError> {
        self.write(move |tx| {
            tx.execute("UPDATE logos SET version = version + 1 WHERE id = ?1", [id])?;
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests")]
mod tests {
    use std::time::Duration;

    use image::{Rgba, RgbaImage};
    use wms_pictures::logos::{Clock, LogoDir, LogoRef, Logos, NoSource, SOURCE_OWNER};

    use super::*;

    #[derive(Clone, Copy)]
    struct Instant;

    impl Clock for Instant {
        fn now_ms(&self) -> i64 {
            1_700_000_000_000
        }

        async fn sleep(&self, _d: Duration) {}
    }

    async fn rows() -> (LogoRows, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(dir.path()).unwrap();
        db.steps("library", crate::STEPS).await.unwrap();
        (LogoRows::new(db), dir)
    }

    fn disc() -> Vec<u8> {
        let mut m = RgbaImage::new(60, 60);
        for y in 0..60i32 {
            for x in 0..60i32 {
                if (x - 30).pow(2) + (y - 30).pow(2) <= 24 * 24 {
                    m.put_pixel(x as u32, y as u32, Rgba([10, 10, 10, 255]));
                }
            }
        }
        let mut out = Vec::new();
        image::codecs::png::PngEncoder::new(&mut out)
            .write_image(m.as_raw(), 60, 60, image::ExtendedColorType::Rgba8)
            .unwrap();
        out
    }

    use image::ImageEncoder;

    #[tokio::test]
    async fn rows_are_made_once_per_name_and_listed_by_name() {
        let (store, _dir) = rows().await;
        let a = store.ensure(LogoKind::Network, "open network", "Open Network").await.unwrap();
        let again = store.ensure(LogoKind::Network, "open network", "OPEN NETWORK").await.unwrap();
        assert_eq!((a.id, again.name.as_str()), (again.id, "Open Network"), "the first spelling stays");
        store.ensure(LogoKind::Network, "open_studio", "Open_Studio").await.unwrap();
        store.ensure(LogoKind::Studio, "100 pictures", "100% Pictures").await.unwrap();
        let (page, total) = store.list(None, "", 100, 0).await.unwrap();
        assert_eq!((total, page.len()), (3, 3));
        assert_eq!(store.list(Some(LogoKind::Network), "open", 100, 0).await.unwrap().1, 2);
        assert_eq!(store.list(None, "open", 1, 1).await.unwrap().0.len(), 1);
        // LIKE's own characters are only characters.
        assert_eq!(store.list(None, "%", 100, 0).await.unwrap().1, 0);
        assert_eq!(store.list(None, "' OR 1=1 --", 100, 0).await.unwrap().1, 0);
        let counts = store.counts().await.unwrap();
        assert_eq!(counts[0], (LogoStatus::Pending, 3));
        assert_eq!(counts[1], (LogoStatus::Found, 0));
        assert_eq!(store.setting("logoConsent").await.unwrap(), None);
        store.set_setting("logoConsent", "1").await.unwrap();
        store.set_setting("logoConsent", "0").await.unwrap();
        assert_eq!(store.setting("logoConsent").await.unwrap().as_deref(), Some("0"));
    }

    #[tokio::test]
    async fn only_a_yes_counts_as_agreeing_to_logo_lookups() {
        let (store, _dir) = rows().await;
        assert!(!store.agreed().await, "nobody was asked");
        store.set_setting(SETTING_CONSENT, "0").await.unwrap();
        assert!(!store.agreed().await);
        store.set_setting(SETTING_CONSENT, CONSENT_VERSION).await.unwrap();
        assert!(store.agreed().await);
    }

    /// The whole service over the real tables: an upload, a drawing, a redraw, and declining.
    #[tokio::test]
    async fn the_service_runs_over_the_real_tables() {
        let (store, dir) = rows().await;
        let pics = tempfile::tempdir().unwrap();
        let l = Logos::new(store.clone(), LogoDir::new(pics.path()), NoSource, Instant, Duration::ZERO);
        let g = l.ensure(LogoKind::Network, "Local Access").await.unwrap();
        let up = l.upload(&g, disc()).await.unwrap();
        assert!(up.has && up.source == SOURCE_OWNER && up.version == 1, "{up:?}");
        let down = l.ensure(LogoKind::Studio, "Meadow Studio").await.unwrap();
        let mut down = down;
        // A downloaded one, as a source would have left it.
        l.upload(&down, disc()).await.unwrap();
        store
            .save_found(
                down.id,
                &Found {
                    candidate: wms_pictures::logos::LogoCandidate {
                        source: "wikimedia".into(),
                        license: "CC0".into(),
                        credit: "An Author".into(),
                        ..Default::default()
                    },
                    file: format!("{}-9", down.id),
                    opaque: false,
                    version: 9,
                    at: 1,
                },
            )
            .await
            .unwrap();
        down = l.by_id(down.id).await.unwrap();
        assert_eq!((down.license.as_str(), down.credit.as_str(), down.version), ("CC0", "An Author", 9));
        assert_eq!(l.credits().await.unwrap().len(), 2);
        assert_eq!(l.downloaded(LogoKind::Studio, 0).await.unwrap().len(), 1);

        let drawn = l.set_drawing(&up, "shape", 0).await.unwrap();
        assert!(drawn.draw == Draw::Shape && drawn.version == 2, "{drawn:?}");
        let own = l.set_own_variant(&drawn, "dark", disc()).await.unwrap();
        assert_eq!(own.own, ["dark"]);
        assert!(l.image_path(&own, "dark").unwrap().to_string_lossy().contains("own-"));

        // Declining and removing what was downloaded: the uploaded one stays.
        l.set_consent(false, true).await.unwrap();
        assert!(l.by_id(up.id).await.unwrap().has);
        let gone = l.by_id(down.id).await.unwrap();
        assert!(!gone.has && gone.status == LogoStatus::Pending && gone.version == 10, "{gone:?}");
        assert_eq!(l.consent().await.unwrap(), wms_pictures::logos::Consent::No);

        // The redraw at start runs once and records that it did.
        l.remake_variants().await.unwrap();
        let after = l.by_id(up.id).await.unwrap();
        assert!(after.version > own.version);
        assert_eq!(store.setting("logoMatteVersion").await.unwrap().as_deref(), Some("2"));
        let seen = l.lookup(&[LogoRef { kind: "network".into(), name: "local  access".into() }], false).await.unwrap();
        assert_eq!(seen[0].id, up.id);
        drop(dir);
    }
}
