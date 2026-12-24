// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Backups: making them, keeping them, checking one and bringing it back.

use serde_json::json;
use witty_client_api::types::{BackupFile, BackupJob, BackupView};
use witty_screens::{Item, Page, Props};
use wms_screens::Ask;
use wms_words::{counted, isolate};

use crate::{
    BACKUP_UPLOAD, Fault, Listing,
    backend::{Backend, Read, get},
    confirm_form, fault_page,
    parts::*,
};

const ID: &str = "admin-backup";

/// The largest backup that can be sent, in megabytes. The drive's free space is the real limit; this only stops a
/// mistake, such as a whole disk image, before it starts.
const UPLOAD_MB: u64 = 256 * 1024;
const TITLE: &str = "Backup";

/// The weekdays, as the schedule counts them.
const WEEKDAYS: [(&str, &str); 7] = [
    ("0", "Sunday"),
    ("1", "Monday"),
    ("2", "Tuesday"),
    ("3", "Wednesday"),
    ("4", "Thursday"),
    ("5", "Friday"),
    ("6", "Saturday"),
];

/// The backup page.
pub(crate) async fn page(backend: &dyn Backend, ask: &Ask) -> Page {
    let view: BackupView = match get(backend, &ask.viewer, Read::Backup).await {
        Ok(v) => v,
        Err(fault) => return fault_page(ID, TITLE, "history", &fault, "Backups aren't available on this server."),
    };
    let mut s = vec![text(
        "about",
        "body",
        "A backup is one file with the server's accounts, settings, libraries and what it knows about them. Your media files themselves are not in it.",
    )];
    s.extend(confirm_form(
        ask,
        "Deleting a backup, changing where they are kept and bringing one back all ask for your password first.",
    ));
    // What is happening now.
    if view.job.running || view.job.error.is_some() || view.job.result.is_some() {
        s.push(list("job", "Now", "server.backupJob", json!({}), ""));
        if view.job.running {
            s.push(button(
                "stop",
                "Stop",
                "admin.backup.cancel",
                json!({}),
                "Stop what the server is doing?",
                "secondary",
            ));
        }
    }
    if let Some(p) = &view.pending {
        let words = format!(
            "{} is brought in as the server starts again. Nothing has changed yet.",
            p.name.as_deref().map_or_else(|| "The backup".into(), isolate)
        );
        s.push(notice("pending", "warning", "A restore is waiting", &words));
        s.push(button(
            "restart",
            "Restart now",
            "admin.restart",
            json!({}),
            "Restart the server? Whatever is playing stops, and it is away for a minute.",
            "primary",
        ));
        s.push(button(
            "cancel-restore",
            "Take the restore back",
            "admin.backup.cancelRestore",
            json!({}),
            "Take the waiting restore back?",
            "secondary",
        ));
    }
    if let Some(last) = &view.last {
        let (tone, title) =
            if last.ok { ("success", "The last restore worked") } else { ("danger", "The last restore failed") };
        let mut words = vec![last.name.as_deref().map_or_else(|| "A backup".into(), isolate), when(&last.at)];
        words.extend(last.error.clone());
        s.push(notice("last-restore", tone, title, &words.join(" · ")));
    }
    if let Some(e) = &view.last_error {
        s.push(notice("last-error", "danger", "The last scheduled backup failed", e));
    }
    // Making one.
    s.push(heading("make-heading", "Back up now"));
    s.push(form(
        "make",
        "",
        "admin.backup.run",
        "",
        "Back up now",
        vec![list("parts", "", "server.backupParts", json!({}), "")],
    ));
    // The ones there are.
    s.push(heading("files-heading", "Your backups"));
    s.push(list("files", "", "server.backupFiles", json!({}), "There are no backups yet."));
    s.push(heading("restore-heading", "Bring one back"));
    if !view.files.is_empty() {
        s.push(form(
            "check",
            "Check a backup first",
            "admin.backup.check",
            "",
            "Check it",
            vec![list("check-rows", "", "server.backupCheck", json!({}), "")],
        ));
    }
    s.push(list("upload", "", "server.backupUpload", json!({}), ""));
    if view.inspection.is_some() {
        s.push(form(
            "restore",
            "This backup",
            "admin.backup.restore",
            "",
            "Restore",
            vec![list("restore-rows", "", "server.backupRestore", json!({}), "")],
        ));
    }
    if !view.safety.is_empty() {
        s.push(heading("safety-heading", "Copies kept before a restore"));
        s.push(list("safety", "", "server.backupSafety", json!({}), ""));
    }
    // Looking after them.
    s.push(heading("schedule-heading", "Back up by itself"));
    s.push(form(
        "schedule",
        "",
        "admin.backup.schedule",
        "",
        "Save the schedule",
        vec![list("schedule-rows", "", "server.backupSchedule", json!({}), "")],
    ));
    s.push(heading("folder-heading", "Where they are kept"));
    s.push(form(
        "folder",
        "",
        "admin.backup.folder",
        "",
        "Use this folder",
        vec![list("folder-rows", "", "server.backupFolder", json!({}), "")],
    ));
    document(ID, TITLE, "history", s)
}

/// The rows of one of the backup page's lists.
pub(crate) async fn items(backend: &dyn Backend, ask: &Ask, kind: &str, _source: &Props) -> Result<Listing, Fault> {
    let v: BackupView = get(backend, &ask.viewer, Read::Backup).await?;
    Ok(match kind {
        "server.backupJob" => job(&v.job),
        "server.backupParts" => {
            let mut rows: Vec<Item> = v
                .parts
                .iter()
                .map(|p| {
                    with_control(item(&format!("part-{}", p.id), &p.label, &p.description), switch(&format!("part-{}", p.id), p.default))
                })
                .collect();
            rows.push(with_control(
                item("password", "Password", "Optional. A password keeps the backup private, and is needed to bring it back."),
                password("password", false, "new-password"),
            ));
            rows.into()
        }
        "server.backupFiles" => v.files.iter().map(file).collect::<Vec<_>>().into(),
        "server.backupCheck" => {
            let options: Vec<(String, String)> = v.files.iter().map(|f| (f.name.clone(), isolate(&f.name))).collect();
            let first = v.files.first().map(|f| f.name.as_str()).unwrap_or("");
            vec![
                with_control(item("file", "Backup", "Which of your backups to look at"), select("file", first, &options.iter().map(|(v, l)| (v.as_str(), l.as_str())).collect::<Vec<_>>())),
                with_control(item("password", "Password", "Only if the backup has one"), password("password", false, "")),
            ]
            .into()
        }
        "server.backupUpload" => vec![with_actions(
            item(
                "from-elsewhere",
                "A backup from another computer",
                "Send its file here. It is checked before anything is brought back.",
            ),
            vec![("send", "Send a backup", upload("admin.backup.check", BACKUP_UPLOAD, "application/zip,.zip", UPLOAD_MB))],
        )]
        .into(),
        "server.backupRestore" => restore(&v),
        "server.backupSafety" => v
            .safety
            .iter()
            .map(|c| {
                with_actions(
                    item(&c.name, &isolate(&c.name), &format!("Made {}", when(&c.at))),
                    vec![(
                        "undo",
                        "Go back to this",
                        command(
                            "admin.backup.undo",
                            json!({"copy": c.name}),
                            "Put the server back the way it was before that restore? What changed since is lost, and the server restarts.",
                        ),
                    )],
                )
            })
            .collect::<Vec<_>>()
            .into(),
        "server.backupSchedule" => {
            let s = &v.schedule;
            let mut rows = vec![
                with_control(
                    item("frequency", "How often", "Off, every day or once a week"),
                    select("frequency", &word(&s.frequency), &[("off", "Never"), ("daily", "Every day"), ("weekly", "Every week")]),
                ),
                with_control(item("hour", "At what hour", "On the server's own clock, 0 to 23"), number("hour", i64::from(s.hour), 0, 23, "o'clock")),
                with_control(
                    item("weekday", "On which day", "For a weekly backup"),
                    select("weekday", &s.weekday.to_string(), &WEEKDAYS),
                ),
                with_control(item("keep", "How many to keep", "The oldest automatic ones are removed"), number("keep", i64::from(s.keep), 1, 365, "backups")),
                with_control(
                    item(
                        "password",
                        "Password",
                        if s.protected { "Automatic backups have a password. Type a new one to change it, or leave it as it is." } else { "Optional. Protects automatic backups." },
                    ),
                    password("password", s.protected, "new-password"),
                ),
            ];
            if s.protected {
                rows.push(with_control(
                    item("clearPassword", "Stop using a password", "Automatic backups will have none"),
                    switch("clearPassword", false),
                ));
            }
            if let Some(last) = &v.last_auto {
                rows.push(fact("last-auto", "The last automatic backup", &when(last)));
            }
            rows.into()
        }
        "server.backupFolder" => {
            let mut rows = vec![with_control(
                item(
                    "folder",
                    "Folder",
                    &format!("Now: {}. The default is {}.", v.folder.as_deref().map_or_else(|| "not chosen".into(), isolate), v.default_folder.as_deref().map_or_else(|| "not set".into(), isolate)),
                ),
                field("folder", v.chosen_folder.as_deref().unwrap_or(""), "text", "The server's own folder"),
            )];
            if let Some(problem) = &v.folder_problem {
                rows.push(item("problem", "This folder can't be used", problem));
            }
            rows.into()
        }
        _ => Vec::new().into(),
    })
}

/// What the job is doing, or how it ended.
fn job(j: &BackupJob) -> Listing {
    let mut rows = Vec::new();
    let kind = match j.kind.as_ref().map(word).as_deref() {
        Some("create") => "Backing up",
        Some("inspect") => "Checking a backup",
        Some("restore") => "Restoring",
        _ => "Working",
    };
    if j.running {
        let percent = if j.total > 0 { format!("{}%", (j.done * 100 / j.total).clamp(0, 100)) } else { String::new() };
        let mut it =
            item("job", j.phase.as_deref().unwrap_or(kind), &j.item.as_deref().map(isolate).unwrap_or_default());
        it.trailing = percent;
        rows.push(it);
    }
    if let Some(e) = &j.error {
        let title = if j.needs_password { "A password is needed" } else { "It didn't work" };
        rows.push(item("error", title, e));
    }
    if let Some(r) = &j.result {
        rows.push(item("result", r, ""));
    }
    for (i, p) in j.problems.iter().enumerate() {
        rows.push(item(&format!("problem-{i}"), "Needs a look", p));
    }
    // While it runs the page asks again every couple of seconds.
    Listing { items: rows, refresh_sec: if j.running { 2 } else { 0 } }
}

/// One backup in the list.
fn file(f: &BackupFile) -> Item {
    let mut bits = vec![when(&f.created_at), if f.auto { "automatic".into() } else { "made by hand".into() }];
    if f.protected {
        bits.push("has a password".into());
    }
    if let Some(v) = &f.version {
        bits.push(format!("server {v}"));
    }
    if f.elsewhere {
        bits.push("in another folder".into());
    }
    let mut it = item(&f.name, &isolate(&f.name), &bits.join(" · "));
    it.trailing = bytes(f.size);
    with_actions(
        it,
        vec![
            ("restore", "Bring back", command("admin.backup.check", json!({"file": f.name}), "")),
            ("download", "Download", command("admin.backup.download", json!({"name": f.name}), "")),
            (
                "delete",
                "Delete",
                command("admin.backup.delete", json!({"name": f.name}), "Delete this backup? This can't be undone."),
            ),
        ],
    )
}

/// The checked backup: what is in it, and what to bring back.
fn restore(v: &BackupView) -> Listing {
    let Some(i) = &v.inspection else { return Vec::new().into() };
    let mut rows = vec![
        fact("name", "Backup", &isolate(&i.name)),
        fact("made", "Made", &when(&i.created_at)),
        fact("size", "Size", &bytes(i.size)),
        fact("version", "From server version", &isolate(&i.server_version)),
        fact("accounts", "Accounts in it", &i.accounts.len().to_string()),
        fact("libraries", "Libraries in it", &i.libraries.len().to_string()),
        fact("needed", "Room it needs", &bytes(i.needed)),
    ];
    for (n, line) in i.problems.iter().enumerate() {
        rows.push(item(&format!("problem-{n}"), "A problem", line));
    }
    for (n, line) in i.notes.iter().enumerate() {
        rows.push(item(&format!("note-{n}"), "Note", line));
    }
    for p in &i.parts {
        let files = counted("{count} file", "{count} files", p.files.unsigned_abs());
        let about = format!("{} · {files} · {}", p.description, bytes(p.bytes));
        rows.push(with_control(
            item(&format!("part-{}", p.id), &p.label, &about),
            switch(&format!("part-{}", p.id), true),
        ));
    }
    rows.push(with_control(
        item(
            "confirm",
            "Type RESTORE to bring it back",
            "This replaces what the server has now. A copy of it is kept first.",
        ),
        field("confirm", "", "text", "RESTORE"),
    ));
    rows.into()
}
