// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The owner's own picture beside the server's name. It is a file in the data folder's `branding`, which backups take,
//! and the setting `brandLogo` holds its name. Every picture gets a name of its own, so a change shows at once.

use std::{io::Cursor, path::PathBuf};

use axum::response::{IntoResponse, Response};
use http::{HeaderValue, StatusCode, header};
use wms_api::Problem;
use wms_core::{Mark, MarkKind, SettingsChange};
use wms_pictures::PictureKind;

use crate::{App, api};

/// The setting that holds the picture's file name. Empty or missing for none.
const SETTING: &str = "brandLogo";

/// The largest file taken, in megabytes.
pub(crate) const MAX_MB: u64 = 2;

/// The shortest and longest a side may be.
const SIDES: std::ops::RangeInclusive<u32> = 16..=4096;

/// A drawing's kind.
const SVG: &str = "image/svg+xml";

/// The picture's kind, for a name this module gave. The setting may come from a backup, so it is checked here.
fn kind(name: &str) -> Option<&'static str> {
    let rest = name.strip_prefix("logo-")?;
    let (made, kind) = [(".png", "image/png"), (".jpg", "image/jpeg"), (".svg", SVG)]
        .into_iter()
        .find_map(|(ext, kind)| Some((rest.strip_suffix(ext)?, kind)))?;
    (!made.is_empty() && made.bytes().all(|b| b.is_ascii_digit())).then_some(kind)
}

/// The picture as it is kept, with its extension, or why it can't be used.
fn cleaned(bytes: &[u8]) -> Result<(Vec<u8>, &'static str), Problem> {
    let refuse = |why: &str| Problem::new(StatusCode::BAD_REQUEST, "invalid", "That picture can't be used").detail(why);
    let other = || refuse("Use a PNG, JPEG, WebP or SVG picture.");
    let Some(found) = wms_pictures::sniff(bytes) else {
        // A drawing is kept without anything active: scripts, event handlers, links and outside references. It can be
        // drawn at any size, but it has to say its shape.
        let clean = wms_pictures::sanitize_svg(bytes).map_err(|_| other())?;
        let (width, height) = wms_pictures::svg_size(clean.as_bytes());
        if width == 0 || height == 0 {
            return Err(refuse("The drawing has to say its size, in a width and height or a viewBox."));
        }
        return Ok((clean.into_bytes(), ".svg"));
    };
    if !matches!(found, PictureKind::Png | PictureKind::Jpeg | PictureKind::Webp) {
        return Err(other());
    }
    let header = wms_pictures::read_header(Cursor::new(bytes)).map_err(|_| refuse("The picture is damaged."))?;
    if !SIDES.contains(&header.width) || !SIDES.contains(&header.height) {
        return Err(refuse("Each side has to be 16 to 4096 pixels."));
    }
    wms_pictures::clean_picture(bytes).map_err(|_| refuse("The picture is damaged."))
}

impl App {
    fn brand_folder(&self) -> Result<PathBuf, Problem> {
        let place =
            self.place.as_ref().ok_or_else(|| api::unavailable("This server has no data folder to keep it in"))?;
        Ok(place.place.data.join("branding"))
    }

    /// The name of the picture there is.
    async fn brand_name(&self) -> Result<Option<String>, Problem> {
        let mut kept = self.core.stored(vec![SETTING.to_owned()]).await.map_err(api::problem)?;
        Ok(kept.remove(SETTING).filter(|name| kind(name).is_some()))
    }

    /// Where apps get the owner's picture, when there is one.
    pub(crate) async fn brand_address(&self) -> Result<Option<String>, Problem> {
        Ok(self.brand_name().await?.map(|name| format!("/api/v2/server/logo?v={name}")))
    }

    /// The picture, to send.
    pub(crate) async fn brand_picture(&self) -> Result<Response, Problem> {
        let nothing = || Problem::not_found().detail("This server has no picture of its own.");
        let name = self.brand_name().await?.ok_or_else(nothing)?;
        let bytes = tokio::fs::read(self.brand_folder()?.join(&name)).await.map_err(|_| nothing())?;
        let kind = kind(&name).unwrap_or("image/png");
        // The file may have come from a backup, so a drawing is cleaned on its way out as well.
        let bytes = match kind {
            SVG => wms_pictures::sanitize_svg(&bytes).map_err(|_| nothing())?.into_bytes(),
            _ => bytes,
        };
        let headers = [
            (header::CONTENT_TYPE, HeaderValue::from_static(kind)),
            // The address changes with the picture.
            (header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=86400")),
            (header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(wms_pictures::SVG_CSP)),
            (header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
        ];
        Ok((headers, bytes).into_response())
    }

    /// Keeps this picture in place of the one there is, and shows it beside the name.
    pub(crate) async fn set_brand_picture(&self, bytes: Vec<u8>) -> Result<(), Problem> {
        let folder = self.brand_folder()?;
        let into = folder.clone();
        let kept = tokio::task::spawn_blocking(move || {
            let (bytes, ext) = cleaned(&bytes)?;
            let name = format!("logo-{}{ext}", jiff::Timestamp::now().as_microsecond());
            wms_pictures::write_atomic(&into.join(&name), &bytes).map_err(|e| Problem::internal(&e))?;
            Ok::<_, Problem>(name)
        });
        let name = kept.await.map_err(|e| Problem::internal(&e))??;
        let change = SettingsChange {
            name_mark: Some(Mark { kind: MarkKind::Image, text: None }),
            stored: vec![(SETTING.into(), name.clone())],
            ..SettingsChange::default()
        };
        self.core.change_settings(change).await.map_err(api::problem)?;
        clear(folder, Some(name)).await;
        Ok(())
    }

    /// Takes the picture away.
    pub(crate) async fn remove_brand_picture(&self) -> Result<(), Problem> {
        let folder = self.brand_folder()?;
        let change = SettingsChange { stored: vec![(SETTING.into(), String::new())], ..SettingsChange::default() };
        self.core.change_settings(change).await.map_err(api::problem)?;
        clear(folder, None).await;
        Ok(())
    }
}

/// Deletes the pictures that aren't shown any more. One that can't be deleted now goes with the next change.
async fn clear(folder: PathBuf, keep: Option<String>) {
    let Ok(mut files) = tokio::fs::read_dir(&folder).await else { return };
    while let Ok(Some(file)) = files.next_entry().await {
        let name = file.file_name().to_string_lossy().into_owned();
        if kind(&name).is_some()
            && keep.as_ref() != Some(&name)
            && let Err(error) = tokio::fs::remove_file(file.path()).await
        {
            tracing::warn!(%error, "an old picture of the server couldn't be deleted");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{cleaned, kind};

    const OPEN: &str =
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 4 4""#;

    #[test]
    fn a_hostile_drawing_is_kept_without_what_makes_it_so() {
        let rect = r#"<rect width="4" height="4"/>"#;
        for hostile in [
            format!("{OPEN}><script>alert(1)</script>{rect}</svg>"),
            format!(r#"{OPEN} onload="alert(1)">{rect}</svg>"#),
            format!(r#"{OPEN}><rect width="4" height="4" onclick="alert(1)"/></svg>"#),
            format!(r#"{OPEN}><foreignObject><iframe src="https://evil.test"/></foreignObject>{rect}</svg>"#),
            format!(r#"{OPEN}><a href="https://evil.test">{rect}</a>{rect}</svg>"#),
            format!(r#"{OPEN}><use xlink:href="https://evil.test/x.svg#a"/>{rect}</svg>"#),
            format!(r#"{OPEN}><image href="data:image/svg+xml;base64,AAAA"/>{rect}</svg>"#),
            format!(r#"{OPEN}><use href="data:image/svg+xml;base64,AAAA"/>{rect}</svg>"#),
            format!("{OPEN}><style>@import url(https://evil.test/x.css);</style>{rect}</svg>"),
            format!(r#"{OPEN}><rect width="4" height="4" fill="url(https://evil.test/x)"/></svg>"#),
        ] {
            let (kept, ext) = cleaned(hostile.as_bytes()).unwrap_or_else(|_| panic!("{hostile}"));
            let kept = String::from_utf8(kept).expect("text");
            assert_eq!(ext, ".svg");
            assert!(kept.contains("<rect"), "{kept}");
            let low = kept.to_lowercase();
            for word in ["script", "onload", "onclick", "alert", "foreignobject", "iframe", "evil", "data:", "import"] {
                assert!(!low.contains(word), "{word} is still in {kept}");
            }
        }
    }

    #[test]
    fn what_is_no_picture_is_refused() {
        for wrong in ["", "hello", "<html><script>1</script></html>", "<svg/>", "GIF89a"] {
            assert!(cleaned(wrong.as_bytes()).is_err(), "{wrong}");
        }
    }

    #[test]
    fn only_a_name_of_ours_is_read() {
        assert_eq!(kind("logo-17.png"), Some("image/png"));
        assert_eq!(kind("logo-17.jpg"), Some("image/jpeg"));
        assert_eq!(kind("logo-17.svg"), Some("image/svg+xml"));
        for other in
            ["", "logo-.png", "logo-../../x.png", "logo-1.svgz", "logo-x.svg", "x.png", "logo-1/2.png", "1766400000"]
        {
            assert_eq!(kind(other), None, "{other}");
        }
    }
}
