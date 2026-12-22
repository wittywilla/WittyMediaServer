// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

/// What a picture is, told from its first bytes and not from its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureKind {
    /// JPEG.
    Jpeg,
    /// PNG, including an animated one.
    Png,
    /// GIF.
    Gif,
    /// WebP.
    Webp,
    /// BMP: recognised so it can be told from junk, served as it is, never resized here.
    Bmp,
    /// AVIF: as BMP.
    Avif,
}

impl PictureKind {
    /// The file extension, with its dot.
    pub fn ext(self) -> &'static str {
        match self {
            Self::Jpeg => ".jpg",
            Self::Png => ".png",
            Self::Gif => ".gif",
            Self::Webp => ".webp",
            Self::Bmp => ".bmp",
            Self::Avif => ".avif",
        }
    }

    /// The media type to send it as.
    pub fn mime(self) -> &'static str {
        match self {
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
            Self::Bmp => "image/bmp",
            Self::Avif => "image/avif",
        }
    }

    pub(crate) fn format(self) -> Option<image::ImageFormat> {
        match self {
            Self::Jpeg => Some(image::ImageFormat::Jpeg),
            Self::Png => Some(image::ImageFormat::Png),
            Self::Gif => Some(image::ImageFormat::Gif),
            Self::Webp => Some(image::ImageFormat::WebP),
            Self::Bmp | Self::Avif => None,
        }
    }
}

/// Tells what kind of picture some bytes are, or [`None`] for anything else.
pub fn sniff(b: &[u8]) -> Option<PictureKind> {
    if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(PictureKind::Jpeg)
    } else if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(PictureKind::Png)
    } else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        Some(PictureKind::Gif)
    } else if b.len() >= 14 && &b[..4] == b"RIFF" && &b[8..14] == b"WEBPVP" {
        Some(PictureKind::Webp)
    } else if b.starts_with(b"BM") && b.len() >= 14 {
        Some(PictureKind::Bmp)
    } else if b.len() > 12 && &b[4..8] == b"ftyp" && (&b[8..12] == b"avif" || &b[8..12] == b"avis") {
        Some(PictureKind::Avif)
    } else {
        None
    }
}

/// True for bytes that are a picture of a kind this server keeps.
pub fn is_picture(b: &[u8]) -> bool {
    sniff(b).is_some()
}

/// The extension (with its dot) of a picture a person or a web source may add: a JPEG, PNG, WebP or GIF, or [`None`].
pub fn picture_ext(b: &[u8]) -> Option<&'static str> {
    match sniff(b)? {
        PictureKind::Bmp | PictureKind::Avif => None,
        k => Some(k.ext()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn told_from_the_first_bytes() {
        let cases: [(&[u8], Option<PictureKind>); 9] = [
            (&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10, b'J', b'F', b'I', b'F'], Some(PictureKind::Jpeg)),
            (b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR", Some(PictureKind::Png)),
            (b"GIF89a\x01\0\x01\0", Some(PictureKind::Gif)),
            (b"RIFF\x24\0\0\0WEBPVP8 ", Some(PictureKind::Webp)),
            (b"BM\x36\0\0\0\0\0\0\0\x36\0\0\0", Some(PictureKind::Bmp)),
            (b"\0\0\0\x1cftypavif\0\0\0\0", Some(PictureKind::Avif)),
            (b"%PDF-1.7\n", None),
            (&[0xFF, 0xD8], None),
            (b"", None),
        ];
        for (head, want) in cases {
            assert_eq!(sniff(head), want, "{head:?}");
        }
    }

    #[test]
    fn only_four_kinds_may_be_added() {
        assert_eq!(picture_ext(b"GIF89a\x01\0\x01\0"), Some(".gif"));
        assert_eq!(picture_ext(b"BM\x36\0\0\0\0\0\0\0\x36\0\0\0"), None);
        assert!(is_picture(b"BM\x36\0\0\0\0\0\0\0\x36\0\0\0"));
    }
}
