// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A small native tag reader, so a scan does not need ffprobe for audio: ID3v2 (2.2, 2.3, 2.4) and ID3v1 (MP3), FLAC
//! Vorbis comments and pictures, MP4 `ilst` atoms. Only the pieces wanted are read, by seeking past the rest, and
//! every length is checked against a cap so a crafted file can't make the reader allocate or loop without end.
//!
//! The tags come out as the same lower-case keys ffprobe gives (title, artist, album, album_artist, track, disc, date,
//! genre, comment, isrc, musicbrainz_trackid, itunesadvisory, rating, ...), so [`super::tags`] reads either.

use std::collections::BTreeMap;
use std::io::{self, Read, Seek, SeekFrom};

/// The largest text frame, comment or atom read.
const MAX_TEXT: u64 = 1 << 20;
/// The largest picture read.
pub const MAX_PICTURE: u64 = 32 << 20;
/// The most frames, blocks or atoms walked in one file.
const MAX_WALK: usize = 20_000;
/// The largest ID3v2 tag read whole (when it needs un-unsynchronising).
const MAX_WHOLE_TAG: u64 = 16 << 20;

/// What was found in a file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NativeTags {
    /// "mp3", "flac" or "mp4".
    pub format: &'static str,
    /// Tags with lower-case keys.
    pub tags: BTreeMap<String, String>,
    /// Whether the file holds a picture (use [`read_picture`] to get it).
    pub has_picture: bool,
}

/// A picture taken from a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// "image/jpeg", "image/png", ... as the file says (sniffed when it does not).
    pub mime: String,
    /// The picture's bytes.
    pub data: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Id3,
    Flac,
    Mp4,
}

fn sniff<R: Read + Seek>(r: &mut R) -> io::Result<Option<Kind>> {
    r.seek(SeekFrom::Start(0))?;
    let mut h = [0u8; 12];
    let n = read_up_to(r, &mut h)?;
    let h = &h[..n];
    Ok(if h.starts_with(b"ID3") {
        Some(Kind::Id3)
    } else if h.starts_with(b"fLaC") {
        Some(Kind::Flac)
    } else if n >= 12 && &h[4..8] == b"ftyp" {
        Some(Kind::Mp4)
    } else if n >= 2 && h[0] == 0xFF && h[1] & 0xE0 == 0xE0 {
        Some(Kind::Id3) // a bare MP3: only an ID3v1 tag can be there
    } else {
        None
    })
}

fn read_up_to<R: Read>(r: &mut R, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

fn read_exact_vec<R: Read>(r: &mut R, len: u64, cap: u64) -> io::Result<Vec<u8>> {
    if len > cap {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "too large"));
    }
    let mut v = vec![0u8; len as usize];
    r.read_exact(&mut v)?;
    Ok(v)
}

/// Reads the tags of an MP3, FLAC or MP4/M4A file. Ok(None) when the file is none of these.
pub fn read_tags<R: Read + Seek>(r: &mut R) -> io::Result<Option<NativeTags>> {
    let Some(kind) = sniff(r)? else { return Ok(None) };
    let mut out = NativeTags::default();
    match kind {
        Kind::Id3 => {
            out.format = "mp3";
            let mut pic = false;
            id3v2(r, &mut out.tags, &mut pic, false)?;
            out.has_picture = pic;
            if out.tags.is_empty() {
                id3v1(r, &mut out.tags)?;
            }
        }
        Kind::Flac => {
            out.format = "flac";
            let mut pic = false;
            flac(r, &mut out.tags, &mut pic, false)?;
            out.has_picture = pic;
        }
        Kind::Mp4 => {
            out.format = "mp4";
            let mut pic = false;
            mp4(r, &mut out.tags, &mut pic, false)?;
            out.has_picture = pic;
        }
    }
    Ok(Some(out))
}

/// Takes the embedded cover from an MP3 (APIC), FLAC (PICTURE) or MP4 (covr) file, preferring the front cover.
pub fn read_picture<R: Read + Seek>(r: &mut R) -> io::Result<Option<(Picture, bool)>> {
    let Some(kind) = sniff(r)? else { return Ok(None) };
    let mut tags = BTreeMap::new();
    let mut pic = false;
    let found = match kind {
        Kind::Id3 => id3v2(r, &mut tags, &mut pic, true)?,
        Kind::Flac => flac(r, &mut tags, &mut pic, true)?,
        Kind::Mp4 => mp4(r, &mut tags, &mut pic, true)?,
    };
    Ok(found.map(|p| (p, true)))
}

/// The embedded cover of a file, or None.
pub fn embedded_picture<R: Read + Seek>(r: &mut R) -> io::Result<Option<Picture>> {
    Ok(read_picture(r)?.map(|(p, _)| p))
}

/// The type of an image from its first bytes: "image/jpeg", "image/png", "image/gif", "image/webp", "image/bmp".
pub fn sniff_image(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if b.starts_with(b"GIF8") {
        Some("image/gif")
    } else if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some("image/webp")
    } else if b.starts_with(b"BM") {
        Some("image/bmp")
    } else {
        None
    }
}

fn picture_of(mime: &str, data: Vec<u8>) -> Picture {
    let mime = match mime.to_lowercase().as_str() {
        "jpg" | "jpeg" | "image/jpg" => "image/jpeg".to_owned(),
        "png" => "image/png".to_owned(),
        m if m.starts_with("image/") => m.to_owned(),
        _ => String::new(),
    };
    let mime =
        if mime.is_empty() || mime == "image/" { sniff_image(&data).unwrap_or("image/jpeg").to_owned() } else { mime };
    Picture { mime, data }
}

// ---- ID3

const GENRES: [&str; 80] = [
    "Blues",
    "Classic Rock",
    "Country",
    "Dance",
    "Disco",
    "Funk",
    "Grunge",
    "Hip-Hop",
    "Jazz",
    "Metal",
    "New Age",
    "Oldies",
    "Other",
    "Pop",
    "R&B",
    "Rap",
    "Reggae",
    "Rock",
    "Techno",
    "Industrial",
    "Alternative",
    "Ska",
    "Death Metal",
    "Pranks",
    "Soundtrack",
    "Euro-Techno",
    "Ambient",
    "Trip-Hop",
    "Vocal",
    "Jazz+Funk",
    "Fusion",
    "Trance",
    "Classical",
    "Instrumental",
    "Acid",
    "House",
    "Game",
    "Sound Clip",
    "Gospel",
    "Noise",
    "AlternRock",
    "Bass",
    "Soul",
    "Punk",
    "Space",
    "Meditative",
    "Instrumental Pop",
    "Instrumental Rock",
    "Ethnic",
    "Gothic",
    "Darkwave",
    "Techno-Industrial",
    "Electronic",
    "Pop-Folk",
    "Eurodance",
    "Dream",
    "Southern Rock",
    "Comedy",
    "Cult",
    "Gangsta",
    "Top 40",
    "Christian Rap",
    "Pop/Funk",
    "Jungle",
    "Native American",
    "Cabaret",
    "New Wave",
    "Psychedelic",
    "Rave",
    "Showtunes",
    "Trailer",
    "Lo-Fi",
    "Tribal",
    "Acid Punk",
    "Acid Jazz",
    "Polka",
    "Retro",
    "Musical",
    "Rock & Roll",
    "Hard Rock",
];

/// "(17)", "17" or "(17)Rock" as a genre name; other text as it is.
fn id3_genre(v: &str) -> String {
    let t = v.trim();
    let inner = t
        .strip_prefix('(')
        .and_then(|s| s.split_once(')'))
        .map_or(t, |(n, rest)| if rest.is_empty() { n } else { rest });
    match inner.parse::<usize>() {
        Ok(n) if n < GENRES.len() => GENRES[n].to_owned(),
        _ => inner.to_owned(),
    }
}

fn syncsafe(b: &[u8]) -> u64 {
    b.iter().take(4).fold(0u64, |a, &x| (a << 7) | u64::from(x & 0x7F))
}

fn be32(b: &[u8]) -> u64 {
    b.iter().take(4).fold(0u64, |a, &x| (a << 8) | u64::from(x))
}

fn unsync(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        out.push(data[i]);
        if data[i] == 0xFF && data.get(i + 1) == Some(&0) {
            i += 1;
        }
        i += 1;
    }
    out
}

/// Text in an ID3 encoding byte's terms, up to the first NUL terminator for each string; returns the strings.
fn id3_strings(enc: u8, data: &[u8]) -> Vec<String> {
    let decode = |b: &[u8]| -> String {
        match enc {
            1 | 2 => {
                let (le, body) = if b.starts_with(&[0xFF, 0xFE]) {
                    (true, &b[2..])
                } else if b.starts_with(&[0xFE, 0xFF]) {
                    (false, &b[2..])
                } else {
                    (enc == 1, b)
                };
                crate::subtitles::text::decode_utf16(body, le)
            }
            3 => String::from_utf8_lossy(b).into_owned(),
            _ => b.iter().map(|&c| char::from(c)).collect(),
        }
    };
    let wide = matches!(enc, 1 | 2);
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < data.len() {
        let end_here = if wide {
            i + 1 < data.len() && data[i] == 0 && data[i + 1] == 0 && (i - start) % 2 == 0
        } else {
            data[i] == 0
        };
        if end_here {
            out.push(decode(&data[start..i]));
            i += if wide { 2 } else { 1 };
            start = i;
        } else {
            i += 1;
        }
    }
    if start < data.len() {
        out.push(decode(&data[start..]));
    }
    out.into_iter().map(|s| s.trim().to_owned()).collect()
}

fn id3_key(id: &str) -> Option<&'static str> {
    Some(match id {
        "TIT2" | "TT2" => "title",
        "TPE1" | "TP1" => "artist",
        "TALB" | "TAL" => "album",
        "TPE2" | "TP2" => "album_artist",
        "TRCK" | "TRK" => "track",
        "TPOS" | "TPA" => "disc",
        "TDRC" | "TYER" | "TYE" => "date",
        "TDOR" | "TORY" => "originaldate",
        "TCON" | "TCO" => "genre",
        "TSRC" | "TSR" => "isrc",
        _ => return None,
    })
}

fn put(tags: &mut BTreeMap<String, String>, key: &str, value: String) {
    if !value.is_empty() {
        tags.entry(key.to_lowercase()).or_insert(value);
    }
}

fn id3_frame(id: &str, body: &[u8], tags: &mut BTreeMap<String, String>) {
    let Some((&enc, rest)) = body.split_first() else { return };
    match id {
        "TXXX" | "TXX" => {
            let parts = id3_strings(enc, rest);
            if let [desc, value, ..] = parts.as_slice() {
                put(tags, desc, value.clone());
            }
        }
        "COMM" | "COM" => {
            // language (3 bytes), a short description, then the text.
            let parts = id3_strings(enc, rest.get(3..).unwrap_or(&[]));
            let text = if parts.len() >= 2 { parts[1..].join(" ") } else { parts.first().cloned().unwrap_or_default() };
            put(tags, "comment", text);
        }
        "UFID" => {
            // owner, NUL, identifier bytes.
            if let Some(nul) = rest.iter().position(|&c| c == 0)
                && rest[..nul].starts_with(b"http://musicbrainz.org")
            {
                put(tags, "musicbrainz_trackid", String::from_utf8_lossy(&rest[nul + 1..]).trim().to_owned());
            }
        }
        _ => {
            if let Some(key) = id3_key(id) {
                let v = id3_strings(enc, rest).into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>();
                let v = if key == "genre" { v.iter().map(|g| id3_genre(g)).collect::<Vec<_>>() } else { v };
                put(tags, key, v.join("; "));
            }
        }
    }
}

/// An APIC / PIC frame's picture and its type (3 is the front cover).
fn id3_picture(old_style: bool, body: &[u8]) -> Option<(u8, Picture)> {
    let (&enc, rest) = body.split_first()?;
    let (mime, rest) = if old_style {
        (String::from_utf8_lossy(rest.get(..3)?).into_owned(), &rest[3..])
    } else {
        let nul = rest.iter().position(|&c| c == 0)?;
        (String::from_utf8_lossy(&rest[..nul]).into_owned(), &rest[nul + 1..])
    };
    let (&kind, rest) = rest.split_first()?;
    // The description ends with one NUL, or two for 16-bit text.
    let data = if matches!(enc, 1 | 2) {
        let mut i = 0;
        while i + 1 < rest.len() && !(rest[i] == 0 && rest[i + 1] == 0 && i % 2 == 0) {
            i += 1;
        }
        rest.get(i + 2..)?
    } else {
        let nul = rest.iter().position(|&c| c == 0)?;
        &rest[nul + 1..]
    };
    (!data.is_empty()).then(|| (kind, picture_of(&mime, data.to_vec())))
}

/// Walks an ID3v2 tag at the start of the stream. With `want_picture`, returns the best picture instead of caring for
/// text frames.
fn id3v2<R: Read + Seek>(
    r: &mut R,
    tags: &mut BTreeMap<String, String>,
    has_pic: &mut bool,
    want_picture: bool,
) -> io::Result<Option<Picture>> {
    r.seek(SeekFrom::Start(0))?;
    let mut h = [0u8; 10];
    if read_up_to(r, &mut h)? < 10 || &h[..3] != b"ID3" {
        return Ok(None);
    }
    let version = h[3];
    if !(2..=4).contains(&version) {
        return Ok(None);
    }
    let flags = h[5];
    let size = syncsafe(&h[6..10]);
    if flags & 0x80 != 0 {
        // The whole tag was made unsynchronised: read it and undo that, then walk it in memory.
        let raw = read_exact_vec(r, size, MAX_WHOLE_TAG)?;
        let data = unsync(&raw);
        let mut cur = io::Cursor::new(data);
        return id3_frames(&mut cur, version, flags & 0x7F, tags, has_pic, want_picture, 0);
    }
    id3_frames(r, version, flags, tags, has_pic, want_picture, size)
}

fn id3_frames<R: Read + Seek>(
    r: &mut R,
    version: u8,
    flags: u8,
    tags: &mut BTreeMap<String, String>,
    has_pic: &mut bool,
    want_picture: bool,
    size_hint: u64,
) -> io::Result<Option<Picture>> {
    let start = r.stream_position()?;
    let total = if size_hint > 0 { size_hint } else { r.seek(SeekFrom::End(0))?.saturating_sub(start) };
    r.seek(SeekFrom::Start(start))?;
    let end = start + total;
    let mut pos = start;
    if flags & 0x40 != 0 && version >= 3 {
        // An extended header: skip it.
        let mut e = [0u8; 4];
        r.read_exact(&mut e)?;
        let skip = if version == 4 { syncsafe(&e).saturating_sub(4) } else { be32(&e) };
        pos += 4 + skip;
        r.seek(SeekFrom::Start(pos))?;
    }
    let head_len: u64 = if version == 2 { 6 } else { 10 };
    let mut best: Option<(u8, Picture)> = None;
    for _ in 0..MAX_WALK {
        if pos + head_len > end {
            break;
        }
        let mut fh = [0u8; 10];
        r.seek(SeekFrom::Start(pos))?;
        if read_up_to(r, &mut fh[..head_len as usize])? < head_len as usize || fh[0] == 0 {
            break; // padding
        }
        let (id, size, fflags) = if version == 2 {
            (String::from_utf8_lossy(&fh[..3]).into_owned(), be32(&[0, fh[3], fh[4], fh[5]]), 0u16)
        } else {
            let size = if version == 4 { syncsafe(&fh[4..8]) } else { be32(&fh[4..8]) };
            (String::from_utf8_lossy(&fh[..4]).into_owned(), size, u16::from(fh[8]) << 8 | u16::from(fh[9]))
        };
        let body_at = pos + head_len;
        if body_at + size > end {
            break;
        }
        pos = body_at + size;
        let unusable = if version == 4 { fflags & 0x000C != 0 } else { version == 3 && fflags & 0x00C0 != 0 };
        if unusable {
            continue; // compressed or encrypted
        }
        let is_picture = matches!(id.as_str(), "APIC" | "PIC");
        if is_picture {
            *has_pic = true;
        }
        let wanted = if want_picture {
            is_picture
        } else {
            id.starts_with('T') || matches!(id.as_str(), "COMM" | "COM" | "UFID")
        };
        let cap = if is_picture { MAX_PICTURE } else { MAX_TEXT };
        if !wanted || size > cap || size == 0 {
            continue;
        }
        r.seek(SeekFrom::Start(body_at))?;
        let mut body = read_exact_vec(r, size, cap)?;
        if version == 4 {
            if fflags & 0x0001 != 0 && body.len() >= 4 {
                body.drain(..4); // data length indicator
            }
            if fflags & 0x0002 != 0 {
                body = unsync(&body);
            }
        }
        if is_picture {
            if let Some((kind, pic)) = id3_picture(version == 2, &body)
                && best.as_ref().is_none_or(|(k, _)| kind == 3 && *k != 3)
            {
                best = Some((kind, pic));
            }
        } else {
            id3_frame(&id, &body, tags);
        }
    }
    Ok(best.map(|(_, p)| p))
}

fn id3v1<R: Read + Seek>(r: &mut R, tags: &mut BTreeMap<String, String>) -> io::Result<()> {
    let len = r.seek(SeekFrom::End(0))?;
    if len < 128 {
        return Ok(());
    }
    r.seek(SeekFrom::Start(len - 128))?;
    let mut b = [0u8; 128];
    r.read_exact(&mut b)?;
    if &b[..3] != b"TAG" {
        return Ok(());
    }
    let text = |s: &[u8]| -> String {
        let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
        crate::subtitles::text::decode_text(&s[..end]).trim().to_owned()
    };
    put(tags, "title", text(&b[3..33]));
    put(tags, "artist", text(&b[33..63]));
    put(tags, "album", text(&b[63..93]));
    put(tags, "date", text(&b[93..97]));
    if b[125] == 0 && b[126] != 0 {
        put(tags, "track", b[126].to_string());
        put(tags, "comment", text(&b[97..125]));
    } else {
        put(tags, "comment", text(&b[97..127]));
    }
    if let Some(g) = GENRES.get(usize::from(b[127])) {
        put(tags, "genre", (*g).to_owned());
    }
    Ok(())
}

// ---- Vorbis comments and FLAC

/// Parses a Vorbis comment block (vendor, then NAME=value lines) into lower-case keys. A repeated key joins with "; ".
pub fn parse_vorbis_comments(b: &[u8], tags: &mut BTreeMap<String, String>) {
    let le32 = |at: usize| -> Option<usize> {
        b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize)
    };
    let Some(vendor) = le32(0) else { return };
    let mut at = 4usize.saturating_add(vendor);
    let Some(count) = le32(at) else { return };
    at += 4;
    for _ in 0..count.min(10_000) {
        let Some(len) = le32(at) else { break };
        at += 4;
        let Some(line) = at.checked_add(len).and_then(|e| b.get(at..e)) else { break };
        at += len;
        let line = String::from_utf8_lossy(line);
        if let Some((k, v)) = line.split_once('=') {
            let key = match k.to_lowercase().as_str() {
                "albumartist" => "album_artist".to_owned(),
                "tracknumber" => "track".to_owned(),
                "discnumber" => "disc".to_owned(),
                other => other.to_owned(),
            };
            let v = v.trim();
            if !v.is_empty() {
                tags.entry(key)
                    .and_modify(|e| {
                        e.push_str("; ");
                        e.push_str(v)
                    })
                    .or_insert_with(|| v.to_owned());
            }
        }
    }
}

fn flac<R: Read + Seek>(
    r: &mut R,
    tags: &mut BTreeMap<String, String>,
    has_pic: &mut bool,
    want_picture: bool,
) -> io::Result<Option<Picture>> {
    r.seek(SeekFrom::Start(4))?;
    let mut best: Option<(u32, Picture)> = None;
    for _ in 0..MAX_WALK {
        let mut h = [0u8; 4];
        if read_up_to(r, &mut h)? < 4 {
            break;
        }
        let last = h[0] & 0x80 != 0;
        let kind = h[0] & 0x7F;
        let len = be32(&[0, h[1], h[2], h[3]]);
        let here = r.stream_position()?;
        match kind {
            4 if !want_picture && len <= MAX_TEXT * 4 => {
                let body = read_exact_vec(r, len, MAX_TEXT * 4)?;
                parse_vorbis_comments(&body, tags);
            }
            6 => {
                *has_pic = true;
                if want_picture && len <= MAX_PICTURE {
                    let body = read_exact_vec(r, len, MAX_PICTURE)?;
                    if let Some((t, p)) = flac_picture(&body)
                        && best.as_ref().is_none_or(|(k, _)| t == 3 && *k != 3)
                    {
                        best = Some((t, p));
                    }
                }
            }
            _ => {}
        }
        if last {
            break;
        }
        r.seek(SeekFrom::Start(here + len))?;
    }
    Ok(best.map(|(_, p)| p))
}

fn flac_picture(b: &[u8]) -> Option<(u32, Picture)> {
    let u = |at: usize| -> Option<u32> { b.get(at..at + 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]])) };
    let kind = u(0)?;
    let mime_len = u(4)? as usize;
    let mime = String::from_utf8_lossy(b.get(8..8usize.checked_add(mime_len)?)?).into_owned();
    let at = 8 + mime_len;
    let desc_len = u(at)? as usize;
    let at = at.checked_add(4)?.checked_add(desc_len)?.checked_add(16)?;
    let data_len = u(at)? as usize;
    let data = b.get(at + 4..at.checked_add(4)?.checked_add(data_len)?)?;
    (!data.is_empty()).then(|| (kind, picture_of(&mime, data.to_vec())))
}

// ---- MP4

fn box_header<R: Read + Seek>(r: &mut R, limit: u64) -> io::Result<Option<(u64, [u8; 4], u64)>> {
    let at = r.stream_position()?;
    if at + 8 > limit {
        return Ok(None);
    }
    let mut h = [0u8; 8];
    if read_up_to(r, &mut h)? < 8 {
        return Ok(None);
    }
    let mut size = be32(&h[..4]);
    let kind = [h[4], h[5], h[6], h[7]];
    let mut head = 8;
    if size == 1 {
        let mut e = [0u8; 8];
        r.read_exact(&mut e)?;
        size = u64::from_be_bytes(e);
        head = 16;
    } else if size == 0 {
        size = limit - at;
    }
    if size < head || at + size > limit {
        return Ok(None);
    }
    Ok(Some((at + head, kind, at + size)))
}

/// Finds a child box of this name between the current position and `end`: (content start, content end).
fn find_box<R: Read + Seek>(r: &mut R, name: &[u8; 4], end: u64) -> io::Result<Option<(u64, u64)>> {
    for _ in 0..MAX_WALK {
        let Some((body, kind, next)) = box_header(r, end)? else { return Ok(None) };
        if &kind == name {
            return Ok(Some((body, next)));
        }
        r.seek(SeekFrom::Start(next))?;
    }
    Ok(None)
}

fn mp4_key(kind: [u8; 4]) -> Option<&'static str> {
    Some(match &kind {
        b"\xA9nam" => "title",
        b"\xA9ART" => "artist",
        b"\xA9alb" => "album",
        b"aART" => "album_artist",
        b"\xA9day" => "date",
        b"\xA9gen" => "genre",
        b"\xA9cmt" => "comment",
        b"desc" => "description",
        b"rtng" => "rating",
        _ => return None,
    })
}

fn mp4<R: Read + Seek>(
    r: &mut R,
    tags: &mut BTreeMap<String, String>,
    has_pic: &mut bool,
    want_picture: bool,
) -> io::Result<Option<Picture>> {
    let len = r.seek(SeekFrom::End(0))?;
    r.seek(SeekFrom::Start(0))?;
    let Some((mut at, moov_end)) = find_box(r, b"moov", len)? else { return Ok(None) };
    r.seek(SeekFrom::Start(at))?;
    let Some((udta, udta_end)) = find_box(r, b"udta", moov_end)? else { return Ok(None) };
    at = udta;
    r.seek(SeekFrom::Start(at))?;
    let Some((meta, meta_end)) = find_box(r, b"meta", udta_end)? else { return Ok(None) };
    r.seek(SeekFrom::Start(meta + 4))?; // a full box: version and flags
    let Some((ilst, ilst_end)) = find_box(r, b"ilst", meta_end)? else { return Ok(None) };
    r.seek(SeekFrom::Start(ilst))?;
    let mut picture = None;
    for _ in 0..MAX_WALK {
        let Some((body, kind, next)) = box_header(r, ilst_end)? else { break };
        let result = mp4_item(r, kind, body, next, tags, has_pic, want_picture);
        if let Ok(Some(p)) = result {
            picture = Some(p);
        }
        r.seek(SeekFrom::Start(next))?;
    }
    Ok(picture)
}

/// Reads one `data` box inside an item: (type flags, payload).
fn data_box<R: Read + Seek>(r: &mut R, end: u64, cap: u64) -> io::Result<Option<(u32, Vec<u8>)>> {
    let Some((body, kind, next)) = box_header(r, end)? else { return Ok(None) };
    if &kind != b"data" || next < body + 8 {
        return Ok(None);
    }
    let mut h = [0u8; 8];
    r.read_exact(&mut h)?;
    let flags = be32(&[0, h[1], h[2], h[3]]) as u32;
    Ok(Some((flags, read_exact_vec(r, next - body - 8, cap)?)))
}

fn mp4_item<R: Read + Seek>(
    r: &mut R,
    kind: [u8; 4],
    body: u64,
    end: u64,
    tags: &mut BTreeMap<String, String>,
    has_pic: &mut bool,
    want_picture: bool,
) -> io::Result<Option<Picture>> {
    r.seek(SeekFrom::Start(body))?;
    if &kind == b"covr" {
        *has_pic = true;
        if !want_picture {
            return Ok(None);
        }
        return Ok(data_box(r, end, MAX_PICTURE)?.map(|(flags, data)| {
            picture_of(
                match flags {
                    14 => "image/png",
                    27 => "image/bmp",
                    _ => "image/jpeg",
                },
                data,
            )
        }));
    }
    if want_picture {
        return Ok(None);
    }
    match &kind {
        b"trkn" | b"disk" => {
            if let Some((_, d)) = data_box(r, end, MAX_TEXT)?
                && d.len() >= 6
            {
                let n = u16::from_be_bytes([d[2], d[3]]);
                let total = u16::from_be_bytes([d[4], d[5]]);
                let v = if total > 0 { format!("{n}/{total}") } else { n.to_string() };
                put(tags, if &kind == b"trkn" { "track" } else { "disc" }, v);
            }
        }
        b"gnre" => {
            if let Some((_, d)) = data_box(r, end, MAX_TEXT)?
                && d.len() >= 2
                && let Some(g) = GENRES.get(usize::from(u16::from_be_bytes([d[0], d[1]])).saturating_sub(1))
            {
                put(tags, "genre", (*g).to_owned());
            }
        }
        b"rtng" => {
            if let Some((_, d)) = data_box(r, end, MAX_TEXT)?
                && let Some(&v) = d.first()
            {
                put(tags, "rating", v.to_string());
            }
        }
        b"----" => {
            // mean, name, data
            let (mut mean_name, mut value) = (String::new(), None);
            for _ in 0..8 {
                let Some((b, k, n)) = box_header(r, end)? else { break };
                match &k {
                    b"name" if n > b + 4 => {
                        r.seek(SeekFrom::Start(b + 4))?;
                        mean_name = String::from_utf8_lossy(&read_exact_vec(r, n - b - 4, 256)?).into_owned();
                    }
                    b"data" => {
                        r.seek(SeekFrom::Start(b - 8))?;
                        value = data_box(r, n, MAX_TEXT)?;
                    }
                    _ => {}
                }
                r.seek(SeekFrom::Start(n))?;
            }
            if let Some((_, d)) = value
                && !mean_name.is_empty()
            {
                put(tags, &mean_name, String::from_utf8_lossy(&d).trim().to_owned());
            }
        }
        k => {
            if let Some(key) = mp4_key(*k)
                && let Some((_, d)) = data_box(r, end, MAX_TEXT)?
                && key != "rating"
            {
                put(tags, key, String::from_utf8_lossy(&d).trim().to_owned());
            }
        }
    }
    Ok(None)
}

/// Reads the tags of a file on disk. Ok(None) when it is not a format this reader knows.
pub fn read_tags_file(path: &std::path::Path) -> io::Result<Option<NativeTags>> {
    read_tags(&mut std::io::BufReader::new(std::fs::File::open(path)?))
}

/// The embedded cover of a file on disk.
pub fn embedded_picture_file(path: &std::path::Path) -> io::Result<Option<Picture>> {
    embedded_picture(&mut std::io::BufReader::new(std::fs::File::open(path)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use io::Cursor;

    fn text_frame(id: &str, text: &str) -> Vec<u8> {
        let mut body = vec![3u8];
        body.extend(text.as_bytes());
        frame(id, &body)
    }

    fn frame(id: &str, body: &[u8]) -> Vec<u8> {
        let mut f = id.as_bytes().to_vec();
        let n = body.len();
        f.extend([(n >> 21 & 0x7F) as u8, (n >> 14 & 0x7F) as u8, (n >> 7 & 0x7F) as u8, (n & 0x7F) as u8, 0, 0]);
        f.extend(body);
        f
    }

    fn id3(frames: &[Vec<u8>]) -> Vec<u8> {
        let body: Vec<u8> = frames.concat();
        let n = body.len() + 20; // some padding
        let mut t = b"ID3\x04\x00\x00".to_vec();
        t.extend([(n >> 21 & 0x7F) as u8, (n >> 14 & 0x7F) as u8, (n >> 7 & 0x7F) as u8, (n & 0x7F) as u8]);
        t.extend(body);
        t.extend([0u8; 20]);
        t.extend([0xFF, 0xFB, 0x90, 0x00]); // the start of a frame of sound
        t
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n0000";

    fn apic(kind: u8, data: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8];
        b.extend(b"image/png\0");
        b.push(kind);
        b.extend(b"cover\0");
        b.extend(data);
        frame("APIC", &b)
    }

    #[test]
    fn id3v2_text_and_picture() {
        let mut txxx = vec![3u8];
        txxx.extend(b"ITUNESADVISORY\x001");
        let file = id3(&[
            text_frame("TIT2", "Dawn"),
            text_frame("TPE1", "Mira Vale"),
            text_frame("TALB", "Low Tide"),
            text_frame("TPE2", "Mira Vale"),
            text_frame("TRCK", "3/12"),
            text_frame("TPOS", "1/2"),
            text_frame("TDRC", "2011-05-01"),
            text_frame("TCON", "(17)"),
            frame("TXXX", &txxx),
            apic(0, b"other"),
            apic(3, PNG),
        ]);
        let got = read_tags(&mut Cursor::new(file.clone())).expect("reads").expect("known");
        assert_eq!(got.format, "mp3");
        let t = &got.tags;
        assert_eq!(
            (t["title"].as_str(), t["artist"].as_str(), t["album"].as_str(), t["album_artist"].as_str()),
            ("Dawn", "Mira Vale", "Low Tide", "Mira Vale")
        );
        assert_eq!(
            (t["track"].as_str(), t["disc"].as_str(), t["date"].as_str(), t["genre"].as_str()),
            ("3/12", "1/2", "2011-05-01", "Rock")
        );
        assert_eq!(t["itunesadvisory"], "1");
        assert!(got.has_picture);
        let pic = embedded_picture(&mut Cursor::new(file)).expect("reads").expect("picture");
        assert_eq!((pic.mime.as_str(), pic.data.as_slice()), ("image/png", PNG));
    }

    #[test]
    fn id3v2_utf16_and_v1() {
        let mut body = vec![1u8, 0xFF, 0xFE];
        for u in "Caf\u{E9}".encode_utf16() {
            body.extend(u.to_le_bytes());
        }
        let got = read_tags(&mut Cursor::new(id3(&[frame("TIT2", &body)]))).expect("reads").expect("known");
        assert_eq!(got.tags["title"], "Café");
        let mut v1 = vec![0xFF, 0xFB, 0x90, 0x00, 0, 0, 0, 0];
        let mut tag = [0u8; 128];
        tag[..3].copy_from_slice(b"TAG");
        tag[3..7].copy_from_slice(b"Song");
        tag[33..38].copy_from_slice(b"Artst");
        tag[126] = 7;
        tag[127] = 8;
        v1.extend(tag);
        let got = read_tags(&mut Cursor::new(v1)).expect("reads").expect("known");
        assert_eq!(
            (
                got.tags["title"].as_str(),
                got.tags["artist"].as_str(),
                got.tags["track"].as_str(),
                got.tags["genre"].as_str()
            ),
            ("Song", "Artst", "7", "Jazz")
        );
    }

    fn vorbis(lines: &[&str]) -> Vec<u8> {
        let mut b = 4u32.to_le_bytes().to_vec();
        b.extend(b"test");
        b.extend((lines.len() as u32).to_le_bytes());
        for l in lines {
            b.extend((l.len() as u32).to_le_bytes());
            b.extend(l.as_bytes());
        }
        b
    }

    fn block(kind: u8, last: bool, body: &[u8]) -> Vec<u8> {
        let n = body.len();
        let mut b = vec![kind | if last { 0x80 } else { 0 }, (n >> 16) as u8, (n >> 8) as u8, n as u8];
        b.extend(body);
        b
    }

    #[test]
    fn flac_comments_and_picture() {
        let mut pic = 3u32.to_be_bytes().to_vec();
        pic.extend(9u32.to_be_bytes());
        pic.extend(b"image/png");
        pic.extend(0u32.to_be_bytes());
        pic.extend([0u8; 16]);
        pic.extend((PNG.len() as u32).to_be_bytes());
        pic.extend(PNG);
        let mut f = b"fLaC".to_vec();
        f.extend(block(0, false, &[0u8; 34]));
        f.extend(block(
            4,
            false,
            &vorbis(&[
                "TITLE=Dawn",
                "ARTIST=Mira Vale",
                "ALBUMARTIST=Mira Vale",
                "TRACKNUMBER=3",
                "DISCNUMBER=1",
                "ARTIST=Guest",
                "ITUNESADVISORY=2",
            ]),
        ));
        f.extend(block(6, true, &pic));
        let got = read_tags(&mut Cursor::new(f.clone())).expect("reads").expect("known");
        assert_eq!(
            (
                got.tags["title"].as_str(),
                got.tags["artist"].as_str(),
                got.tags["album_artist"].as_str(),
                got.tags["track"].as_str()
            ),
            ("Dawn", "Mira Vale; Guest", "Mira Vale", "3")
        );
        assert_eq!(got.tags["itunesadvisory"], "2");
        assert!(got.has_picture);
        assert_eq!(embedded_picture(&mut Cursor::new(f)).expect("reads").expect("pic").data, PNG);
    }

    fn mp4_box(kind: &[u8], body: &[u8]) -> Vec<u8> {
        let mut b = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        b.extend(kind);
        b.extend(body);
        b
    }

    fn data(flags: u32, payload: &[u8]) -> Vec<u8> {
        let mut b = flags.to_be_bytes().to_vec();
        b.extend([0u8; 4]);
        b.extend(payload);
        mp4_box(b"data", &b)
    }

    #[test]
    fn mp4_ilst_and_cover() {
        let mut trkn = vec![0u8, 0, 0, 3, 0, 12, 0, 0];
        let items = [
            mp4_box(b"\xA9nam", &data(1, b"Dawn")),
            mp4_box(b"\xA9ART", &data(1, b"Mira Vale")),
            mp4_box(b"aART", &data(1, b"Mira Vale")),
            mp4_box(b"\xA9alb", &data(1, b"Low Tide")),
            mp4_box(b"trkn", &data(0, &trkn)),
            mp4_box(b"rtng", &data(21, &[4])),
            mp4_box(b"covr", &data(14, PNG)),
        ]
        .concat();
        trkn.clear();
        let mut meta = vec![0u8; 4];
        meta.extend(mp4_box(b"ilst", &items));
        let moov = mp4_box(b"moov", &mp4_box(b"udta", &mp4_box(b"meta", &meta)));
        let mut f = mp4_box(b"ftyp", b"M4A \0\0\0\0M4A ");
        f.extend(mp4_box(b"free", &[0u8; 100]));
        f.extend(moov);
        let got = read_tags(&mut Cursor::new(f.clone())).expect("reads").expect("known");
        assert_eq!(got.format, "mp4");
        let t = &got.tags;
        assert_eq!(
            (t["title"].as_str(), t["artist"].as_str(), t["album"].as_str(), t["track"].as_str(), t["rating"].as_str()),
            ("Dawn", "Mira Vale", "Low Tide", "3/12", "4")
        );
        assert!(got.has_picture);
        let pic = embedded_picture(&mut Cursor::new(f)).expect("reads").expect("pic");
        assert_eq!((pic.mime.as_str(), pic.data.as_slice()), ("image/png", PNG));
    }

    #[test]
    fn crafted_files_are_refused_quietly() {
        assert_eq!(read_tags(&mut Cursor::new(b"plain text".to_vec())).expect("reads"), None);
        for junk in [
            b"ID3\x04\x00\x00\x7F\x7F\x7F\x7F".to_vec(),
            b"ID3\x04\x00\x80\x00\x00\x00\x05abcde".to_vec(),
            [b"fLaC".as_slice(), &[4, 0xFF, 0xFF, 0xFF, 1, 2, 3]].concat(),
            [b"\0\0\0\x18ftypM4A ".as_slice(), &[0xFF; 20]].concat(),
            b"\0\0\0\x10ftypM4A \0\0\0\0\0\0\0\x00moov".to_vec(),
        ] {
            let _ = read_tags(&mut Cursor::new(junk.clone()));
            let _ = embedded_picture(&mut Cursor::new(junk));
        }
    }
}
