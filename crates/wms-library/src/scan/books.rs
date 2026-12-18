// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Scanning books and comics: files that share one name in a folder are one book in several formats, and the best
//! readable one is kept (LIB-089, LIB-092, LIB-093). Reading what is inside a book belongs to the module that reads it.

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex_lite::Regex;
use serde_json::json;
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
        "readme", "read me", "license", "licence", "copying", "changelog", "changes", "history", "note", "info", "index",
        "toc", "contents", "author", "credits", "contributing", "install", "manifest", "about", "description", "comicinfo",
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

/// A comic's series, issue or volume number and year from its file name (LIB-092): "Mashle 145 (2023) (Digital)" is
/// series "Mashle", number "145", year 2023.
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
        let units: Vec<u16> = out[2..].chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8(out.clone()).unwrap_or_else(|_| out.iter().map(|b| char::from(*b)).collect())
    }
}

fn hex_bytes(h: &[u8]) -> Vec<u8> {
    let digits: Vec<u8> = h.iter().filter(|b| b.is_ascii_hexdigit()).copied().collect();
    digits
        .chunks(2)
        .filter_map(|p| std::str::from_utf8(p).ok().and_then(|s| u8::from_str_radix(s, 16).ok().or_else(|| u8::from_str_radix(&format!("{s}0"), 16).ok())))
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
                Some(b'<') => hay[j + 1..].iter().position(|b| *b == b'>').map(|e| pdf_string(&hex_bytes(&hay[j + 1..j + 1 + e]))),
                _ => None,
            };
            if let Some(t) = title.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty() && t.chars().count() < 500) {
                return Some(t);
            }
        }
    }
    None
}

/// One folder of books.
pub(crate) async fn group(r: &mut Runner, dir: &Path, items: Vec<WalkItem>) -> R<()> {
    let cands = r.candidates(items).await?;
    // The best format of each name in the folder.
    let mut best: BTreeMap<String, (u8, Cand, Vec<String>)> = BTreeMap::new();
    for c in cands {
        let name = c.name();
        if junk(&name) || name.starts_with("._") {
            continue;
        }
        let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
        let Some(rk) = rank(&ext) else { continue };
        let stem = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s).to_owned();
        if matches!(ext.as_str(), "txt" | "md" | "markdown" | "html" | "htm") && (c.size < MIN_TEXT_BOOK || junk_text(&stem)) {
            continue;
        }
        let e = best.entry(stem).or_insert_with(|| (rk, c.clone(), Vec::new()));
        e.2.push(ext);
        if rk < e.0 {
            e.0 = rk;
            e.1 = c;
        }
    }
    let cands: Vec<Cand> = best.values().map(|(_, c, _)| c.clone()).collect();
    let formats: BTreeMap<String, Vec<String>> = best.iter().map(|(k, v)| (k.clone(), v.2.clone())).collect();
    let known = r.known(&cands).await?;
    let (same, todo) = r.tell_apart(cands, &known);
    r.done += (same.len() + todo.len()) as u64;
    r.commit(Vec::new(), same).await?;
    let mut jobs = Vec::new();
    for c in todo {
        r.point().await?;
        let name = c.name();
        let (stem, ext) = name.rsplit_once('.').map_or((name.clone(), String::new()), |(s, e)| (s.to_owned(), e.to_ascii_lowercase()));
        let comic = matches!(ext.as_str(), "cbz" | "cbr" | "cb7" | "cbt");
        let (series, number, year) = parse_comic_name(&stem);
        let mut title = if series.is_empty() { stem.clone() } else { series.clone() };
        let mut d_extra = serde_json::Map::new();
        if ext == "pdf" {
            let p = c.path.clone();
            if let Some(t) = r.blocking(move || pdf_title(&p)).await? {
                title = t;
            } else {
                title = stem.clone();
            }
        }
        let mut d = Draft::new(if comic { "comic" } else { "book" }, c.key(), title);
        d.year = year.map(i64::from);
        d.describe = true;
        d.reidentify = true;
        if let Some(n) = &number {
            d.album = Some(series.clone());
            d.number = n.split('.').next().and_then(|i| i.parse::<i64>().ok());
            d_extra.insert("issue".into(), json!(n));
        }
        d_extra.insert("format".into(), json!(ext));
        d_extra.insert("formats".into(), json!(formats.get(&stem).cloned().unwrap_or_default()));
        d.extra = d_extra;
        d.files = vec![c.file_row(None)];
        let pics = wms_scan::sidecars::pictures::FolderPictures::read(dir);
        if let Some(p) = pics.find(wms_scan::sidecars::pictures::Role::Poster, &stem.to_lowercase()) {
            d.pictures = Some(vec![super::store::Pic { role: "cover", source: "beside", location: p.to_string_lossy().into_owned() }]);
        }
        jobs.push(Job::of(d));
    }
    r.commit(jobs, Vec::new()).await?;
    Ok(())
}

#[allow(dead_code)]
fn _unused(_: PathBuf) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comic_names_are_read() {
        for (name, series, number) in [
            ("Mashle - Magic and Muscles 145 (2023) (Digital) (anadius)", "Mashle - Magic and Muscles", Some("145")),
            ("One Piece v03", "One Piece", Some("03")),
            ("Saga #12", "Saga", Some("12")),
            ("Moby Dick", "Moby Dick", None),
        ] {
            let (s, n, _) = parse_comic_name(name);
            assert_eq!((s.as_str(), n.as_deref()), (series, number), "{name}");
        }
        assert_eq!(parse_comic_name("Mashle 145 (2023)").2, Some(2023));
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
}
