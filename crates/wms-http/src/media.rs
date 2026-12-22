// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What FFmpeg and the other tools on this computer can do, looked up when first asked for.

use std::{path::PathBuf, sync::Arc};

use tokio::sync::OnceCell;
use witty_client_api::types::{MediaCodec, MediaFormat, MediaTypes};
use wms_media::{Locate, Tools, catalogue, hw};

#[derive(Debug, Clone)]
struct Found {
    version: Option<String>,
    demuxers: hw::NameList,
}

/// Cloning it shares what was found.
#[derive(Debug, Clone)]
pub(crate) struct Media {
    locate: Locate,
    found: Arc<OnceCell<Found>>,
}

impl Media {
    pub(crate) fn new(locate: Locate) -> Media {
        Media { locate, found: Arc::default() }
    }

    /// FFmpeg, started once. When it can't be found nothing is kept, so installing it is noticed.
    async fn ffmpeg(&self) -> Option<&Found> {
        let look = || async {
            let tools = Tools::locate(self.locate.clone()).await?;
            let demuxers = hw::decoders::ask(&tools.ffmpeg, "-demuxers", hw::parse_demuxers).await;
            // One that wouldn't start is asked again next time.
            match tools.version {
                Some(version) => Ok(Found { version: Some(version), demuxers }),
                None => Err(wms_media::MediaError::NotFound("FFmpeg didn't answer".into())),
            }
        };
        match self.found.get_or_try_init(look).await {
            Ok(found) => Some(found),
            Err(error) => {
                tracing::warn!(%error, "FFmpeg can't be asked what it plays");
                None
            }
        }
    }

    /// The formats and codecs, with what this computer can do. `admin` says whether to tell which FFmpeg it is.
    pub(crate) async fn types(&self, admin: bool) -> MediaTypes {
        let ffmpeg = self.ffmpeg().await;
        let djvu = on_path("ddjvu", self.locate.path_var.clone());
        let list = catalogue::get();
        let formats = list.formats.iter().map(|f| MediaFormat {
            id: f.id.clone(),
            name: f.name.clone(),
            category: f.category.clone(),
            extensions: f.extensions.clone(),
            mime: f.mime.clone(),
            libraries: f.libraries.clone(),
            plays: f.plays.clone(),
            plays_text: f.plays_text().into(),
            needs: f.needs.clone(),
            notes: f.notes.clone(),
            folder: f.folder.then_some(true),
            available: f.available(ffmpeg.map(|t| (t.version.as_deref().unwrap_or_default(), &t.demuxers)), djvu),
        });
        let codecs = list.codecs.iter().map(|c| MediaCodec {
            id: c.id.clone(),
            name: c.name.clone(),
            kind: c.kind.clone(),
            notes: c.notes.clone(),
            text: c.text,
            browser: c.browser,
        });
        MediaTypes {
            version: list.version,
            ffmpeg: ffmpeg.filter(|_| admin).and_then(|t| t.version.clone()),
            formats: formats.collect(),
            codecs: codecs.collect(),
        }
    }
}

fn on_path(program: &str, path: Option<std::ffi::OsString>) -> bool {
    let file = if cfg!(windows) { format!("{program}.exe") } else { program.to_owned() };
    let path = path.or_else(|| std::env::var_os("PATH")).unwrap_or_default();
    std::env::split_paths(&path).any(|dir: PathBuf| dir.join(&file).is_file())
}
