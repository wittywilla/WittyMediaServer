// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Host calls about the server's disks and hardware, and about the module's own version: files beside an item
//! (`writeBeside`, `readBeside`, `deleteBeside`), where an item is (`getItemLocation`), the video encoders
//! (`getEncoders`) and `reportVersion`.

use axum::{
    http::header,
    response::{IntoResponse, Response},
};
use jiff::Timestamp;
use rusqlite::params;
use witty_api::{
    Problem,
    host::{Encoder, EncoderApi, EncoderList, ItemLocation, VersionReport},
};

use crate::{Inner, Modules, data::Failed, host::Call, native::apart};

/// The largest file beside an item, in bytes.
const MOST_BESIDE: usize = 8 << 20;

/// How many failures in a day, with nothing that worked since the first, put the version before back.
const FAILURES: i64 = 3;

/// The software video encoders a module is told of when FFmpeg has them, best first.
const SOFTWARE: [(&str, &str); 4] = [("libx264", "h264"), ("libx265", "hevc"), ("libsvtav1", "av1"), ("libopenh264", "h264")];

/// Refuses a name that isn't a file's name alone.
fn plain_name(name: &str) -> Result<(), Problem> {
    let odd = name.is_empty()
        || matches!(name, "." | "..")
        || name.len() > 255
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control);
    if odd {
        return Err(Problem::new(400, "WM4034", "Not a file's name", "give the name alone, with no folder"));
    }
    Ok(())
}

/// The interface an encoder's name says does the work.
fn api_of(name: &str) -> Option<EncoderApi> {
    Some(match name.rsplit_once('_')?.1 {
        "nvenc" => EncoderApi::Nvenc,
        "qsv" => EncoderApi::Qsv,
        "vaapi" => EncoderApi::Vaapi,
        "videotoolbox" => EncoderApi::Videotoolbox,
        "amf" => EncoderApi::Amf,
        "v4l2m2m" => EncoderApi::V4l2m2m,
        _ => return None,
    })
}

impl Inner {
    /// The patterns of names the module may write beside items.
    fn beside_patterns(&self, c: &Call) -> Result<Vec<String>, Problem> {
        let m = self.module_of(c)?;
        Ok(m.manifest.permission("files.writeBeside").map(|p| p.beside.clone()).unwrap_or_default())
    }

    /// `writeBeside`.
    pub(crate) async fn write_beside(&self, c: &Call, id: String, name: String, data: Vec<u8>) -> Result<(), Problem> {
        plain_name(&name)?;
        if data.len() > MOST_BESIDE {
            return Err(Problem::new(413, "WM3003", "The body is too large", "at most 8 MiB"));
        }
        let patterns = self.beside_patterns(c)?;
        // What whoever the call acts for may not see isn't there.
        self.found(c, &id).await?;
        self.catalogue()?.beside_put(c.module.clone(), patterns, id.clone(), name.clone(), data).await?;
        self.note_file(c, "file-written", format!("beside item {id}: {name}")).await
    }

    /// `readBeside`.
    pub(crate) async fn read_beside(&self, c: &Call, id: String, name: String) -> Result<Response, Problem> {
        plain_name(&name)?;
        let patterns = self.beside_patterns(c)?;
        self.found(c, &id).await?;
        let bytes = self.catalogue()?.beside_get(c.module.clone(), patterns, id, name).await?;
        Ok(([(header::CONTENT_TYPE, "application/octet-stream")], bytes).into_response())
    }

    /// `deleteBeside`.
    pub(crate) async fn delete_beside(&self, c: &Call, id: String, name: String) -> Result<(), Problem> {
        plain_name(&name)?;
        let patterns = self.beside_patterns(c)?;
        self.found(c, &id).await?;
        self.catalogue()?.beside_delete(c.module.clone(), patterns, id.clone(), name.clone()).await?;
        self.note_file(c, "file-deleted", format!("beside item {id}: {name}")).await
    }

    /// `getItemLocation`: for a helper process alone, which the sandbox lets read the libraries.
    pub(crate) async fn item_location(&self, c: &Call, id: String) -> Result<ItemLocation, Problem> {
        let m = self.module_of(c)?;
        if !m.manifest.processes.get(&c.process).is_some_and(|p| p.helper) {
            let why = "only a helper process is told where an item is";
            return Err(Problem::new(403, "WM2003", "The module may not do this", why));
        }
        self.found(c, &id).await?;
        let none = || Problem::new(404, "WM4001", "It isn't there", format!("the item {id:?} is no file on disk"));
        let path = self.catalogue()?.location(id.clone()).await?.ok_or_else(none)?;
        // Only what the process's box lets it read: the libraries the module is for, links followed.
        let opened = self.opened_libraries(&c.module, &m.manifest).await?;
        let real = path.clone();
        let inside = apart(move || {
            dunce::canonicalize(real).is_ok_and(|real| opened.iter().any(|folder| real.starts_with(folder)))
        });
        if !inside.await? {
            return Err(none());
        }
        Ok(ItemLocation { path: path.to_string_lossy().into_owned() })
    }

    /// `getEncoders`: what was found to work on this computer's graphics chip, then what FFmpeg does on the processor.
    pub(crate) fn encoders(&self) -> Result<EncoderList, Problem> {
        let starting = |why: &str| {
            Problem::new(503, "WM5004", "The server is starting", why).fix("Ask again in a little while.")
        };
        let t = self.transcoding.get().ok_or_else(|| starting("it doesn't know its encoders yet"))?;
        let mut encoders = Vec::new();
        if let Some(report) = t.sessions.config().selector.report() {
            if !report.done {
                return Err(starting("the hardware encoders are still being tested"));
            }
            for e in report.encoders.into_iter().filter(|e| e.working) {
                let Some(api) = api_of(&e.name) else { continue };
                let codec = e.name.split('_').next().unwrap_or_default().to_owned();
                encoders.push(Encoder { name: e.name, codec, api, hardware: true });
            }
        }
        for (name, codec) in SOFTWARE {
            if t.tools.has_encoder(name) {
                let (name, codec) = (name.to_owned(), codec.to_owned());
                encoders.push(Encoder { name, codec, api: EncoderApi::Software, hardware: false });
            }
        }
        Ok(EncoderList { encoders })
    }

    /// `reportVersion`.
    pub(crate) async fn report_version(&self, c: &Call, b: VersionReport) -> Result<(), Problem> {
        let version = self.module_of(c)?.manifest.version.clone();
        let reason = b.reason.map(|r| r.trim().to_owned()).filter(|r| !r.is_empty());
        if reason.as_ref().is_some_and(|r| r.chars().count() > 1000) || !b.works && reason.is_none() {
            return Err(Problem::mismatch("reason is 1 to 1000 characters, and needed when it doesn't work"));
        }
        let (module, at, now) = (c.module.clone(), version.clone(), Timestamp::now().as_second());
        let works = b.works;
        let failed = self.db.write(move |tx| {
            if works {
                tx.execute("DELETE FROM module_reports WHERE module = ?1 AND version = ?2", params![module, at])?;
                return Ok::<_, Failed>(0);
            }
            tx.execute("DELETE FROM module_reports WHERE module = ?1 AND at <= ?2", params![module, now - 86_400])?;
            tx.execute(
                "INSERT INTO module_reports (module, version, at, reason) VALUES (?1, ?2, ?3, ?4)",
                params![module, at, now, reason.unwrap_or_default()],
            )?;
            let sql = "SELECT count(*) FROM module_reports WHERE module = ?1 AND version = ?2";
            let count: i64 = tx.query_row(sql, params![module, at], |r| r.get(0))?;
            if count >= FAILURES {
                tx.execute("DELETE FROM module_reports WHERE module = ?1 AND version = ?2", params![module, at])?;
            }
            Ok(count)
        });
        if failed.await? >= FAILURES {
            Modules::gave_up(&self.me, c.module.clone(), version, "it reported that it doesn't work".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{api_of, plain_name};

    #[test]
    fn a_name_beside_an_item_is_a_name_alone() {
        assert!(plain_name("game.sav").is_ok());
        for bad in ["", ".", "..", "a/b", "a\\b", "c:d", "a\nb", &"x".repeat(256)] {
            assert!(plain_name(bad).is_err_and(|p| p.code == "WM4034"), "{bad:?}");
        }
        assert!(api_of("h264_nvenc").is_some() && api_of("libx264").is_none() && api_of("h264_mf").is_none());
    }
}
