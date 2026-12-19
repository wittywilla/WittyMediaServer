// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use crate::ImageCache;
use crate::{MAX_PICTURE_BYTES, PictureError, PictureKind, clean_picture, picture_ext};

/// The longest web address that is fetched.
const MAX_ADDRESS: usize = 2048;

/// Checks that an address may be fetched for a picture: `http` or `https`, a host, no name or password in it, no
/// spaces or control characters, and not absurdly long. Only addresses that came out of cleaned service answers are
/// passed here, and the fetching itself goes through the server's guarded client, which refuses addresses on the
/// private network and follows no redirect there; this is the first, cheap look.
pub fn web_address(s: &str) -> Result<&str, PictureError> {
    let rest = s.strip_prefix("https://").or_else(|| s.strip_prefix("http://")).ok_or(PictureError::BadAddress)?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let ok = s.len() <= MAX_ADDRESS
        && !authority.is_empty()
        && !authority.contains('@')
        && !authority.starts_with(':')
        && !s.chars().any(|c| c.is_control() || c.is_whitespace() || c == '\\');
    if ok { Ok(s) } else { Err(PictureError::BadAddress) }
}

/// A picture from the web, kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchedPicture {
    /// `cache:NAME`, to store in the item.
    pub reference: String,
    /// What it is.
    pub kind: PictureKind,
}

/// Keeps what a fetch brought, if it is a picture. The bytes (already cut off at [`MAX_PICTURE_BYTES`] by the
/// caller's reader; one byte over means the picture was too large) are checked by what they are and not by what the
/// server said or the address ended in. A page of HTML with a picture's name is refused. An animated PNG named
/// `.jpg` is a PNG. With `reencode`, the picture is written again from its pixels
/// ([`clean_picture`]), which drops anything hidden in it and fails for what cannot be decoded; without, the bytes
/// are kept as they came.
pub fn store_fetched(cache: &ImageCache, bytes: &[u8], reencode: bool) -> Result<FetchedPicture, PictureError> {
    if bytes.len() > MAX_PICTURE_BYTES {
        return Err(PictureError::TooLarge);
    }
    picture_ext(bytes).ok_or(PictureError::NotAPicture)?;
    let stored = if reencode {
        let (clean, _) = clean_picture(bytes)?;
        cache.put(&clean)?
    } else {
        cache.put(bytes)?
    };
    Ok(FetchedPicture { reference: stored.reference(), kind: stored.kind })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::test_pictures::*;

    #[test]
    fn only_plain_web_addresses_are_fetched() {
        for ok in ["https://image.example.test/t/p/w500/abc.jpg", "http://example.test:8080/a?b=c"] {
            assert_eq!(web_address(ok).unwrap(), ok);
        }
        for bad in [
            "",
            "ftp://example.test/a.jpg",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "//example.test/a.jpg",
            "https://",
            "https:///a.jpg",
            "https://user:pw@example.test/a.jpg",
            "https://example.test/a b.jpg",
            "https://example.test/a\nb.jpg",
            "https://example.test\\evil",
        ] {
            assert!(web_address(bad).is_err(), "{bad:?}");
        }
        assert!(web_address(&format!("https://e.test/{}", "a".repeat(3000))).is_err());
    }

    // Ported from the Go test: a PNG called .jpg is read as the PNG it is, and what is not a picture is not kept.
    #[test]
    fn a_picture_is_known_by_its_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let cache = ImageCache::new(dir.path());
        let png = png_rgba(600, 900, 255);
        let got = store_fetched(&cache, &png, true).unwrap();
        assert!(got.reference.starts_with("cache:pic-"));
        assert!(matches!(
            store_fetched(&cache, b"<!doctype html><title>404</title>", false),
            Err(PictureError::NotAPicture)
        ));
        assert!(matches!(store_fetched(&cache, b"", false), Err(PictureError::NotAPicture)));
        assert!(matches!(store_fetched(&cache, &vec![0u8; MAX_PICTURE_BYTES + 1], false), Err(PictureError::TooLarge)));
        // A header of a picture with nothing behind it cannot be shrunk or re-written.
        let mut cut = jpeg(100, 100);
        cut.truncate(30);
        assert!(store_fetched(&cache, &cut, true).is_err());
        assert!(store_fetched(&cache, &cut, false).is_ok(), "kept as it came when not re-encoded");
    }

    #[test]
    fn the_same_picture_from_two_places_is_kept_once() {
        let dir = tempfile::tempdir().unwrap();
        let cache = ImageCache::new(dir.path());
        let b = jpeg(50, 50);
        assert_eq!(store_fetched(&cache, &b, false).unwrap(), store_fetched(&cache, &b, false).unwrap());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
