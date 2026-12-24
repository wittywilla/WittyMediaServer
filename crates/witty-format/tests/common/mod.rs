// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the tests share. Every title in them is made up.

#![allow(dead_code, clippy::unwrap_used)]

use std::io::{Cursor, Write};

use serde_json::{Value, json};
use witty_format::{Package, WITTYAUDIO, WITTYINFO};

pub const NOW: &str = "2026-12-24T18:00:00Z";

pub fn png() -> Vec<u8> {
    let img = image::RgbImage::from_pixel(4, 6, image::Rgb([200, 30, 30]));
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// An archive as the format wants it: the manifest first and stored, then these members.
pub fn zip_with(manifest: &str, members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut all = vec![("manifest.json", manifest.as_bytes())];
    all.extend_from_slice(members);
    zip_of(&all)
}

/// An ordinary archive of these members: a `manifest.json` stored, the rest deflated.
pub fn zip_of(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, data) in members {
        let method =
            if *name == "manifest.json" { zip::CompressionMethod::Stored } else { zip::CompressionMethod::Deflated };
        z.start_file(*name, options.compression_method(method)).unwrap();
        z.write_all(data).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// A new file of a format with these fields added to it.
pub fn package(fields: Value) -> Package {
    let format = if fields["format"] == "wittyaudio" { &WITTYAUDIO } else { &WITTYINFO };
    let mut p = Package::new(format);
    p.change(|m| {
        for (k, v) in fields.as_object().unwrap() {
            m.insert(k.clone(), v.clone());
        }
    })
    .unwrap();
    p
}

pub fn info() -> Package {
    package(json!({"format": "wittyinfo"}))
}

pub fn audio() -> Package {
    package(json!({"format": "wittyaudio"}))
}
