// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Health and the system: whether the server and its drives are well, what it runs on and what it is doing now. Its
//! other tabs are the Legal page and the short legal notices the apps show beside content.

use std::{collections::BTreeMap, fmt::Write as _};

use serde::Deserialize;

use serde_json::json;
use witty_client_api::types::{
    BackupView, CrashList, FolderSpace, LogSummary, MetricsNow, ModuleBox, OwnerNotice, RemoteView, Settings,
    SystemFacts, UpdateStatus,
};
use witty_screens::{Action, Item, Page, Props};
use wms_screens::Ask;
use wms_words::{counted, isolate};

use crate::{
    Fault, Listing,
    backend::{Backend, Read, get},
    fault_page,
    parts::*,
};

const ID: &str = "admin-health";
const TITLE: &str = "Health";

/// How a check stands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Good,
    Look,
    Bad,
}

/// One check: what it is about, how it stands and a line saying why.
struct Check {
    id: &'static str,
    title: &'static str,
    state: State,
    detail: String,
}

impl Check {
    fn new(id: &'static str, title: &'static str, state: State, detail: impl Into<String>) -> Check {
        Check { id, title, state, detail: detail.into() }
    }

    /// The page that deals with it.
    fn opens(&self) -> Option<&'static str> {
        Some(match self.id {
            "log" | "crashes" => "admin/logs",
            "drive" => "room/make",
            "module-box" | "module-test-key" => "admin/settings/modules",
            "backup" => "admin/backup",
            "update" => "admin/update",
            "remote" => "admin/connect",
            _ => return None,
        })
    }

    /// Its row, the `n`th: there is one for each drive.
    fn row(&self, n: usize) -> Item {
        let (word, icon) = match self.state {
            State::Good => ("Fine", "check"),
            State::Look => ("Take a look", "warning"),
            State::Bad => ("Needs attention", "warning"),
        };
        let mut it = item(&format!("{}-{n}", self.id), self.title, &self.detail);
        it.trailing = word.into();
        it.icon = icon.into();
        it.action = self.opens().map(|page| Action::navigate(to_page(page)));
        it
    }
}

/// The health page.
pub(crate) async fn page(backend: &dyn Backend, ask: &Ask) -> Page {
    let checks = match checks(backend, ask).await {
        Ok(c) => c,
        Err(fault) => return fault_page(ID, TITLE, "chart", &fault, "Health checks aren't available on this server."),
    };
    let bad = checks.iter().filter(|c| c.state == State::Bad).count();
    let look = checks.iter().filter(|c| c.state == State::Look).count();
    let s = vec![
        match (bad, look) {
            (0, 0) => notice("verdict", "success", "Everything looks fine", "Nothing needs your attention."),
            (0, n) => notice(
                "verdict",
                "warning",
                "Worth a look",
                &counted("{count} thing could use a look.", "{count} things could use a look.", n as u64),
            ),
            (n, _) => notice(
                "verdict",
                "danger",
                "Needs attention",
                &counted("{count} thing needs attention.", "{count} things need attention.", n as u64),
            ),
        },
        button("refresh", "Check again", "refresh", json!({}), "", "secondary"),
        list("checks", "Checks", "server.healthChecks", json!({}), ""),
        list("now", "Right now", "server.healthNow", json!({}), ""),
        list("drives", "Drives", "server.healthDrives", json!({}), "No drives were found."),
        list("system", "This computer", "server.healthSystem", json!({}), ""),
        list("encoders", "Hardware encoders", "server.healthEncoders", json!({}), "No hardware encoders were found."),
    ];
    let parts = vec![
        ("health", "Health", s),
        ("legal", "Legal", legal(backend, ask).await),
        ("notices", "Notices", notices(backend, ask).await),
    ];
    document(ID, TITLE, "chart", vec![tabs("parts", parts)])
}

/// One heading of the Legal page.
#[derive(Deserialize)]
struct LegalSection {
    id: String,
    title: String,
    body: Vec<String>,
}

/// One outside service on the privacy list.
#[derive(Deserialize)]
struct Service {
    name: String,
    gets: String,
    when: String,
    control: String,
}

/// The Legal page.
#[derive(Deserialize)]
struct Legal {
    updated: String,
    /// That it is in English for now, for whoever reads another language.
    #[serde(default)]
    note: Option<String>,
    sections: Vec<LegalSection>,
    services: Vec<Service>,
}

/// One short notice.
#[derive(Deserialize)]
struct Notice {
    text: String,
    section: String,
}

/// The short notices.
#[derive(Deserialize)]
struct Notices {
    ack: String,
    notices: BTreeMap<String, Notice>,
}

/// A paragraph of the Legal page as markdown: what the project's owner still has to fill in is said so.
fn paragraph(p: &str) -> String {
    p.replace("[[FILL IN:", "[To be filled in:").replace("]]", "]")
}

/// The Legal page: terms, who is responsible for what, what leaves this server, and the notices the law or a licence
/// asks for.
pub(crate) async fn legal(backend: &dyn Backend, ask: &Ask) -> Vec<witty_screens::Section> {
    let l: Legal = match get(backend, &ask.viewer, Read::Legal).await {
        Ok(l) => l,
        Err(fault) => return vec![notice("legal-failed", "warning", "The Legal page can't be shown", fault.words())],
    };
    let mut s = owner_card(backend, ask, "legal-owner").await;
    s.extend(l.note.as_ref().map(|n| text("legal-language", "body", n)));
    s.push(text(
        "legal-about",
        "body",
        "Terms of use, who's responsible for what, what leaves this server, and the notices the law or a license asks for.",
    ));
    for section in &l.sections {
        s.push(heading(&format!("legal-{}-title", section.id), &section.title));
        let body: Vec<String> = section.body.iter().map(|p| paragraph(p)).collect();
        for (i, part) in pieces(&body).iter().enumerate() {
            let id = if i == 0 { format!("legal-{}", section.id) } else { format!("legal-{}-{}", section.id, i + 1) };
            s.push(markdown(&id, part));
        }
        if section.id == "privacy" && !l.services.is_empty() {
            let rows: Vec<String> = l
                .services
                .iter()
                .map(|v| format!("- **{}**: receives {}. When: {}. {}", v.name, v.gets, v.when, v.control))
                .collect();
            s.push(heading("legal-services-title", "Outside services and what each one receives"));
            for (i, part) in pieces(&rows).iter().enumerate() {
                let id = if i == 0 { "legal-services".to_owned() } else { format!("legal-services-{}", i + 1) };
                s.push(markdown(&id, part));
            }
        }
    }
    s.push(text(
        "legal-updated",
        "caption",
        &format!("Last changed {}. This page is plain-language information, not legal advice.", l.updated),
    ));
    s
}

/// The short notices the apps show beside content, each with the part of the Legal page it points to, and what an
/// administrator agrees to when the server is set up.
async fn notices(backend: &dyn Backend, ask: &Ask) -> Vec<witty_screens::Section> {
    let n: Notices = match get(backend, &ask.viewer, Read::Notices).await {
        Ok(n) => n,
        Err(fault) => return vec![notice("notices-failed", "warning", "The notices can't be shown", fault.words())],
    };
    let mut s = owner_card(backend, ask, "notices-owner").await;
    s.extend([
        text(
            "owner-about",
            "body",
            "Only you see this form. What you write appears at the top of the Legal page for everyone, including people who aren't signed in, so don't write anything you want kept private. It's shown as plain text.",
        ),
        form(
            "owner",
            "Your notice for people using this server",
            "admin.legal.save",
            "",
            "Save",
            vec![list("owner-rows", "", "server.healthOwner", json!({}), "")],
        ),
    ]);
    s.extend(vec![
        text(
            "notices-about",
            "body",
            "These short notes are shown beside what they are about, in every app. Each points to a part of the Legal page.",
        ),
        heading("notices-ack-title", "What you agreed to when the server was set up"),
        text("notices-ack", "body", &n.ack),
    ]);
    for (kind, note) in &n.notices {
        let id = kebab(kind);
        s.push(heading(&format!("notice-{id}"), &format!("Beside {}", words_of(kind))));
        // One text for both, as a tab holds at most 60 sections.
        let see = format!("{}\n\n*More under \"{}\" on the Legal tab.*", note.text, note.section);
        s.push(markdown(&format!("notice-{id}-text"), &see));
    }
    s
}

/// A name written likeThis as a section's ID is written: like-this.
fn kebab(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_uppercase() && !out.is_empty() {
            out.push('-');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// The most characters of one Text section.
const MOST_TEXT: usize = 4000;

/// Paragraphs joined into as few texts as fit one Text section each; a paragraph longer than that is cut between words.
fn pieces(paragraphs: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut now = String::new();
    for p in paragraphs {
        for part in cut(p) {
            if !now.is_empty() && now.chars().count() + 2 + part.chars().count() > MOST_TEXT {
                out.push(std::mem::take(&mut now));
            }
            if !now.is_empty() {
                now.push_str("\n\n");
            }
            now.push_str(&part);
        }
    }
    if !now.is_empty() {
        out.push(now);
    }
    out
}

/// A paragraph in parts of at most [`MOST_TEXT`] characters, cut between words.
fn cut(p: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut now = String::new();
    for word in p.split(' ') {
        if !now.is_empty() && now.chars().count() + 1 + word.chars().count() > MOST_TEXT {
            out.push(std::mem::take(&mut now));
        }
        if !now.is_empty() {
            now.push(' ');
        }
        now.push_str(word);
    }
    out.push(now);
    out
}

/// What whoever runs this server wrote for everyone, when they wrote something.
async fn owner_card(backend: &dyn Backend, ask: &Ask, id: &str) -> Vec<witty_screens::Section> {
    let Ok(s) = get::<OwnerNotice>(backend, &ask.viewer, Read::OwnerNotice).await else { return Vec::new() };
    if s.notice.is_empty() && s.contact.is_empty() {
        return Vec::new();
    }
    let mut out = vec![heading(&format!("{id}-title"), "From this server's owner")];
    let parts = if s.notice.is_empty() { Vec::new() } else { halves(&s.notice) };
    for (i, part) in parts.into_iter().enumerate() {
        let id = if i == 0 { id.to_owned() } else { format!("{id}-{}", i + 1) };
        out.push(text(&id, "body", &isolate(part)));
    }
    if !s.contact.is_empty() {
        out.push(text(&format!("{id}-contact"), "body", &format!("Contact: {}", isolate(&s.contact))));
    }
    out.push(text(
        &format!("{id}-who"),
        "caption",
        "Written by whoever runs this server, not by the WittyMediaServer project.",
    ));
    out
}

/// An owner's notice in parts that fit one Text section each with the marks around it: the longest, 4000 characters,
/// is cut in two, at a space near the end when there is one.
fn halves(words: &str) -> Vec<&str> {
    let Some((end, _)) = words.char_indices().nth(MOST_TEXT - 100) else { return vec![words] };
    let at = words[..end].rfind(char::is_whitespace).filter(|at| at * 2 > end).unwrap_or(end);
    vec![words[..at].trim_end(), words[at..].trim_start()]
}

/// A notice's kind in words: `searchResults` is "search results".
fn words_of(kind: &str) -> String {
    let mut out = String::new();
    for c in kind.chars() {
        if c.is_ascii_uppercase() {
            out.push(' ');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// Every check there is, from what each area says. An area the server runs without is left out.
async fn checks(backend: &dyn Backend, ask: &Ask) -> Result<Vec<Check>, Fault> {
    let v = &ask.viewer;
    let summary: LogSummary = get(backend, v, Read::LogSummary).await?;
    let mut out =
        vec![Check::new("server", "The server", State::Good, format!("Running for {}", span(summary.uptime_sec)))];
    out.push(match &summary.log.problem {
        Some(p) => Check::new("log", "The log", State::Bad, p.clone()),
        None => Check::new("log", "The log", State::Good, "Being written normally"),
    });
    for f in drives(&summary.folders) {
        let (state, detail) = match (f.free, f.total, &f.error) {
            (_, _, Some(e)) => (State::Bad, e.clone()),
            (Some(free), Some(total), None) if total > 0 => {
                let state = if free * 20 < total {
                    State::Bad
                } else if free * 10 < total {
                    State::Look
                } else {
                    State::Good
                };
                (state, format!("{} free of {}", bytes(free), bytes(total)))
            }
            _ => (State::Good, "Can't tell how much room there is".into()),
        };
        out.push(Check::new("drive", room_for(&f.role), state, detail));
    }
    if let Ok(crashes) = get::<CrashList>(backend, v, Read::Crashes).await {
        let new = crashes.crashes.iter().filter(|c| !c.seen).count();
        out.push(if new == 0 {
            Check::new("crashes", "Crashes", State::Good, "No new crash reports")
        } else {
            Check::new(
                "crashes",
                "Crashes",
                State::Bad,
                counted("{count} new crash report", "{count} new crash reports", new as u64),
            )
        });
    }
    if let Ok(b) = get::<BackupView>(backend, v, Read::Backup).await {
        out.push(match (&b.last_error, b.files.first()) {
            (Some(e), _) => {
                Check::new("backup", "Backups", State::Bad, format!("The last scheduled backup failed: {e}"))
            }
            (None, None) => Check::new("backup", "Backups", State::Look, "There is no backup yet"),
            (None, Some(f)) => {
                Check::new("backup", "Backups", State::Good, format!("The newest is from {}", when(&f.created_at)))
            }
        });
    }
    if let Ok(u) = get::<UpdateStatus>(backend, v, Read::Update).await {
        out.push(match (&u.latest, &u.check_error) {
            (Some(l), _) if l.version != u.current => Check::new(
                "update",
                "Updates",
                State::Look,
                format!("Version {} is out; this is {}", isolate(&l.version), isolate(&u.current)),
            ),
            (_, Some(e)) => Check::new("update", "Updates", State::Look, format!("Looking for updates failed: {e}")),
            _ => Check::new(
                "update",
                "Updates",
                State::Good,
                format!("Version {} is the newest known", isolate(&u.current)),
            ),
        });
    }
    if let Ok(r) = get::<RemoteView>(backend, v, Read::Remote).await {
        let state = match word(&r.standing.level).as_str() {
            "good" => State::Good,
            "waiting" => State::Look,
            _ => State::Bad,
        };
        out.push(Check::new("remote", "Remote access", state, r.standing.summary.clone()));
    }
    if let Ok(f) = get::<SystemFacts>(backend, v, Read::System).await
        && let Some(p) = &f.hw_problem
    {
        out.push(Check::new("encoders", "Hardware encoders", State::Look, p.clone()));
    }
    if let Ok(b) = get::<ModuleBox>(backend, v, Read::ModuleBox).await {
        out.push(module_box(&b));
        if b.test_key == Some(true) {
            let words = "This build trusts modules signed with a test key. Use it only to try modules out";
            out.push(Check::new("module-test-key", "Who may sign modules", State::Bad, words.to_owned()));
        }
    }
    Ok(out)
}

/// One folder for each drive the server keeps something on, the data folder's first. Folders of the same size of drive
/// are on the same one; a folder that can't be looked at always stands for itself.
fn drives(folders: &[FolderSpace]) -> Vec<&FolderSpace> {
    let mut seen = Vec::new();
    let new = |f: &&FolderSpace| match f.total {
        Some(total) if f.error.is_none() => {
            !seen.contains(&total) && {
                seen.push(total);
                true
            }
        }
        _ => true,
    };
    folders.iter().filter(new).collect()
}

/// What a folder of the server's is for, as a drive is named by.
fn room_for(role: &str) -> &'static str {
    match role {
        "data" => "Room for the server's data",
        "logs" => "Room for the logs",
        "crash" => "Room for crash reports",
        _ => "Room for the server's other files",
    }
}

/// How the box modules run in is. What was let go of it stays here for as long as it is.
fn module_box(b: &ModuleBox) -> Check {
    let without = |waived: bool| {
        let parts = b.parts.iter().filter(|p| !p.there && p.waived == waived);
        parts.map(|p| p.without.as_str()).collect::<Vec<_>>().join("; ")
    };
    let (state, words) = if !b.starts {
        let could = without(false);
        (State::Bad, format!("Modules don't start here: this system can't keep them from what they could do: {could}"))
    } else if b.parts.iter().any(|p| !p.there && !p.waived) {
        // Said first, as those are the modules somebody looks for.
        let mut words =
            format!("Modules that use the whole network don't start here, as they could: {}", without(false));
        if b.parts.iter().any(|p| !p.there && p.waived) {
            let _ = write!(words, ". An administrator lets modules run although they could: {}", without(true));
        }
        (State::Look, words)
    } else if b.parts.iter().any(|p| !p.there) {
        (State::Look, format!("An administrator lets modules run although they could: {}", without(true)))
    } else {
        (State::Good, "Modules are kept in their box".into())
    };
    Check::new("module-box", "The box modules run in", state, words)
}

/// The rows of one of the health page's lists.
pub(crate) async fn items(backend: &dyn Backend, ask: &Ask, kind: &str, _source: &Props) -> Result<Listing, Fault> {
    let v = &ask.viewer;
    Ok(match kind {
        "server.healthChecks" => {
            checks(backend, ask).await?.iter().enumerate().map(|(n, c)| c.row(n)).collect::<Vec<_>>().into()
        }
        "server.healthNow" => {
            let now: MetricsNow = get(backend, v, Read::MetricsNow).await?;
            let mut rows = Vec::new();
            if let Some(c) = &now.cpu {
                rows.push(fact("cpu", "Processor in use", &format!("{:.0}%", c.percent)));
            }
            if let Some(m) = &now.memory {
                rows.push(fact("memory", "Memory in use", &format!("{} of {}", bytes(m.used), bytes(m.total))));
            }
            if let Some(p) = &now.process {
                rows.push(fact(
                    "process",
                    "Used by the server",
                    &format!("{} of memory, {:.0}% of the processor", bytes(p.rss), p.cpu_percent),
                ));
            }
            Listing { items: rows, refresh_sec: 5 }
        }
        "server.healthDrives" => {
            let s: LogSummary = get(backend, v, Read::LogSummary).await?;
            drives(&s.folders)
                .into_iter()
                .map(|f| {
                    let detail = match (f.free, f.total) {
                        (Some(free), Some(total)) => format!("{} free of {}", bytes(free), bytes(total)),
                        _ => f.error.clone().unwrap_or_else(|| "Can't tell how much room there is".into()),
                    };
                    item(&format!("drive-{}", f.path), room_for(&f.role), &format!("{} · {detail}", isolate(&f.path)))
                })
                .collect::<Vec<_>>()
                .into()
        }
        "server.healthSystem" => {
            let s: LogSummary = get(backend, v, Read::LogSummary).await?;
            let f: SystemFacts = get(backend, v, Read::System).await?;
            let mut rows = vec![
                fact("os", "System", &isolate(&format!("{} {} ({})", s.system.os, s.system.release, s.system.arch))),
                fact("host", "Computer", &isolate(&f.hostname)),
                fact("version", "Server version", &isolate(&f.version)),
                fact("data", "Data folder", &isolate(&f.data_dir)),
                fact("ffmpeg", "Video tools", &isolate(&f.ffmpeg)),
                fact("cores", "Processor cores", &s.system.cores.to_string()),
            ];
            if let Some(cpu) = &s.system.cpu {
                rows.push(fact("cpu", "Processor", &isolate(cpu)));
            }
            if let (Some(total), Some(free)) = (s.system.memory_m_b, s.system.free_memory_m_b) {
                rows.push(fact("ram", "Memory", &format!("{} MB, {} MB free", total, free)));
            }
            if !f.graphics.is_empty() {
                rows.push(fact("graphics", "Graphics", &isolate(&f.graphics)));
            }
            if f.container {
                rows.push(fact("container", "Runs in a container", "Yes"));
            }
            for (n, url) in f.lan_urls.iter().enumerate() {
                rows.push(fact(&format!("lan-{n}"), "Reachable at", &isolate(url)));
            }
            rows.into()
        }
        "server.healthEncoders" => {
            let f: SystemFacts = get(backend, v, Read::System).await?;
            f.hardware
                .iter()
                .map(|h| {
                    let (state, detail) = match (h.working, &h.error, &h.reason) {
                        (true, _, _) => ("Works", String::new()),
                        (false, Some(e), _) => ("Doesn't work", e.clone()),
                        (false, None, Some(r)) => ("Doesn't work", r.clone()),
                        (false, None, None) if !h.compiled => ("Not in this FFmpeg", String::new()),
                        (false, None, None) if !h.tested => ("Not tried", String::new()),
                        _ => ("Doesn't work", String::new()),
                    };
                    let mut it = item(
                        &format!("enc-{}", h.name),
                        &isolate(&h.label),
                        &[isolate(&h.vendor), detail]
                            .iter()
                            .filter(|s| !s.is_empty())
                            .map(String::as_str)
                            .collect::<Vec<_>>()
                            .join(" · "),
                    );
                    it.trailing = state.into();
                    it
                })
                .collect::<Vec<_>>()
                .into()
        }
        "server.healthOwner" => {
            let s: Settings = get(backend, v, Read::Settings).await?;
            let mut contact = field("ownerContact", &s.owner_contact, "text", "");
            contact.max_length = 300;
            let mut words = field("ownerNotice", &s.owner_notice, "text", "");
            (words.max_length, words.multiline) = (4000, true);
            vec![
                with_control(item("ownerContact", "Contact", "An address or other way to reach you. Optional."), contact),
                with_control(
                    item(
                        "ownerNotice",
                        "Your notice",
                        "For example, house rules, who may use this server, or how to reach you about something on it. Rules that apply to you depend on where you live.",
                    ),
                    words,
                ),
            ]
            .into()
        }
        _ => Vec::<Item>::new().into(),
    })
}

#[cfg(test)]
mod tests {
    use witty_client_api::types::ModuleBoxPart;

    use super::*;

    fn the_box(parts: &[(&str, bool, bool)]) -> ModuleBox {
        let part = |(name, there, waived): &(&str, bool, bool)| ModuleBoxPart {
            name: (*name).into(),
            there: *there,
            without: format!("get around {name}"),
            waived: *waived,
        };
        let starts = parts.iter().all(|(_, there, waived)| *there || *waived);
        ModuleBox { state: String::new(), parts: parts.iter().map(part).collect(), any: true, starts, test_key: None }
    }

    #[test]
    fn what_was_let_go_of_the_box_stays_on_the_page() {
        let whole = module_box(&the_box(&[("files", true, false), ("sockets", true, true)]));
        assert!(whole.state == State::Good);
        let let_go = module_box(&the_box(&[("files", true, false), ("sockets", false, true)]));
        assert!(let_go.state == State::Look && let_go.detail.contains("get around sockets"));
        let missing = module_box(&the_box(&[("files", false, false), ("sockets", false, true)]));
        assert!(missing.state == State::Bad && missing.detail.contains("get around files"));
        assert!(!missing.detail.contains("sockets"), "only what still keeps modules from starting");
    }
}
