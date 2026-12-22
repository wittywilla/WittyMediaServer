// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The rows of pages about the server itself: what it is doing, where someone is signed in, what is new, and an
//! administrator's libraries, scans and matches.

use std::sync::{Arc, OnceLock};
use std::time::Instant;

use jiff::{Timestamp, tz::TimeZone};
use serde_json::Value;
use witty_screens::{self as ws, PropsExt};
use wms_core::{Core, LibraryKind, Task, TaskState};
use wms_library::{Browse, Library, ScanMode, State as ScanState};
use wms_screens::{Ask, BoxFuture, Source};

use crate::{play, scan::Scan};

/// How soon a page that shows work going on asks again.
const AGAIN_SEC: i64 = 5;

/// The source types answered here.
const TYPES: &[&str] = &[
    "activity",
    "devices",
    "notices",
    "serverStatus",
    "libraryAdmin",
    "libraryScan",
    "newLibrary",
    "matchCandidates",
    "formField",
    "smartRule",
    "canvas",
];

/// What answers them.
pub(crate) struct ServerSources {
    pub(crate) core: Core,
    pub(crate) library: Library,
    pub(crate) scan: Arc<Scan>,
    pub(crate) playbacks: Arc<play::Playbacks>,
    pub(crate) engine: Arc<OnceLock<Arc<play::Engine>>>,
    pub(crate) updater: Arc<OnceLock<wms_update::Updater>>,
    pub(crate) started: Instant,
}

type Rows = Result<(Vec<ws::Item>, bool), ws::SourceError>;

impl Source for ServerSources {
    fn types(&self) -> &[&'static str] {
        TYPES
    }

    fn items<'a>(
        &'a self,
        ask: &'a Ask,
        req: ws::SourceRequest,
    ) -> BoxFuture<'a, Result<ws::SourceResult, ws::SourceError>> {
        Box::pin(async move {
            // `busy`: something on the page is still going on, so it is asked for again.
            let (all, busy) = self.rows(ask, &req.source).await?;
            let most = usize::try_from(req.source.int("limit", 0)).ok().filter(|n| *n > 0).unwrap_or(usize::MAX);
            let total = all.len().min(most);
            let items: Vec<_> = all.into_iter().take(total).skip(req.offset).take(req.limit).collect();
            Ok(ws::SourceResult {
                more: req.offset + items.len() < total,
                total,
                items,
                refresh_sec: if busy { AGAIN_SEC } else { 0 },
                ..ws::SourceResult::default()
            })
        })
    }
}

fn failed(error: impl std::fmt::Display) -> ws::SourceError {
    tracing::warn!(%error, "a page's data source failed");
    ws::SourceError::Failed("The server couldn't answer this just now.".into())
}

fn row(id: impl Into<String>, title: impl Into<String>, subtitle: impl Into<String>, icon: &str) -> ws::Item {
    ws::Item {
        id: id.into(),
        kind: "view".into(),
        title: title.into(),
        subtitle: subtitle.into(),
        icon: icon.into(),
        ..ws::Item::default()
    }
}

fn field(name: &str, input: &str, placeholder: &str, max: i64) -> ws::Control {
    ws::Control {
        kind: "field".into(),
        name: name.into(),
        input: input.into(),
        placeholder: placeholder.into(),
        max_length: max,
        ..ws::Control::default()
    }
}

/// A select of these values and labels, the first one chosen.
fn select(name: &str, options: impl IntoIterator<Item = (String, String)>) -> ws::Control {
    let options: Vec<_> = options
        .into_iter()
        .map(|(value, label)| ws::EnumOption { value, label, ..ws::EnumOption::default() })
        .collect();
    ws::Control {
        kind: "select".into(),
        name: name.into(),
        value: options.first().map(|o| Value::from(o.value.clone())),
        options,
        ..ws::Control::default()
    }
}

/// The parts that say something, one after another.
fn joined(parts: impl IntoIterator<Item = String>) -> String {
    parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" \u{b7} ")
}

/// How long ago a moment (in seconds) was.
fn ago(now: i64, then: i64) -> String {
    let some = |n: i64, what: &str| format!("{n} {what}{} ago", if n == 1 { "" } else { "s" });
    match (now - then).max(0) {
        s if s < 120 => "Just now".into(),
        s if s < 3600 => some(s / 60, "minute"),
        s if s < 86_400 => some(s / 3600, "hour"),
        s if s < 2 * 86_400 => "Yesterday".into(),
        s => some(s / 86_400, "day"),
    }
}

/// A moment (in seconds) as a date and a time of the server's own zone.
fn moment(at: i64) -> String {
    Timestamp::from_second(at)
        .map(|t| t.to_zoned(TimeZone::system()).strftime("%-d %b %Y %H:%M").to_string())
        .unwrap_or_default()
}

/// A count with commas: 16,780.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// How far a scan has got.
fn scan_count(p: &wms_library::ScanProgress) -> String {
    match (p.done, p.total) {
        (done, total) if total > 0 => format!("{} of {}", grouped(done), grouped(total)),
        _ if p.looked > 0 => format!("{} files", grouped(p.looked)),
        _ => "Scanning".into(),
    }
}

fn task_row(t: Task, now: i64) -> ws::Item {
    let library = t.library.map(|(_, name)| name).unwrap_or_default();
    let detail = t.detail.unwrap_or_default();
    let counted = match (t.done, t.total) {
        (Some(done), Some(total)) if total > 0 => {
            let count = |n: i64| grouped(u64::try_from(n).unwrap_or(0));
            format!("{} of {} {}", count(done), count(total), t.unit.unwrap_or_default()).trim_end().to_owned()
        }
        _ => String::new(),
    };
    let mut out = row(t.id.to_string(), t.title, "", "plug");
    if t.state == TaskState::Running {
        out.subtitle = joined([detail, counted, library]);
        if let Some(percent) = t.percent {
            out.trailing = format!("{percent}%");
            out.progress = f64::from(percent) / 100.0;
        }
        return out;
    }
    let how = match t.state {
        TaskState::Cancelled => "Stopped",
        TaskState::Interrupted => "Cut short by a restart",
        _ => "",
    };
    if t.state == TaskState::Failed {
        out.badges = vec!["Problem".into()];
    }
    out.subtitle = joined([how.to_owned(), detail, library, ago(now, t.ended_at.unwrap_or(t.started_at))]);
    out
}

/// The fields of a smart playlist: its name, then its rule's own (`rule.x`; `[]` splits a list written with commas).
fn smart_rule() -> Vec<ws::Item> {
    let text = |id: &str, label: &str, help: &str, name: &str, input: &str, example: &str| ws::Item {
        control: Some(field(name, input, example, 200)),
        ..row(id, label, help, "")
    };
    let choice = |id: &str, label: &str, name: &str, options: &[(&str, &str)]| ws::Item {
        control: Some(select(name, options.iter().map(|(v, l)| ((*v).to_owned(), (*l).to_owned())))),
        ..row(id, label, "", "")
    };
    vec![
        text("name", "Name", "", "name", "text", "Short films from the 2020s"),
        text(
            "types",
            "Kinds of library",
            "Separate with commas: movies, shows, music.",
            "rule.libraryTypes[]",
            "text",
            "movies",
        ),
        text("genres", "Genres", "Any of these, separated by commas.", "rule.genres[]", "text", "Drama, Short"),
        text("words", "Words", "In the title or the synopsis.", "rule.search", "text", ""),
        text("from", "From year", "", "rule.yearFrom", "number", "2020"),
        text("to", "To year", "", "rule.yearTo", "number", "2025"),
        text("rating", "Score at least", "Out of 10.", "rule.ratingMin", "number", "7"),
        text("added", "Added within (days)", "", "rule.addedWithinDays", "number", ""),
        choice(
            "watched",
            "Watched",
            "rule.watched",
            &[("", "Any"), ("no", "Unwatched"), ("yes", "Watched"), ("started", "Started")],
        ),
        choice(
            "sort",
            "Sort",
            "rule.sort",
            &[("added", "Newest"), ("title", "Title"), ("year", "Year"), ("rating", "Score"), ("random", "Random")],
        ),
        text("limit", "At most", "Up to 500.", "rule.limit", "number", "50"),
    ]
}

impl ServerSources {
    async fn rows(&self, ask: &Ask, source: &ws::Props) -> Rows {
        let admin = ask.viewer.is_admin();
        let still = |rows: Vec<ws::Item>| Ok((rows, false));
        match source.text("type") {
            "activity" => self.activity(ask, source.text("part") == "history").await,
            "devices" => self.devices(ask).await,
            "canvas" => self.canvas(ask, &source.id("item")).await,
            "smartRule" => still(smart_rule()),
            "formField" => {
                let name = source.text("name");
                let max = source.int("maxLength", 200).max(1);
                let mut control = field(name, "text", source.text("placeholder"), max);
                control.multiline = source.flag("multiline", false);
                still(vec![ws::Item {
                    control: Some(control),
                    ..row(format!("f-{name}"), source.text("label"), "", "plus")
                }])
            }
            // The rest are an administrator's.
            _ if !admin => still(Vec::new()),
            "notices" => self.notices().await,
            "serverStatus" => self.status().await,
            "libraryAdmin" => self.libraries(ask).await,
            "libraryScan" => self.library_scan(&source.id("item")).await,
            "newLibrary" => still(new_library()),
            "matchCandidates" => self.candidates(&source.id("item")).await,
            _ => still(Vec::new()),
        }
    }

    async fn activity(&self, ask: &Ask, finished: bool) -> Rows {
        let tasks = self.core.tasks(&ask.viewer).await.map_err(failed)?;
        let now = Timestamp::now().as_second();
        let going = tasks.iter().any(|t| t.state == TaskState::Running);
        let shown = tasks.into_iter().filter(|t| (t.state != TaskState::Running) == finished);
        Ok((shown.map(|t| task_row(t, now)).collect(), going && !finished))
    }

    /// This device first, then the others, the last used first.
    async fn devices(&self, ask: &Ask) -> Rows {
        let mut list = self.core.sessions(&ask.viewer).await.map_err(failed)?;
        let here = ask.viewer.session;
        list.sort_by_key(|s| (s.id != here, std::cmp::Reverse(s.last_seen_at)));
        let now = Timestamp::now().as_second();
        let rows = list.into_iter().map(|s| {
            let name = if s.device.trim().is_empty() { "A device".to_owned() } else { s.device };
            let seen = ago(now, s.last_seen_at);
            if s.id == here {
                return ws::Item {
                    trailing: "Now".into(),
                    badges: vec!["This device".into()],
                    ..row(s.id.to_string(), name, format!("This device \u{b7} {seen}"), "devices")
                };
            }
            let id = s.id.to_string();
            let mut action = ws::Action::command("session.end", id.clone()).with("session", id.clone());
            action.confirm = format!("Sign {name} out?");
            ws::Item { trailing: "Sign out".into(), action: Some(action), ..row(id, name, seen, "devices") }
        });
        Ok((rows.collect(), false))
    }

    async fn notices(&self) -> Rows {
        let Some(updater) = self.updater.get().cloned() else { return Ok((Vec::new(), false)) };
        // It may look at the program's own folder.
        let status = tokio::task::spawn_blocking(move || updater.status()).await.map_err(failed)?;
        let rows = status.latest.map(|new| ws::Item {
            badges: vec!["Update".into()],
            route: "/settings/updates".into(),
            ..row("update", format!("Update {}", new.version), "A new version of the server is ready.", "download")
        });
        Ok((rows.into_iter().collect(), false))
    }

    async fn status(&self) -> Rows {
        let libraries = self.core.libraries_for_server().await.map_err(failed)?.len();
        let minutes = self.started.elapsed().as_secs() / 60;
        let up = match (minutes / 1440, minutes / 60 % 24, minutes % 60) {
            (0, 0, m) => format!("{m} min"),
            (0, h, m) => format!("{h} h {m} min"),
            (d, h, _) => format!("{d} d {h} h"),
        };
        let fact =
            |id: &str, title: &str, value: String| ws::Item { kind: "status".into(), ..row(id, title, value, "") };
        Ok((
            vec![
                fact("libraries", "Libraries", libraries.to_string()),
                fact("playing", "Playing now", self.playbacks.playing().to_string()),
                fact("uptime", "Up for", up),
            ],
            false,
        ))
    }

    /// Every library: its kind, how many titles, and when it was last scanned or how far its scan is. A row opens its
    /// scan choices.
    async fn libraries(&self, ask: &Ask) -> Rows {
        let list = self.core.libraries_for_server().await.map_err(failed)?;
        let scans = self.library.last_scans().await.map_err(failed)?;
        let mut busy = false;
        let mut rows = Vec::with_capacity(list.len());
        for l in list {
            let kinds = wms_library_screens::kinds_for(l.kind);
            let titles = if kinds.is_empty() {
                0
            } else {
                let all = Browse { library: Some(l.id), kinds, limit: 1, ..Browse::default() };
                self.library.browse(&ask.viewer, all).await.map_or(0, |f| f.total as u64)
            };
            let subtitle = joined([
                kind_label(l.kind),
                format!("{} title{}", grouped(titles), if titles == 1 { "" } else { "s" }),
                scans.get(&l.id).map(|at| format!("scanned {}", moment(*at))).unwrap_or_default(),
                l.folders.first().cloned().unwrap_or_default(),
            ]);
            let mut action = ws::Action::navigate(format!("/manage/library/{}", l.id));
            action.present = "layer".into();
            let state = self.scan.scanner.status(l.id);
            let trailing = match (&state.progress, self.scan.scanner.running(l.id)) {
                (Some(p), true) => scan_count(p),
                (None, true) => "Scanning".into(),
                (_, false) => "Scan".into(),
            };
            busy |= self.scan.scanner.running(l.id);
            rows.push(ws::Item {
                trailing,
                action: Some(action),
                ..row(format!("lib-{}", l.id), l.name, subtitle, "library")
            });
        }
        Ok((rows, busy))
    }

    /// How far a library's scan is, or when it was last scanned, then the ways to scan it.
    async fn library_scan(&self, id: &str) -> Rows {
        let Ok(id) = id.parse::<i64>() else { return Ok((Vec::new(), false)) };
        let list = self.core.libraries_for_server().await.map_err(failed)?;
        let Some(library) = list.into_iter().find(|l| l.id == id) else { return Ok((Vec::new(), false)) };
        let busy = self.scan.scanner.running(id);
        let mut rows = Vec::new();
        if busy {
            let status = self.scan.scanner.status(id);
            let mut doing = "Scanning".to_owned();
            if let Some(p) = &status.progress {
                if p.mode == ScanMode::Full {
                    doing = "Full rescan".into();
                }
                if p.resumed {
                    doing.push_str(", carrying on after a restart");
                }
                if p.total > 0 {
                    doing = format!("{doing}: {}", scan_count(p));
                }
            }
            if status.state == ScanState::Paused {
                doing.push_str(" (paused)");
            }
            rows.push(row("state", doing, library.name.clone(), "clock"));
        } else {
            let scans = self.library.last_scans().await.map_err(failed)?;
            if let Some(at) = scans.get(&id) {
                rows.push(row("state", format!("Last scanned {}", moment(*at)), library.name.clone(), "history"));
            }
        }
        let mut changes = row("changes", "Scan for changes", "Only new, changed or removed files.", "folder");
        let mut full = row("full", "Full rescan", "Reads every file and its details again, from scratch.", "library");
        if busy {
            changes.trailing = "Scanning".into();
            full.trailing = "Scanning".into();
        } else {
            changes.action = Some(ws::Action::command("library.scan", id.to_string()));
            let mut again = ws::Action::command("library.rescan", id.to_string());
            again.confirm = format!(
                "Read every file of {} and its details again? On a big library this can take a long time. The library \
                 stays usable meanwhile.",
                library.name
            );
            full.action = Some(again);
        }
        rows.extend([changes, full]);
        Ok((rows, busy))
    }

    /// What the sources suggest for a title, the best first, and leaving it unmatched.
    async fn candidates(&self, reference: &str) -> Rows {
        let id = reference.strip_prefix("show-").unwrap_or(reference);
        let Ok(number) = id.parse::<i64>() else { return Ok((Vec::new(), false)) };
        let Ok(info) = self.library.title_info(number).await else { return Ok((Vec::new(), false)) };
        let target = if info.kind == "show" { "show" } else { "item" };
        let sources = self.scan.sources().await.map_err(failed)?;
        let mut rows = Vec::new();
        match self.library.suggest_title(number, &sources).await {
            Ok(found) => {
                for c in found {
                    let name = c.year.map_or_else(|| c.title.clone(), |y| format!("{} ({y})", c.title));
                    let source = c.source.to_string();
                    let mut action = ws::Action::command("meta.match", reference)
                        .with("target", target)
                        .with("title", id)
                        .with("source", source.clone())
                        .with("ref", c.id.clone());
                    action.confirm = format!("Match it to {name}?");
                    let sure = joined([source.clone(), format!("{}% sure", c.score), c.reasons.join(", ")]);
                    rows.push(ws::Item {
                        trailing: "Match".into(),
                        action: Some(action),
                        ..row(format!("c-{source}-{}", c.id), name, sure, "check")
                    });
                }
            }
            // A source that couldn't answer says so; the title can still be left unmatched.
            Err(e) => rows.push(row("problem", "The sources couldn't be asked", e.to_string(), "warning")),
        }
        let mut none = ws::Action::command("meta.unmatch", reference).with("target", target).with("title", id);
        none.confirm = "Leave it unmatched?".into();
        rows.push(ws::Item {
            action: Some(none),
            ..row("unmatch", "None of these", "Leave it unmatched: scans won't look it up again.", "warning")
        });
        Ok((rows, false))
    }

    /// Whether a title has a looping silent video behind its page, and whether one is being cut.
    async fn canvas(&self, ask: &Ask, id: &str) -> Rows {
        let Ok(id) = id.parse::<i64>() else { return Ok((Vec::new(), false)) };
        let engine = self.engine.get().map(Arc::as_ref);
        let Ok(found) = crate::api::find_canvas(&self.library, &self.scan, engine, &ask.viewer, id).await else {
            return Ok((Vec::new(), false));
        };
        let title = self.library.item(&ask.viewer, id).await.map_err(failed)?.title;
        let made_for = format!("Making a canvas for {title}");
        let mut rows = vec![ws::Item {
            trailing: if found.is_some() { "Available" } else { "None" }.into(),
            ..row("canvas", "Canvas video", "A looping silent video behind the page.", "video")
        }];
        // The library's own word for the task, so nothing else has to keep track of it.
        let tasks =
            if ask.viewer.is_admin() { self.core.tasks(&ask.viewer).await.map_err(failed)? } else { Vec::new() };
        let cutting = tasks.iter().any(|t| t.kind == "canvas" && t.state == TaskState::Running && t.title == made_for);
        if cutting {
            rows.push(ws::Item { trailing: "Running".into(), ..row("making", "Cutting from the film", "", "plug") });
        }
        Ok((rows, cutting))
    }
}

/// A new library's name, kind and folder.
fn new_library() -> Vec<ws::Item> {
    let kinds = LibraryKind::ALL.into_iter().map(|k| (k.word().to_owned(), kind_label(k)));
    let with = |item: ws::Item, control: ws::Control| ws::Item { control: Some(control), ..item };
    vec![
        with(row("name", "Name", "", ""), field("name", "text", "Movies", 100)),
        with(row("type", "Kind", "", ""), select("type", kinds)),
        with(
            row("path", "Folder", "The whole path of the folder on the server.", ""),
            field("path", "text", "/media/movies", 1000),
        ),
    ]
}

fn kind_label(kind: LibraryKind) -> String {
    if kind == LibraryKind::MusicVideos {
        return "Music videos and concerts".into();
    }
    let mut word = kind.word().chars();
    word.next().map(|c| c.to_uppercase().chain(word).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_says_how_far_it_is_or_how_it_ended() {
        let task = |state: TaskState, detail: &str| Task {
            id: 7,
            kind: "demo".into(),
            title: "Counting kites".into(),
            state,
            percent: (state == TaskState::Running).then_some(40),
            detail: Some(detail.into()),
            started_at: 1000,
            ended_at: (state != TaskState::Running).then_some(2000),
            done: Some(1200),
            total: Some(3000),
            unit: Some("kites".into()),
            by: None,
            library: Some((1, "Films".into())),
            admin_only: false,
        };
        let going = task_row(task(TaskState::Running, "Over the hill"), 1500);
        assert_eq!(going.subtitle, "Over the hill \u{b7} 1,200 of 3,000 kites \u{b7} Films");
        assert_eq!((going.trailing.as_str(), going.progress), ("40%", 0.4));
        let ended = |state, detail| task_row(task(state, detail), 2000 + 3 * 3600);
        assert_eq!(ended(TaskState::Done, "12 kites").subtitle, "12 kites \u{b7} Films \u{b7} 3 hours ago");
        assert_eq!(ended(TaskState::Failed, "The wind dropped").badges, ["Problem"]);
        assert!(ended(TaskState::Interrupted, "").subtitle.starts_with("Cut short by a restart"));
    }

    #[test]
    fn times_and_counts_read_as_people_say_them() {
        let now = 1_000_000;
        for (gone, says) in [
            (5, "Just now"),
            (180, "3 minutes ago"),
            (3600, "1 hour ago"),
            (90_000, "Yesterday"),
            (400_000, "4 days ago"),
        ] {
            assert_eq!(ago(now, now - gone), says);
        }
        assert_eq!([0, 999, 1000, 16_780, 1_234_567].map(grouped), ["0", "999", "1,000", "16,780", "1,234,567"]);
    }
}
