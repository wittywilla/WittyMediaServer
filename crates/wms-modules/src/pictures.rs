// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A store module's icon and screenshots, fetched by the server, as the web app's page may load nothing from another
//! host. Only an address out of a verified catalogue is asked: an `https` one on the host of the catalogue, at a
//! public address. What arrives has to be the picture the catalogue describes. It is kept in the store's folder, and
//! checked again whenever it is read.

use std::{io::Write as _, path::Path};

use sha2::{Digest, Sha256};
use witty_hostkit::catalog::{Picture, resolve};

use crate::{Error, Modules, fetch::Reach};

/// The largest picture that is served.
const LARGEST_PICTURE: u64 = 4 << 20;

/// The address of a picture, when it is an https one on the host of the store's catalogue.
fn own(catalog: &str, reference: &str) -> Option<String> {
    let at = resolve(catalog, reference)?;
    let (store, picture) = (url::Url::parse(catalog).ok()?, url::Url::parse(&at).ok()?);
    let same = picture.scheme() == "https"
        && picture.host_str() == store.host_str()
        && picture.port_or_known_default() == store.port_or_known_default();
    same.then_some(at)
}

/// The media type of bytes that are a picture of the kind the catalogue says, with its size and digest.
fn checked(bytes: &[u8], picture: &Picture) -> Result<&'static str, Error> {
    let kind = match picture.media.as_str() {
        "image/png" if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => "image/png",
        "image/jpeg" if bytes.starts_with(&[0xff, 0xd8, 0xff]) => "image/jpeg",
        "image/webp" if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP".as_slice()) => "image/webp",
        _ => return Err(other()),
    };
    let got: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    let right = bytes.len() as u64 == picture.size && got.eq_ignore_ascii_case(&picture.sha256);
    if right { Ok(kind) } else { Err(other()) }
}

fn other() -> Error {
    Error::Package("what arrived isn't the picture the store's catalogue describes".into())
}

/// Writes a file whole or not at all.
fn keep(folder: &Path, name: &str, bytes: &[u8]) -> Result<(), Error> {
    std::fs::create_dir_all(folder)?;
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    file.write_all(bytes)?;
    file.persist(folder.join(name)).map_err(|e| e.error)?;
    Ok(())
}

impl Modules {
    /// A picture of a module a store offers: its media type and bytes. Number 0 is the icon, 1 and up are the
    /// screenshots in the catalogue's order, counting only those on the store's own host. Without a store named, the
    /// first that offers the module is used, this project's own before others.
    pub async fn store_picture(
        &self,
        module: &str,
        number: usize,
        store: Option<&str>,
    ) -> Result<(&'static str, Vec<u8>), Error> {
        let missing = || Error::NotFound(module.to_owned());
        let catalogs = self.catalogs().await?;
        let named = catalogs.iter().filter(|(s, _)| store.is_none_or(|wanted| s.id == wanted));
        let (store, offered) = named
            .filter_map(|(s, c)| Some((s, c.modules.iter().find(|m| m.id == module)?)))
            .next()
            .ok_or_else(missing)?;
        let here = |p: &Picture| Some((p.clone(), own(&store.url, &p.url)?));
        let found = match number.checked_sub(1) {
            None => offered.icon.as_ref().and_then(here),
            Some(at) => offered.screenshots.iter().filter_map(here).nth(at),
        };
        let (picture, url) = found.ok_or_else(missing)?;
        // The digest names the file it is kept in, so it has to be one.
        let digest = picture.sha256.to_ascii_lowercase();
        if picture.size > LARGEST_PICTURE || digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(other());
        }
        let folder = self.0.stores.join(&store.id).join("pictures");
        if let Ok(kept) = std::fs::read(folder.join(&digest))
            && let Ok(kind) = checked(&kept, &picture)
        {
            return Ok((kind, kept));
        }
        let most = usize::try_from(picture.size).map_err(|_| other())?;
        // The public internet only, also for a store at home.
        let bytes = self.0.fetcher.small(&url, Reach::Internet, most).await?;
        let kind = checked(&bytes, &picture)?;
        if let Err(error) = keep(&folder, &digest, &bytes) {
            tracing::warn!(%error, "a store's picture couldn't be kept");
        }
        Ok((kind, bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::Fetcher;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";

    fn picture(bytes: &[u8], media: &str) -> Picture {
        Picture {
            url: "a.png".into(),
            sha256: Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect(),
            size: bytes.len() as u64,
            media: media.into(),
            width: 4,
            height: 3,
            extra: serde_json::Map::new(),
        }
    }

    #[test]
    fn only_the_picture_the_catalogue_describes_is_served() {
        assert_eq!(checked(PNG, &picture(PNG, "image/png")).expect("it's right"), "image/png");
        let wrong = Picture { sha256: "0".repeat(64), ..picture(PNG, "image/png") };
        assert!(checked(PNG, &wrong).is_err(), "another digest");
        let short = Picture { size: 3, ..picture(PNG, "image/png") };
        assert!(checked(PNG, &short).is_err(), "another size");
        let page = b"<html></html>";
        assert!(checked(page, &picture(page, "image/png")).is_err(), "not a picture");
        assert!(checked(page, &picture(page, "text/html")).is_err(), "not a kind that is shown");
        assert!(checked(PNG, &picture(PNG, "image/svg+xml")).is_err(), "no SVG");
        assert!(checked(PNG, &picture(PNG, "image/jpeg")).is_err(), "not the kind it is said to be");
    }

    #[test]
    fn a_picture_is_on_the_stores_own_host() {
        let catalog = "https://store.example/modules/catalog.json";
        assert_eq!(own(catalog, "a.png").as_deref(), Some("https://store.example/modules/a.png"));
        assert!(own(catalog, "https://elsewhere.example/a.png").is_none());
        assert!(own("http://store.example/catalog.json", "a.png").is_none(), "https only");
    }

    #[tokio::test]
    async fn a_picture_at_a_private_address_is_not_asked_for() {
        let fetcher = Fetcher::new("test").expect("a fetcher");
        let refused = wms_net::Error::AddressRefused.to_string();
        for url in ["https://127.0.0.1:1/a.png", "https://192.168.1.2/a.png", "https://169.254.169.254/a.png"] {
            let why = fetcher.small(url, Reach::Internet, 100).await.expect_err(url).to_string();
            assert!(why.contains(&refused), "{url}: {why}");
        }
    }
}
