// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A file that truly can't be read, said in plain words: what it is (container and codec), why, and what to do next.
//! Encrypted media is not this: it is refused with words of its own, and nothing looks for a way around that.

use std::io::Read;
use std::path::Path;

use crate::info::{MediaInfo, StreamKind};

/// The code of the problem, in the API and in a library's list.
pub const CODE: &str = "unreadable_media";

/// What a person is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable {
    /// What the file is and why it can't be read.
    pub detail: String,
    /// The next step.
    pub fix: String,
}

/// The container a file starts as, by its first bytes, when it is one that is easily told.
fn container_of_start(b: &[u8]) -> Option<&'static str> {
    let at = |off: usize, sig: &[u8]| b.get(off..off + sig.len()) == Some(sig);
    Some(match () {
        () if at(0, &[0x1A, 0x45, 0xDF, 0xA3]) => "Matroska",
        () if at(4, b"ftyp") || at(4, b"moov") || at(4, b"mdat") => "MP4",
        () if at(0, b"RIFF") && at(8, b"AVI ") => "AVI",
        () if at(0, b"RIFF") && at(8, b"WAVE") => "WAV",
        () if at(0, b"OggS") => "Ogg",
        () if at(0, b"FLV") => "Flash video",
        () if at(0, &[0x30, 0x26, 0xB2, 0x75]) => "Windows Media",
        () if at(0, b".RMF") => "RealMedia",
        () if at(0, b"fLaC") => "FLAC",
        () if at(0, &[0, 0, 1, 0xBA]) => "MPEG",
        () if at(0, &[0x47]) && at(188, &[0x47]) => "MPEG transport stream",
        () => return None,
    })
}

/// FFmpeg's name for a container in the words people use.
fn container_name(ffmpeg: &str) -> String {
    match ffmpeg.split(',').next().unwrap_or_default() {
        "matroska" => "Matroska".into(),
        "mov" => "MP4".into(),
        "asf" => "Windows Media".into(),
        "mpegts" => "MPEG transport stream".into(),
        "mpeg" => "MPEG".into(),
        "rm" => "RealMedia".into(),
        other => other.to_ascii_uppercase(),
    }
}

/// The codec of the picture, or else of the sound: its name, or the tag the file gives it when FFmpeg has no name.
fn codec_of(info: &MediaInfo) -> Option<String> {
    let stream = info.video().or_else(|| info.streams.iter().find(|s| s.kind == StreamKind::Audio))?;
    if !matches!(stream.codec.as_str(), "" | "none" | "unknown") {
        return Some(stream.codec.to_ascii_uppercase());
    }
    let tag = stream.codec_tag.trim();
    (!tag.is_empty() && !tag.starts_with('[')).then(|| format!("tagged \u{201c}{tag}\u{201d}"))
}

/// Whether a file's details name nothing that can be decoded: no picture and no sound with a codec.
pub fn has_nothing_to_decode(info: &MediaInfo) -> bool {
    !info.streams.iter().any(|s| {
        matches!(s.kind, StreamKind::Video | StreamKind::Audio) && !matches!(s.codec.as_str(), "" | "none" | "unknown")
    })
}

/// Whether it was the box around FFmpeg that failed, before FFmpeg saw the file.
fn box_failed(failure: &str) -> bool {
    ["sandbox_apply", "sandbox-exec:", "FFmpeg's box:", "wms child shim:"].iter().any(|said| failure.contains(said))
}

/// Says why `path` can't be read. `failure` is what FFmpeg or ffprobe said, and `info` what was read of it, if any.
/// Nothing of the failure's own text is passed on, as it can name files and folders.
pub fn explain(path: &Path, failure: &str, info: Option<&MediaInfo>) -> Unreadable {
    if box_failed(failure) {
        return Unreadable {
            detail: "FFmpeg's sandbox didn't start, so FFmpeg didn't either. Nothing is wrong with the file.".into(),
            fix: "Restart the server. If this comes back, run \"wittymediaserver doctor\", which says what is missing."
                .into(),
        };
    }
    let mut head = [0u8; 200];
    // Only a plain file is looked at: opening a pipe would wait for ever.
    let read = std::fs::metadata(path).is_ok_and(|m| m.is_file())
        && std::fs::File::open(path).and_then(|mut f| f.read(&mut head)).is_ok();
    let known = info
        .map(|i| i.container.as_str())
        .filter(|c| !c.is_empty())
        .map(container_name)
        .or_else(|| read.then(|| container_of_start(&head)).flatten().map(str::to_owned));
    let ending = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
    let what = match (&known, &ending) {
        (Some(c), _) => format!("This is a {c} file"),
        (None, Some(e)) => format!("This is a .{e} file whose container can't be told"),
        (None, None) => "This file has no ending, and its container can't be told".to_owned(),
    };
    let codec = info.and_then(codec_of);
    let what = match &codec {
        None if known.is_none() => match &ending {
            Some(e) => format!("What is in this .{e} file couldn't be recognized"),
            None => "What is in this file couldn't be recognized".to_owned(),
        },
        Some(c) => format!("{what} with the {c} codec"),
        None => format!("{what}, with a codec that can't be told"),
    };
    let said = failure.to_ascii_lowercase();
    let complete = "Replace it with a complete copy, then scan the library again.";
    let convert =
        "Convert it with the program that made it, or replace it with another copy, then scan the library again.";
    let (why, fix) = if said.contains("moov atom not found") {
        ("Its index is missing, as in a recording or a download that didn't finish", complete)
    } else if said.contains("no such file") {
        ("It isn't there any more", "Check that its drive is connected, then scan the library again.")
    } else if said.contains("permission denied") {
        ("The server isn't allowed to open it", "Give the server's account permission to read it, then scan again.")
    } else if said.contains("took") && said.contains("long") {
        ("Reading it took too long", "Try again. If it keeps happening, replace it with another copy.")
    } else if said.contains("whitelist") {
        ("What is in it isn't video or sound the server will open", "Check that this is the file you meant to add.")
    } else if said.contains("no length") {
        ("How long it is can't be found out, so it can't be converted", complete)
    } else if info.is_some_and(has_nothing_to_decode) {
        ("The server's FFmpeg has no decoder for it", convert)
    } else {
        ("The server's FFmpeg can't make sense of it, so it may be damaged or not a media file", convert)
    };
    Unreadable { detail: format!("{what}. {why}."), fix: fix.to_owned() }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_box_that_didnt_start_isnt_blamed_on_the_file() {
        for said in [
            "ffprobe: exit code 71: sandbox-exec: sandbox_apply: Operation not permitted",
            "ffprobe: exit code 127: FFmpeg's box: C:\\x: permission denied",
        ] {
            let said = explain(Path::new("/a.mkv"), said, None);
            assert!(said.detail.contains("Nothing is wrong with the file"), "{}", said.detail);
        }
    }

    #[test]
    fn it_says_what_the_file_is_and_what_to_do() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("half.mp4");
        std::fs::write(&path, b"\0\0\0\x18ftypisom....").unwrap();
        let said = explain(&path, "ffprobe: exit code 1: moov atom not found /secret/place", None);
        assert!(said.detail.starts_with("This is a MP4 file, with a codec that can't be told. Its index is missing"));
        assert!(!said.detail.contains("secret") && said.fix.contains("complete copy"), "{said:?}");
        let words = dir.path().join("words.mkv");
        std::fs::write(&words, "just words").unwrap();
        let said = explain(&words, "Invalid data found when processing input", None);
        assert!(said.detail.starts_with("What is in this .mkv file couldn't be recognized. "), "{said:?}");
    }
}
