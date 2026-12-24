// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Endings the server's own FFmpeg can read, on top of the fixed lists in [`super::kinds`].
//!
//! The fixed lists are what a scan takes whatever FFmpeg says. What FFmpeg says (its demuxers and the endings each
//! names) is added to them once it has been asked, so a missing answer never makes less playable. Nothing that
//! plainly isn't media is ever added: documents, archives, programs, subtitles, pictures, raw data, and playlists
//! and other lists that point to files or addresses.

use std::collections::BTreeSet;
use std::sync::RwLock;

/// Readers of sound alone. An ending of any other reader is taken for video.
const SOUND_READERS: &[&str] = &[
    "3dostr",
    "aa",
    "aac",
    "aax",
    "ac3",
    "ac4",
    "ace",
    "acm",
    "act",
    "adp",
    "ads",
    "adx",
    "aea",
    "afc",
    "aiff",
    "aix",
    "amr",
    "amrnb",
    "amrwb",
    "apac",
    "apc",
    "ape",
    "aptx",
    "aptx_hd",
    "argo_asf",
    "argo_brp",
    "argo_cvg",
    "ast",
    "au",
    "avr",
    "bfstm",
    "binka",
    "boa",
    "bonk",
    "brstm",
    "caf",
    "codec2",
    "codec2raw",
    "daud",
    "dcstr",
    "derf",
    "dfpwm",
    "dsf",
    "dsicin",
    "dss",
    "dts",
    "dtshd",
    "eac3",
    "epaf",
    "flac",
    "fsb",
    "fwse",
    "g722",
    "g723_1",
    "g726",
    "g726le",
    "g728",
    "g729",
    "genh",
    "gsm",
    "hca",
    "hcom",
    "ilbc",
    "iss",
    "kvag",
    "lc3",
    "libgme",
    "libopenmpt",
    "loas",
    "mca",
    "mlp",
    "mmf",
    "mp3",
    "mpc",
    "mpc8",
    "msf",
    "msp",
    "mtaf",
    "musx",
    "nistsphere",
    "nsp",
    "oma",
    "osq",
    "pp_bnk",
    "pvf",
    "qcp",
    "qoa",
    "redspark",
    "rka",
    "rsd",
    "rso",
    "sbc",
    "sdns",
    "sdr2",
    "sds",
    "sdx",
    "shn",
    "sln",
    "sol",
    "sox",
    "spdif",
    "svag",
    "svs",
    "tak",
    "truehd",
    "tta",
    "vag",
    "voc",
    "vpk",
    "vqf",
    "w64",
    "wady",
    "wav",
    "wavarc",
    "wsaud",
    "wsd",
    "wv",
    "wve",
    "xa",
    "xvag",
    "xwma",
];

/// Readers whose files are never a title: subtitles, pictures, lists and text.
const NOT_TITLES: &[&str] = &[
    "apng",
    "aqtitle",
    "ass",
    "concat",
    "dash",
    "data",
    "dvbsub",
    "dvbtxt",
    "ffmetadata",
    "filmstrip",
    "fits",
    "gif",
    "hls",
    "ico",
    "image2",
    "image2pipe",
    "imf",
    "jacosub",
    "jpegxl_anim",
    "lavfi",
    "lrc",
    "mcc",
    "microdvd",
    "mpl2",
    "mpsub",
    "pjs",
    "rawvideo",
    "rcwt",
    "realtext",
    "rtp",
    "rtsp",
    "sami",
    "sap",
    "sbg",
    "scc",
    "sdp",
    "srt",
    "stl",
    "subviewer",
    "subviewer1",
    "sup",
    "tedcaptions",
    "tty",
    "vobsub",
    "vplayer",
    "webm_dash_manifest",
    "webp_anim",
    "webvtt",
    "xbin",
    "bin",
    "adf",
    "idf",
];

/// Endings that are never taken in, whoever names them. Without the dot.
const NEVER: &[&str] = &[
    // Text, documents and programs.
    "ans", "art", "asc", "diz", "ice", "vt", "txt", "nfo", "xml", "json", "htm", "html", "pdf", "doc", "docx", "cgi",
    "vb", "c", "h", "cpp", "rs", "py", "js", "sh", "exe", "dll", "so", "bin", "img", "iso", "com", "cdata",
    // Archives.
    "zip", "rar", "7z", "tar", "gz", "bz2", "xz", // Subtitles.
    "srt", "sub", "idx", "ass", "ssa", "vtt", "webvtt", "smi", "sami", "sup", "stl", "scc", "mcc", "aqt", "mpl2",
    "pjs", "rt", "mks", "lrc", // Pictures.
    "jpg", "jpeg", "jpe", "jfif", "png", "gif", "bmp", "tif", "tiff", "webp", "avif", "heic", "heif", "jxl", "j2k",
    "mpo", "ico", "flm", // Playlists and lists that point elsewhere, and track sheets.
    "m3u", "m3u8", "pls", "xspf", "asx", "wax", "wvx", "wpl", "cue", "ccd", "toc", "concat", "ffconcat", "sdp", "mpd",
    "ism", "edl", "avs", "sbg", // Raw data, which nothing can recognise.
    "yuv", "cif", "qcif", "rgb", "v", "v210", "yuv10", "sw", "sb", "uw", "ub", "al", "ul",
];

#[derive(Default)]
struct Learned {
    video: BTreeSet<String>,
    sound: BTreeSet<String>,
}

static LEARNED: RwLock<Option<Learned>> = RwLock::new(None);

fn plain(ending: &str) -> bool {
    (1..=8).contains(&ending.len()) && ending.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Sorts what FFmpeg's readers say into video and sound endings, each with its dot. `readers` is each reader's name
/// (as `-demuxers` lists it, which may be several names with commas) and the endings it names.
pub fn sort_endings(readers: &[(String, Vec<String>)]) -> (BTreeSet<String>, BTreeSet<String>) {
    let (mut video, mut sound) = (BTreeSet::new(), BTreeSet::new());
    for (reader, endings) in readers {
        let names: Vec<&str> = reader.split(',').collect();
        if names.iter().any(|n| NOT_TITLES.contains(n) || n.ends_with("_pipe")) {
            continue;
        }
        let audio = names.iter().any(|n| SOUND_READERS.contains(n));
        for e in endings {
            let e = e.trim().to_ascii_lowercase();
            if !plain(&e) || NEVER.contains(&e.as_str()) {
                continue;
            }
            if audio {
                sound.insert(format!(".{e}"))
            } else {
                video.insert(format!(".{e}"))
            };
        }
    }
    (video, sound)
}

/// Takes in what FFmpeg said, in place of what it said before.
pub fn learn(readers: &[(String, Vec<String>)]) {
    let (video, sound) = sort_endings(readers);
    if let Ok(mut l) = LEARNED.write() {
        *l = Some(Learned { video, sound });
    }
}

/// Whether FFmpeg named this ending (lower case, with its dot) as video.
pub(super) fn learned_video(ending: &str) -> bool {
    LEARNED.read().is_ok_and(|l| l.as_ref().is_some_and(|l| l.video.contains(ending)))
}

/// Whether FFmpeg named this ending (lower case, with its dot) as sound.
pub(super) fn learned_sound(ending: &str) -> bool {
    LEARNED.read().is_ok_and(|l| l.as_ref().is_some_and(|l| l.sound.contains(ending)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reader(name: &str, endings: &str) -> (String, Vec<String>) {
        (name.to_owned(), endings.split(',').map(str::to_owned).collect())
    }

    #[test]
    fn media_is_taken_and_nothing_else() {
        let (video, sound) = sort_endings(&[
            reader("matroska,webm", "mkv,mk3d,mka,mks,webm"),
            reader("mpjpeg", "mjpg"),
            reader("tta", "tta"),
            reader("srt", "srt"),
            reader("tty", "ans,txt,nfo"),
            reader("vobsub", "idx"),
            reader("jpegxl_anim", "jxl"),
            reader("png_pipe", "png"),
            reader("siff", "vb,son"),
            reader("mov,mp4,m4a,3gp,3g2,mj2", "mov,ism,avif,heic,psp"),
        ]);
        let v: Vec<&str> = video.iter().map(String::as_str).collect();
        assert_eq!(v, [".mjpg", ".mk3d", ".mka", ".mkv", ".mov", ".psp", ".son", ".webm"]);
        assert_eq!(sound.into_iter().collect::<Vec<_>>(), [".tta"]);
    }
}
