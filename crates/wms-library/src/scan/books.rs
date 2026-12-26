// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Scanning books and comics: files that share one name in a folder are one book in several formats, and the best
//! readable one is kept (LIB-089, LIB-092, LIB-093). Reading what is inside a book belongs to the module that reads it.

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::LazyLock;

use regex_lite::Regex;
use serde_json::json;
use wms_scan::names::kinds::comic_volume;
use wms_scan::walk::WalkItem;

use super::index::{Cand, Job};
use super::job::{R, Runner};
use super::store::Draft;

/// How readable a format is: lower wins.
pub(crate) fn rank(ext: &str) -> Option<u8> {
    Some(match ext {
        "cbz" => 1,
        "epub" => 2,
        "pdf" => 3,
        "cbr" => 4,
        "cb7" => 5,
        "cbt" => 6,
        "azw3" => 7,
        "mobi" => 8,
        "azw" => 9,
        "fb2" => 10,
        "docx" => 11,
        "odt" => 12,
        "djvu" => 13,
        "doc" => 14,
        "rtf" => 15,
        "pdb" => 16,
        "html" | "htm" => 17,
        "md" | "markdown" => 18,
        "txt" => 19,
        _ => return None,
    })
}

const MIN_TEXT_BOOK: u64 = 2 << 10;

/// Digital-library leftovers that are not books of their own.
fn junk(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    ["_lcp.epub", "_jp2.zip", "_scandata.xml", "_page_numbers.json", "_text.pdf"].iter().any(|s| l.ends_with(s))
        || l.ends_with("_djvu.txt")
        || l.ends_with("_djvu.xml")
        || l.contains("_hocr")
        || l.contains("_chocr")
        || l.contains("_daisy")
}

/// Plain text names that are a book's furniture, not a book.
fn junk_text(stem: &str) -> bool {
    let l = stem.to_ascii_lowercase();
    [
        "readme",
        "read me",
        "license",
        "licence",
        "copying",
        "changelog",
        "changes",
        "history",
        "note",
        "info",
        "index",
        "toc",
        "contents",
        "author",
        "credits",
        "contributing",
        "install",
        "manifest",
        "about",
        "description",
        "comicinfo",
    ]
    .iter()
    .any(|w| l.starts_with(w))
}

static COMIC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(.*?)[\s._-]+(?:v(?:ol(?:ume)?)?\.?\s*|#|c(?:h(?:apter)?)?\.?\s*)?(\d{1,4}(?:\.\d+)?)\s*$")
        .expect("a fixed pattern")
});
static PAREN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*[\[(][^\])]*[\])]").expect("a fixed pattern"));
static YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\((\d{4})\)").expect("a fixed pattern"));

/// Whether a file is kept as a comic or as a book. A comic split into numbered volumes (`Name.cb7.001`) is a comic too.
pub(super) fn kind_of(file: &Path) -> &'static str {
    let ending = |p: &Path| p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let mut e = ending(file);
    if !e.is_empty() && e.bytes().all(|b| b.is_ascii_digit()) {
        e = file.file_stem().map(|s| ending(Path::new(s))).unwrap_or_default();
    }
    if matches!(e.as_str(), "cbz" | "cbr" | "cb7" | "cbt") { "comic" } else { "book" }
}

/// A comic's series, issue or volume number and year from its file name (LIB-092): "Paper Lanterns 145 (2023) (Digital)" is
/// series "Paper Lanterns", number "145", year 2023.
pub fn parse_comic_name(name: &str) -> (String, Option<String>, Option<i32>) {
    let year = YEAR
        .captures(name)
        .and_then(|m| m.get(1))
        .and_then(|y| y.as_str().parse::<i32>().ok())
        .filter(|y| *y > 1900 && *y < 2100);
    let clean = PAREN.replace_all(name, "").trim().to_owned();
    if let Some(m) = COMIC.captures(&clean) {
        let series = m.get(1).map_or("", |s| s.as_str()).trim().trim_end_matches([' ', '-', '_', '.']).to_owned();
        return (series, m.get(2).map(|n| n.as_str().to_owned()), year);
    }
    (clean, None, year)
}

fn pdf_string(raw: &[u8]) -> String {
    // A literal string with escapes, or UTF-16 with a byte order mark.
    let mut out = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'\\' && i + 1 < raw.len() {
            i += 1;
            out.push(match raw[i] {
                b'n' => b'\n',
                b'r' => b'\r',
                b't' => b'\t',
                other => other,
            });
        } else {
            out.push(raw[i]);
        }
        i += 1;
    }
    if out.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = out[2..].as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8(out.clone()).unwrap_or_else(|_| out.iter().map(|b| char::from(*b)).collect())
    }
}

fn hex_bytes(h: &[u8]) -> Vec<u8> {
    let digits: Vec<u8> = h.iter().filter(|b| b.is_ascii_hexdigit()).copied().collect();
    digits
        .chunks(2)
        .filter_map(|p| {
            std::str::from_utf8(p)
                .ok()
                .and_then(|s| u8::from_str_radix(s, 16).ok().or_else(|| u8::from_str_radix(&format!("{s}0"), 16).ok()))
        })
        .collect()
}

/// The title in a PDF's information dictionary, read without opening its pages (LIB-093). `None` for a PDF with no
/// title, one that is encrypted (it keeps its file name), or a file that is no PDF.
pub fn pdf_title(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut head = Vec::new();
    (&mut f).take(1 << 20).read_to_end(&mut head).ok()?;
    if !head.starts_with(b"%PDF") {
        return None;
    }
    let mut tail = Vec::new();
    if len > (2 << 20) {
        f.seek(SeekFrom::Start(len - (1 << 20))).ok()?;
        f.take(1 << 20).read_to_end(&mut tail).ok()?;
    }
    let both: Vec<&[u8]> = vec![&tail, &head];
    for hay in &both {
        if hay.windows(8).any(|w| w == b"/Encrypt") {
            return None; // a locked PDF keeps its file name as its title
        }
    }
    for hay in both {
        let mut at = 0;
        while let Some(i) = hay[at..].windows(6).position(|w| w == b"/Title") {
            let mut j = at + i + 6;
            while j < hay.len() && hay[j].is_ascii_whitespace() {
                j += 1;
            }
            at = j;
            let title = match hay.get(j) {
                Some(b'(') => {
                    let mut depth = 0;
                    let mut k = j;
                    let mut end = None;
                    while k < hay.len() {
                        match hay[k] {
                            b'\\' => k += 1,
                            b'(' => depth += 1,
                            b')' => {
                                depth -= 1;
                                if depth == 0 {
                                    end = Some(k);
                                    break;
                                }
                            }
                            _ => {}
                        }
                        k += 1;
                    }
                    end.map(|e| pdf_string(&hay[j + 1..e]))
                }
                Some(b'<') => {
                    hay[j + 1..].iter().position(|b| *b == b'>').map(|e| pdf_string(&hex_bytes(&hay[j + 1..j + 1 + e])))
                }
                _ => None,
            };
            if let Some(t) = title.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty() && t.chars().count() < 500) {
                return Some(t);
            }
        }
    }
    None
}

/// Why a book can't be read (LIB-090).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protection {
    /// A password is set on it.
    Password,
    /// Copy protection (a licence, or chapters that are scrambled).
    Copy,
}

static ENCRYPTED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<(?:\w+:)?EncryptedData\b.*?</(?:\w+:)?EncryptedData>"#).expect("a fixed pattern")
});
static ALGORITHM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?is)Algorithm\s*=\s*["']([^"']*)["']"#).expect("a fixed pattern"));
static TARGET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<(?:\w+:)?CipherReference\b[^>]*URI\s*=\s*["']([^"']*)["']"#).expect("a fixed pattern")
});

fn extension(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

/// A font file locked away does not stop a book reading; the text does.
fn is_font(name: &str) -> bool {
    matches!(
        extension(name).as_str(),
        "otf" | "ttf" | "ttc" | "woff" | "woff2" | "eot" | "pfb" | "pfa" | "dfont" | "cff" | "odttf"
    )
}

fn is_chapter(name: &str) -> bool {
    matches!(extension(name).as_str(), "xhtml" | "xht" | "html" | "htm" | "opf" | "ncx" | "xml")
}

/// The two ways a publisher scrambles an embedded font; the book's own text is untouched.
fn font_scrambling(algorithm: &str) -> bool {
    matches!(algorithm.trim(), "http://www.idpf.org/2008/embedding" | "http://ns.adobe.com/pdf/enc#RC")
}

/// Whether a chapter reads as text: scrambled data does not stay text for long.
fn reads_as_text(b: &[u8]) -> bool {
    if b.starts_with(&[0xFF, 0xFE]) || b.starts_with(&[0xFE, 0xFF]) {
        return true;
    }
    (0..4.min(b.len() + 1)).any(|cut| {
        let s = &b[..b.len() - cut];
        std::str::from_utf8(s).is_ok() && !s.contains(&0)
    })
}

/// Why an EPUB can't be read, or `None` when it can (LIB-090). Nothing here removes the protection or reads what it
/// protects. A file that isn't a ZIP at all is not this function's to judge.
pub fn epub_protection(path: &Path) -> Option<Protection> {
    let f = std::fs::File::open(path).ok()?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(f)).ok()?;
    let names: Vec<String> = zip.file_names().filter_map(|n| n.ok().map(std::borrow::Cow::into_owned)).collect();
    for i in 0..zip.len() {
        if zip.by_index_raw(i).is_ok_and(|e| e.encrypted()) {
            return Some(Protection::Password);
        }
    }
    let find = |want: &str| names.iter().find(|n| n.eq_ignore_ascii_case(want)).cloned();
    let looks_locked = |zip: &mut zip::ZipArchive<std::io::BufReader<std::fs::File>>| {
        // Unreadable list: a licence beside it, or chapters that are no text, is what a locked book looks like.
        if ["META-INF/rights.xml", "META-INF/license.lcpl", "META-INF/sinf.xml"].iter().any(|n| find(n).is_some()) {
            return Some(Protection::Copy);
        }
        let chapter = names.iter().find(|n| {
            let l = n.to_ascii_lowercase();
            !l.starts_with("meta-inf/") && is_chapter(n) && !l.ends_with(".opf")
        })?;
        let mut head = Vec::new();
        zip.by_name(chapter).ok()?.take(4096).read_to_end(&mut head).ok()?;
        (!reads_as_text(&head)).then_some(Protection::Copy)
    };
    let enc = find("META-INF/encryption.xml")?;
    let mut raw = Vec::new();
    let read = zip.by_name(&enc).ok().map(|e| e.take(8 << 20).read_to_end(&mut raw));
    if !matches!(read, Some(Ok(_))) {
        return looks_locked(&mut zip);
    }
    let text = String::from_utf8_lossy(&raw);
    if !text.contains("EncryptedData") && !text.contains("encryption") {
        return looks_locked(&mut zip);
    }
    for block in ENCRYPTED.find_iter(&text) {
        let block = block.as_str();
        let algorithm = ALGORITHM.captures(block).and_then(|m| m.get(1)).map_or("", |m| m.as_str());
        let target = TARGET.captures(block).and_then(|m| m.get(1)).map_or("", |m| m.as_str());
        if font_scrambling(algorithm) {
            if is_chapter(target) {
                return Some(Protection::Copy);
            }
        } else if !is_font(target) {
            return Some(Protection::Copy);
        }
    }
    None
}

/// Whether a PDF asks for a password or is copy-protected: it has an encryption dictionary.
pub fn pdf_protection(path: &Path) -> Option<Protection> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut head = Vec::new();
    (&mut f).take(1 << 20).read_to_end(&mut head).ok()?;
    if !head.starts_with(b"%PDF") {
        return None;
    }
    let mut tail = Vec::new();
    if len > (2 << 20) {
        f.seek(SeekFrom::Start(len - (1 << 20))).ok()?;
        f.take(1 << 20).read_to_end(&mut tail).ok()?;
    }
    [&tail, &head].iter().any(|h| h.windows(8).any(|w| w == b"/Encrypt")).then_some(Protection::Copy)
}

/// Kindle and Mobipocket books keep a scrambling type in their first record: anything but none is copy protection.
pub fn kindle_protection(path: &Path) -> Option<Protection> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut head = [0u8; 82];
    f.read_exact(&mut head).ok()?;
    if &head[60..68] != b"BOOKMOBI" && &head[60..68] != b"TEXtREAd" {
        return None;
    }
    let first = u64::from(u32::from_be_bytes([head[78], head[79], head[80], head[81]]));
    f.seek(SeekFrom::Start(first)).ok()?;
    let mut rec = [0u8; 14];
    f.read_exact(&mut rec).ok()?;
    (u16::from_be_bytes([rec[12], rec[13]]) != 0).then_some(Protection::Copy)
}

/// Why a book file can't be read, by its format.
pub fn protection(path: &Path) -> Option<Protection> {
    match extension(&path.to_string_lossy()).as_str() {
        "epub" => epub_protection(path),
        "pdf" => pdf_protection(path),
        "mobi" | "azw" | "azw3" => kindle_protection(path),
        _ => None,
    }
}

/// One folder of books.
pub(crate) async fn group(r: &mut Runner, dir: &Path, items: Vec<WalkItem>) -> R<()> {
    let cands = Box::pin(r.candidates(items)).await?;
    // The best format of each name in the folder.
    let mut best: BTreeMap<String, (u8, Cand, Vec<String>)> = BTreeMap::new();
    let mut others: BTreeMap<String, Vec<(u8, Cand)>> = BTreeMap::new();
    // A comic split into numbered volumes is one comic of several files (LIB-092), known by its first.
    let mut split: BTreeMap<String, Vec<(u32, Cand)>> = BTreeMap::new();
    for c in cands {
        let name = c.name();
        if junk(&name) || name.starts_with("._") {
            continue;
        }
        if let Some((whole, number)) = comic_volume(&name) {
            split.entry(whole.to_owned()).or_default().push((number, c));
            continue;
        }
        let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
        let Some(rk) = rank(&ext) else { continue };
        let stem = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s).to_owned();
        if matches!(ext.as_str(), "txt" | "md" | "markdown" | "html" | "htm")
            && (c.size < MIN_TEXT_BOOK || junk_text(&stem))
        {
            continue;
        }
        let e = best.entry(stem).or_insert_with(|| (rk, c.clone(), Vec::new()));
        e.2.push(ext);
        if rk < e.0 {
            e.0 = rk;
            e.1 = c.clone();
        }
        others.entry(c.name().rsplit_once('.').map_or(String::new(), |(s, _)| s.to_owned())).or_default().push((rk, c));
    }
    // A locked copy loses to a format that opens; with only locked ones, the best stays and says so (LIB-090).
    let mut locked: BTreeMap<String, Protection> = BTreeMap::new();
    for (stem, (_, chosen, formats)) in &mut best {
        if formats.len() > 1 || matches!(extension(&chosen.name()).as_str(), "epub" | "pdf" | "mobi" | "azw" | "azw3") {
            let mut all = others.remove(stem).unwrap_or_default();
            all.sort_by_key(|(rk, _)| *rk);
            let mut first_locked = None;
            let mut picked = None;
            for (_, c) in all {
                let p = c.path.clone();
                match Box::pin(r.blocking(move || protection(&p))).await? {
                    None => {
                        picked = Some(c);
                        break;
                    }
                    Some(why) => {
                        first_locked.get_or_insert((c, why));
                    }
                }
            }
            match (picked, first_locked) {
                (Some(c), _) => *chosen = c,
                (None, Some((c, why))) => {
                    *chosen = c;
                    locked.insert(stem.clone(), why);
                }
                (None, None) => {}
            }
        }
    }
    // The volumes after the first, by the first one's path. A whole copy of the same name is preferred.
    let mut rest: BTreeMap<String, Vec<Cand>> = BTreeMap::new();
    for (whole, mut volumes) in split {
        volumes.sort_by_key(|(n, _)| *n);
        let Some((stem, ext)) = whole.rsplit_once('.') else { continue };
        // Without its first volume there is nothing to open.
        if volumes.first().is_none_or(|(n, _)| *n != 1) || best.contains_key(stem) {
            continue;
        }
        let mut volumes = volumes.into_iter().map(|(_, c)| c);
        let Some(first) = volumes.next() else { continue };
        let ext = ext.to_ascii_lowercase();
        rest.insert(first.key(), volumes.collect());
        best.insert(stem.to_owned(), (rank(&ext).unwrap_or(u8::MAX), first, vec![ext]));
    }
    let cands: Vec<Cand> = best.values().map(|(_, c, _)| c.clone()).collect();
    let formats: BTreeMap<String, Vec<String>> = best.iter().map(|(k, v)| (k.clone(), v.2.clone())).collect();
    let known = Box::pin(r.known(&cands)).await?;
    let (mut same, mut todo) = r.tell_apart(cands, &known);
    // A split comic is read again when one of its later volumes is new or has changed.
    let later: Vec<Cand> = rest.values().flatten().cloned().collect();
    let later_known = Box::pin(r.known(&later)).await?;
    let (seen, changed) = r.tell_apart(later, &later_known);
    for (first, volumes) in &rest {
        if same.contains(first) && volumes.iter().any(|v| changed.iter().any(|c| c.key() == v.key())) {
            same.retain(|k| k != first);
            todo.extend(best.values().filter(|(_, c, _)| c.key() == *first).map(|(_, c, _)| c.clone()));
        } else if same.contains(first) {
            same.extend(volumes.iter().map(Cand::key).filter(|k| seen.contains(k)));
        }
    }
    r.done += (same.len() + todo.len()) as u64;
    Box::pin(r.commit(Vec::new(), same)).await?;
    let mut jobs = Vec::new();
    for c in todo {
        r.point().await?;
        let name = c.name();
        let name = comic_volume(&name).map_or(name.clone(), |(whole, _)| whole.to_owned());
        let (stem, ext) = name
            .rsplit_once('.')
            .map_or((name.clone(), String::new()), |(s, e)| (s.to_owned(), e.to_ascii_lowercase()));
        let kind = kind_of(&c.path);
        let (series, number, year) = parse_comic_name(&stem);
        let mut title = if series.is_empty() { stem.clone() } else { series.clone() };
        let mut d_extra = serde_json::Map::new();
        if ext == "pdf" {
            let p = c.path.clone();
            if let Some(t) = Box::pin(r.blocking(move || pdf_title(&p))).await? {
                title = t;
            } else {
                title = stem.clone();
            }
        }
        let mut d = Draft::new(kind, c.key(), title);
        d.year = year.map(i64::from);
        d.describe = true;
        d.reidentify = true;
        if let Some(n) = &number {
            d.album = Some(series.clone());
            d.number = n.split('.').next().and_then(|i| i.parse::<i64>().ok());
            d_extra.insert("issue".into(), json!(n));
        }
        d_extra.insert("format".into(), json!(ext));
        if locked.contains_key(&stem) {
            d_extra.insert("protected".into(), json!(true));
        }
        d_extra.insert("formats".into(), json!(formats.get(&stem).cloned().unwrap_or_default()));
        d.extra = d_extra;
        d.files = vec![c.file_row(None)];
        d.files.extend(rest.get(&c.key()).into_iter().flatten().map(|v| v.file_row(None)));
        let pics = wms_scan::sidecars::pictures::FolderPictures::read(dir);
        if let Some(p) = pics.find(wms_scan::sidecars::pictures::Role::Poster, &stem.to_lowercase()) {
            d.pictures = Some(vec![super::store::Pic {
                role: "cover",
                source: "beside",
                location: p.to_string_lossy().into_owned(),
            }]);
        }
        jobs.push(Job::of(d));
    }
    Box::pin(r.commit(jobs, Vec::new())).await?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_comic_is_told_from_a_book() {
        for (name, kind) in [
            ("Lanterns 1.cbz", "comic"),
            ("shelf/Lanterns 2.CBR", "comic"),
            ("Lanterns 3.cb7.001", "comic"),
            ("Lanterns.epub", "book"),
            ("Lanterns.djvu", "book"),
            ("Lanterns.7z.001", "book"),
            ("Lanterns", "book"),
        ] {
            assert_eq!(super::kind_of(std::path::Path::new(name)), kind, "{name}");
        }
    }

    #[test]
    fn comic_names_are_read() {
        for (name, series, number) in [
            (
                "Paper Lanterns - Night Market 145 (2023) (Digital) (scanteam)",
                "Paper Lanterns - Night Market",
                Some("145"),
            ),
            ("One Piece v03", "One Piece", Some("03")),
            ("Saga #12", "Saga", Some("12")),
            ("Moby Dick", "Moby Dick", None),
        ] {
            let (s, n, _) = parse_comic_name(name);
            assert_eq!((s.as_str(), n.as_deref()), (series, number), "{name}");
        }
        assert_eq!(parse_comic_name("Paper Lanterns 145 (2023)").2, Some(2023));
    }

    #[test]
    fn a_pdf_title_comes_from_its_info_dictionary() {
        let dir = tempfile::tempdir().unwrap();
        let ok = dir.path().join("a.pdf");
        std::fs::write(&ok, b"%PDF-1.4\n1 0 obj\n<< /Title (The Paper \\(Lantern\\)) /Author (x) >>\nendobj\ntrailer\n<< /Info 1 0 R >>\n%%EOF").unwrap();
        assert_eq!(pdf_title(&ok).as_deref(), Some("The Paper (Lantern)"));
        let hex = dir.path().join("b.pdf");
        std::fs::write(&hex, b"%PDF-1.4\n<< /Title <FEFF00480069> >>\n%%EOF").unwrap();
        assert_eq!(pdf_title(&hex).as_deref(), Some("Hi"));
        let locked = dir.path().join("c.pdf");
        std::fs::write(&locked, b"%PDF-1.4\n<< /Title (Secret) /Encrypt 5 0 R >>\n%%EOF").unwrap();
        assert_eq!(pdf_title(&locked), None, "an encrypted PDF keeps its file name");
        let no = dir.path().join("d.pdf");
        std::fs::write(&no, b"not a pdf").unwrap();
        assert_eq!(pdf_title(&no), None);
    }

    fn epub(dir: &Path, name: &str, entries: &[(&str, &[u8])]) -> std::path::PathBuf {
        use std::io::Write;
        let p = dir.join(name);
        let mut z = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
        for (n, body) in entries {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(body).unwrap();
        }
        z.finish().unwrap();
        p
    }

    #[test]
    fn protected_epubs_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let enc = |alg: &str, uri: &str| {
            format!(
                "<encryption xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><EncryptedData><EncryptionMethod Algorithm=\"{alg}\"/><CipherData><CipherReference URI=\"{uri}\"/></CipherData></EncryptedData></encryption>"
            )
        };
        let plain = epub(dir.path(), "plain.epub", &[("OEBPS/ch1.xhtml", b"<html>hello</html>")]);
        assert_eq!(epub_protection(&plain), None);
        let fonts = enc("http://www.idpf.org/2008/embedding", "OEBPS/f.otf");
        let scrambled_font = epub(
            dir.path(),
            "font.epub",
            &[("META-INF/encryption.xml", fonts.as_bytes()), ("OEBPS/ch1.xhtml", b"<html/>")],
        );
        assert_eq!(epub_protection(&scrambled_font), None, "a scrambled font does not lock the text");
        let locked = enc("http://www.w3.org/2001/04/xmlenc#aes128-cbc", "OEBPS/ch1.xhtml");
        let drm = epub(dir.path(), "drm.epub", &[("META-INF/encryption.xml", locked.as_bytes())]);
        assert_eq!(epub_protection(&drm), Some(Protection::Copy));
        let scrambled_text = enc("http://www.idpf.org/2008/embedding", "OEBPS/ch1.xhtml");
        let weird = epub(dir.path(), "weird.epub", &[("META-INF/encryption.xml", scrambled_text.as_bytes())]);
        assert_eq!(epub_protection(&weird), Some(Protection::Copy));
        let broken =
            epub(dir.path(), "broken.epub", &[("META-INF/encryption.xml", b"<<<"), ("META-INF/rights.xml", b"x")]);
        assert_eq!(epub_protection(&broken), Some(Protection::Copy));
        let noise = epub(
            dir.path(),
            "noise.epub",
            &[("META-INF/encryption.xml", b"<<<"), ("OEBPS/ch1.xhtml", &[0xC3, 0x28, 0, 0xFF, 0x80])],
        );
        assert_eq!(epub_protection(&noise), Some(Protection::Copy));
        let not_zip = dir.path().join("x.epub");
        std::fs::write(&not_zip, b"nothing").unwrap();
        assert_eq!(epub_protection(&not_zip), None);
    }

    #[test]
    fn protected_pdfs_and_kindle_books_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let locked = dir.path().join("a.pdf");
        std::fs::write(&locked, b"%PDF-1.4\n<< /Encrypt 5 0 R >>").unwrap();
        assert_eq!(protection(&locked), Some(Protection::Copy));
        let open = dir.path().join("b.pdf");
        std::fs::write(&open, b"%PDF-1.4\n<< /Title (x) >>").unwrap();
        assert_eq!(protection(&open), None);
        let kindle = |name: &str, scrambling: u16| {
            let mut b = vec![0u8; 200];
            b[60..68].copy_from_slice(b"BOOKMOBI");
            b[78..82].copy_from_slice(&100u32.to_be_bytes());
            b[112..114].copy_from_slice(&scrambling.to_be_bytes());
            let p = dir.path().join(name);
            std::fs::write(&p, b).unwrap();
            p
        };
        assert_eq!(protection(&kindle("free.mobi", 0)), None);
        assert_eq!(protection(&kindle("locked.azw3", 2)), Some(Protection::Copy));
    }
}
