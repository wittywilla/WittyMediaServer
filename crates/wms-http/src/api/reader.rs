// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Opening a book or a comic: the person's access is checked here, then the one module that reads the file's format is
//! asked for what the book has, a page, a chapter or a word search. What it answers is checked, bounded and sent with
//! a policy that runs nothing.

use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use axum::response::{IntoResponse, Response};
use http::{HeaderMap, HeaderValue, StatusCode, header};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use wms_api::Problem;
use wms_library as lib;
use wms_modules::{BookAnswer, BookReader, Modules};

use super::{
    ReaderWords,
    modules::{acting, said},
    *,
};
use crate::{App, Caller};
use wms_core::Viewer;

/// The most bytes of what a book has, of a chapter and of a search's hits.
const MOST_WORDS: usize = 8 << 20;
/// The most bytes of one page.
const MOST_PAGE: usize = 16 << 20;
/// The most hits of a search that are passed on.
/// The most words one page may have.
const MOST_PAGE_WORDS: usize = 5000;
const MOST_HITS: usize = 200;

/// The pictures a page may be.
const PICTURES: [&str; 6] = ["image/jpeg", "image/png", "image/webp", "image/gif", "image/avif", "image/bmp"];
/// What a chapter's address may answer besides a page's pictures: the chapter, and what it names.
const CHAPTER_FILES: [&str; 6] = ["text/html", "image/svg+xml", "font/ttf", "font/otf", "font/woff", "font/woff2"];

/// Runs nothing and loads nothing from anywhere; a chapter's own styles and inline pictures are allowed.
const CHAPTER_POLICY: &str =
    "sandbox; default-src 'none'; img-src data:; style-src 'unsafe-inline'; font-src data:; frame-ancestors 'none'";
const PAGE_POLICY: &str = "default-src 'none'; sandbox";

/// A book a person may open, and the module that reads it.
pub(super) struct Book<'a> {
    id: i64,
    pub(super) format: String,
    title: String,
    pub(super) files: Vec<PathBuf>,
    pub(super) reader: BookReader,
    modules: &'a Modules,
    pub(super) person: wms_modules::Person,
}

#[derive(Deserialize)]
struct Has {
    pages: Option<u32>,
    #[serde(default)]
    spine: Vec<String>,
    #[serde(default)]
    toc: Vec<Entry>,
    #[serde(default)]
    words: Vec<u64>,
    author: Option<String>,
    language: Option<String>,
}

#[derive(Deserialize)]
struct Entry {
    title: String,
    href: String,
}

#[derive(Deserialize)]
struct Found {
    hits: Vec<Hit>,
}

#[derive(Deserialize)]
struct Hit {
    chapter: u32,
    snippet: String,
    quote: String,
    prefix: String,
}

impl App {
    /// The book `item_id`, when this person may see it. Nothing is asked of a module before that is so.
    pub(super) async fn book(&self, viewer: &Viewer, item_id: &str) -> Result<Book<'_>, Problem> {
        let id = number(item_id)?;
        let library = &self.library;
        let item = library.item(viewer, id).await.map_err(library_problem)?;
        if !matches!(item.kind, lib::ItemKind::Book | lib::ItemKind::Comic) {
            return Err(Problem::new(StatusCode::NOT_FOUND, "not_a_book", "That isn't a book or a comic"));
        }
        let files = library.media_files(viewer, id).await.map_err(library_problem)?;
        let files: Vec<PathBuf> = files.into_iter().map(|f| f.path).collect();
        let format = files.first().and_then(|p| format_of(p)).ok_or_else(Problem::not_found)?;
        let identified = library.item_modules(id).await.map_err(library_problem)?.identified_by;
        let (modules, person) = (self.running_modules()?, acting(viewer));
        let reader = modules.book_reader(&format, identified.as_deref(), &person).await.map_err(said)?;
        Ok(Book { id, format, title: item.title, files, reader, modules, person })
    }

    pub(super) async fn reading(&self, caller: &Caller, item_id: &str) -> Result<Reading, Problem> {
        let book = self.book(caller.viewer()?, item_id).await?;
        let mut out = Reading {
            format: book.format.clone(),
            title: book.title.clone(),
            module: book.reader.module.clone(),
            pages: None,
            spine: None,
            toc: None,
            words: None,
            author: None,
            language: None,
            direction: None,
        };
        out.direction = self.library.reading_direction(book.id).await.map_err(library_problem)?;
        // A reader that takes no book apart, such as one that draws the file itself, says no more than that.
        if !book.reader.takes_apart {
            return Ok(out);
        }
        let answer = book.ask("readerInfo", &[], &[], MOST_WORDS).await?;
        let has: Has = read(&book, &answer)?;
        let long = |t: &String| t.len() > 2000;
        if has.spine.iter().any(long) || has.toc.iter().any(|e| long(&e.title) || long(&e.href)) {
            return Err(wrong(&book));
        }
        out.pages = has.pages.and_then(|n| i32::try_from(n).ok());
        out.spine = (!has.spine.is_empty()).then_some(has.spine);
        let toc: Vec<ReaderEntry> = has.toc.into_iter().map(|e| ReaderEntry { title: e.title, href: e.href }).collect();
        out.toc = (!toc.is_empty()).then_some(toc);
        let words: Vec<i64> = has.words.into_iter().filter_map(|n| i64::try_from(n).ok()).collect();
        out.words = (!words.is_empty()).then_some(words);
        out.author = has.author.filter(|a| !a.is_empty() && !long(a));
        out.language = has.language.filter(|l| !l.is_empty() && l.len() <= 40);
        Ok(out)
    }

    pub(super) async fn reader_page(&self, caller: &Caller, item_id: &str, n: &str) -> Result<Response, Problem> {
        let book = self.book(caller.viewer()?, item_id).await?;
        book.page(n.parse().map_err(|_| Problem::not_found())?, caller.if_none_match.as_deref()).await
    }

    pub(super) async fn reader_chapter(&self, caller: &Caller, item_id: &str, path: &str) -> Result<Response, Problem> {
        let book = self.book(caller.viewer()?, item_id).await?;
        book.chapter(path, caller.if_none_match.as_deref()).await
    }

    pub(super) async fn reader_words(&self, caller: &Caller, item_id: &str, n: &str) -> Result<ReaderWords, Problem> {
        let book = self.book(caller.viewer()?, item_id).await?;
        let none = || {
            Problem::new(StatusCode::CONFLICT, "WM4016", "This book has no words for its pages")
                .detail(format!("Nothing here says where the words of a .{} page stand", book.format))
        };
        if !book.reader.takes_apart {
            return Err(none());
        }
        let n: u32 = n.parse().map_err(|_| Problem::not_found())?;
        let (id, n) = (book.id.to_string(), n.to_string());
        let (module, person) = (&book.reader.module, book.person.clone());
        let fill = [("item", id.as_str()), ("n", n.as_str())];
        let answer = match book.modules.ask_book(module, person, "readerWords", &fill, &[], MOST_WORDS).await {
            // It has no such route, or says this kind of book has none.
            Err(p) if p.code == "WM3007" || p.code == "WM4016" => return Err(none()),
            answer => answer.map_err(said)?,
        };
        let found: ReaderWords = read(&book, &answer)?;
        if found.words.len() > MOST_PAGE_WORDS
            || found.words.iter().any(|w| serde_json::to_string(w).map_or(true, |w| w.len() > 1000))
        {
            return Err(wrong(&book));
        }
        Ok(found)
    }

    pub(super) async fn reader_search(&self, caller: &Caller, item_id: &str, q: &str) -> Result<ReaderHits, Problem> {
        let book = self.book(caller.viewer()?, item_id).await?;
        if !book.reader.takes_apart {
            return Ok(ReaderHits { hits: Vec::new() });
        }
        let id = book.id.to_string();
        let (module, person) = (&book.reader.module, book.person.clone());
        let (fill, query) = ([("item", id.as_str())], [("q", q)]);
        let answer = match book.modules.ask_book(module, person, "readerSearch", &fill, &query, MOST_WORDS).await {
            // A module of pictures says a search isn't for its kind: there are no words to find.
            Err(p) if p.status == 409 && p.code == "WM4016" => return Ok(ReaderHits { hits: Vec::new() }),
            answer => answer.map_err(said)?,
        };
        let found: Found = read(&book, &answer)?;
        let cut = |t: String| t.chars().take(1000).collect::<String>();
        let hits = found.hits.into_iter().take(MOST_HITS).map(|h| ReaderHit {
            chapter: i32::try_from(h.chapter).unwrap_or(i32::MAX),
            snippet: cut(h.snippet),
            quote: cut(h.quote),
            prefix: cut(h.prefix),
        });
        Ok(ReaderHits { hits: hits.collect() })
    }
}

impl Book<'_> {
    async fn ask(
        &self,
        operation: &str,
        fill: &[(&str, &str)],
        query: &[(&str, &str)],
        most: usize,
    ) -> Result<BookAnswer, Problem> {
        let id = self.id.to_string();
        let mut all = vec![("item", id.as_str())];
        all.extend_from_slice(fill);
        let module = &self.reader.module;
        self.modules.ask_book(module, self.person.clone(), operation, &all, query, most).await.map_err(said)
    }

    pub(super) async fn page(&self, n: u32, held_tag: Option<&str>) -> Result<Response, Problem> {
        let n = n.to_string();
        self.takes_apart()?;
        let (tag, headers) = self.tagged("page", &n, PAGE_POLICY).await?;
        if held(held_tag, &tag) {
            return Ok((StatusCode::NOT_MODIFIED, headers).into_response());
        }
        let answer = self.ask("readerPage", &[("n", &n)], &[], MOST_PAGE).await?;
        send(self, answer, headers, |kind| PICTURES.contains(&kind))
    }

    pub(super) async fn chapter(&self, path: &str, held_tag: Option<&str>) -> Result<Response, Problem> {
        self.takes_apart()?;
        if !inside(path) {
            return Err(Problem::not_found());
        }
        let (tag, headers) = self.tagged("chapter", path, CHAPTER_POLICY).await?;
        if held(held_tag, &tag) {
            return Ok((StatusCode::NOT_MODIFIED, headers).into_response());
        }
        let answer = self.ask("readerChapter", &[], &[("path", path)], MOST_WORDS).await?;
        send(self, answer, headers, |kind| CHAPTER_FILES.contains(&kind) || PICTURES.contains(&kind))
    }

    pub(super) fn takes_apart(&self) -> Result<(), Problem> {
        if self.reader.takes_apart {
            return Ok(());
        }
        let why = format!("A .{} book is read from the file itself", self.format);
        Err(Problem::new(StatusCode::CONFLICT, "WM4016", "This book has no pages or chapters to ask for").detail(why))
    }

    /// The tag of one part of the book, and the headers it is sent with. The tag changes with the book's files and the
    /// module's version, so a part a caller holds is known without asking the module again.
    async fn tagged(&self, kind: &str, part: &str, policy: &'static str) -> Result<(String, HeaderMap), Problem> {
        let mut sum = Sha256::new();
        let r = &self.reader;
        sum.update(format!("{}\0{}\0{}\0{kind}\0{part}", r.module, r.version, self.id));
        for file in &self.files {
            let meta = tokio::fs::metadata(file).await.map_err(|_| Problem::not_found())?;
            let at = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
            sum.update(format!("\0{}\0{}\0{at}", file.display(), meta.len()));
        }
        let mut tag = String::from("\"");
        for byte in &sum.finalize()[..16] {
            let _ = write!(tag, "{byte:02x}");
        }
        tag.push('"');
        let mut headers = HeaderMap::new();
        headers.insert(header::ETAG, HeaderValue::from_str(&tag).map_err(|e| Problem::internal(&e))?);
        // Private, and checked again each time: what an account may see can change.
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
        headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(policy));
        headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        Ok((tag, headers))
    }
}

/// What a book file is, from its name: its last ending, or the one before the number of a split file's first part, so
/// that `Name.cb7.001` is a cb7.
fn format_of(file: &Path) -> Option<String> {
    let numbered = |e: &std::ffi::OsStr| !e.is_empty() && e.to_string_lossy().bytes().all(|b| b.is_ascii_digit());
    let mut name = PathBuf::from(file.file_name()?);
    while name.extension().is_some_and(numbered) && Path::new(name.file_stem()?).extension().is_some() {
        name = PathBuf::from(name.file_stem()?);
    }
    name.extension().map(|e| e.to_string_lossy().to_ascii_lowercase())
}

/// Whether a chapter's path stays inside its book: the module is never asked for one that leads out.
pub(super) fn inside(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 1000
        && !path.starts_with('/')
        && !path.contains(['\\', '\0', ':'])
        && path.split('/').all(|part| part != "..")
}

fn held(held: Option<&str>, tag: &str) -> bool {
    let held = held.unwrap_or_default();
    held.split(',').any(|t| t.trim().trim_start_matches("W/") == tag)
}

fn wrong(book: &Book<'_>) -> Problem {
    Problem::new(StatusCode::BAD_GATEWAY, "WM3006", "The module's answer can't be used")
        .detail(format!("{} didn't answer as a reader does", book.reader.module))
}

fn read<T: serde::de::DeserializeOwned>(book: &Book<'_>, answer: &BookAnswer) -> Result<T, Problem> {
    serde_json::from_slice(&answer.body).map_err(|_| wrong(book))
}

/// The module's bytes, when they are of a kind this address may send.
fn send(
    book: &Book<'_>,
    answer: BookAnswer,
    mut headers: HeaderMap,
    allowed: impl Fn(&str) -> bool,
) -> Result<Response, Problem> {
    if !allowed(&answer.content_type) {
        return Err(wrong(book));
    }
    let kind = match answer.content_type.as_str() {
        "text/html" => "text/html; charset=utf-8",
        kind => kind,
    };
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_str(kind).map_err(|e| Problem::internal(&e))?);
    Ok((headers, answer.body).into_response())
}

#[cfg(test)]
mod tests {
    use super::{Path, format_of};

    #[test]
    fn a_split_comic_is_read_as_what_it_is_a_part_of() {
        for (name, format) in [
            ("Name.cb7.001", Some("cb7")),
            ("shelf/Name.CB7.001", Some("cb7")),
            ("Vol. 2.cbz", Some("cbz")),
            ("Name.001", Some("001")),
            ("v1.5/Name", None),
        ] {
            assert_eq!(format_of(Path::new(name)).as_deref(), format, "{name}");
        }
    }
}
