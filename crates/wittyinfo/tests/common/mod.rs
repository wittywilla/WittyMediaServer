// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the tests share. Every title in them is made up.

#![allow(dead_code, clippy::unwrap_used)]

use std::io::{Cursor, Write};
use std::path::Path;
use std::process::{Command, Output};

/// A real picture of the given size.
pub fn picture(format: image::ImageFormat, w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(w, h, image::Rgb([200, 30, 30]));
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, format).unwrap();
    out.into_inner()
}

pub fn png() -> Vec<u8> {
    picture(image::ImageFormat::Png, 4, 6)
}

/// An archive of these members, deflated.
pub fn zip_of(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in members {
        z.start_file(*name, options).unwrap();
        z.write_all(data).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// The program, with none of its variables from the surroundings.
pub fn wittyinfo() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_wittyinfo"));
    c.env_remove("WITTYINFO_AUTHOR").env_remove("WITTYINFO_FFPROBE");
    c
}

pub fn run(c: &mut Command) -> (i32, String, String) {
    let Output { status, stdout, stderr } = c.output().unwrap();
    (
        status.code().unwrap_or(-1),
        String::from_utf8_lossy(&stdout).into_owned(),
        String::from_utf8_lossy(&stderr).into_owned(),
    )
}

/// A script that answers as ffprobe would, for a video of `seconds`, with two chapters.
#[cfg(unix)]
pub fn stand_in_ffprobe(dir: &Path, name: &str, seconds: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    let json = format!(
        r#"{{"format":{{"duration":"{seconds}"}},"chapters":[{{"start_time":"0.000000","tags":{{"title":"Arrival"}}}},{{"start_time":"60.5"}}]}}"#
    );
    // Written and closed by a child, so that running it at once can't find it still open for writing.
    let script = format!("#!/bin/sh\ncat <<'END'\n{json}\nEND\n");
    let status =
        Command::new("sh").args(["-c", "printf %s \"$1\" > \"$2\"", "sh", &script]).arg(&path).status().unwrap();
    assert!(status.success());
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}
