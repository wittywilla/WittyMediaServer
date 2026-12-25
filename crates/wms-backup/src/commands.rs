// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The commands `wittymediaserver backup ...` and `wittymediaserver reset ...`. Everything Settings does, with no server
//! needed. The data folder comes from the program's own `--data` option, which the caller has already turned into
//! [`Folders`].
//!
//! A password is never taken on the command line, where other programs could see it: it comes from `--password-file`,
//! `--password-stdin`, `--ask-password` (asked twice when making one) or `WITTY_BACKUP_PASSWORD`.

use std::{
    io::{BufRead, Write},
    path::{Path, PathBuf},
};

use clap::{Args, Subcommand};

use crate::{
    Error, Folders, Hooks, Options, Step, apply, ask_undo, cancel, create, estimate, inspect, list, reset,
    safety_copies,
};

/// Where a password comes from.
#[derive(Debug, Args, Clone, Default)]
pub struct PasswordArgs {
    /// Read the password from this file (the first line).
    #[arg(long, value_name = "FILE")]
    pub password_file: Option<PathBuf>,
    /// Read the password from the first line of standard input.
    #[arg(long)]
    pub password_stdin: bool,
    /// Ask for the password, without showing it.
    #[arg(long)]
    pub ask_password: bool,
    /// Refused: a password on the command line can be seen by other programs.
    #[arg(long, hide = true, value_name = "PASSWORD")]
    pub password: Option<String>,
    /// The password, from the environment, when none of the above is used.
    #[arg(skip)]
    pub env: Option<String>,
}

impl PasswordArgs {
    fn get(&self, prompt: &str) -> Result<Option<String>, Error> {
        if self.password.is_some() {
            return Err(Error::Failed(
                "A password can't be given on the command line, where other programs could see it. Use --ask-password, \
                 --password-file, --password-stdin or WITTY_BACKUP_PASSWORD."
                    .into(),
            ));
        }
        let strip = |s: &str| s.trim_end_matches(['\r', '\n']).to_owned();
        let value = if let Some(file) = &self.password_file {
            Some(strip(std::fs::read_to_string(file)?.lines().next().unwrap_or("")))
        } else if self.password_stdin {
            let mut line = String::new();
            std::io::stdin().lock().read_line(&mut line)?;
            Some(strip(&line))
        } else if self.ask_password {
            Some(rpassword::prompt_password(prompt)?)
        } else {
            self.env.clone().or_else(|| std::env::var("WITTY_BACKUP_PASSWORD").ok())
        };
        Ok(value.filter(|v| !v.is_empty()))
    }
}

/// `backup ...`.
#[derive(Debug, Subcommand)]
pub enum Backup {
    /// A ZIP of this server's data and metadata. With no password, secrets are left out.
    Create {
        /// Where to write it. Default: a new name in the backups folder.
        #[arg(short, long, value_name = "FILE")]
        output: Option<PathBuf>,
        /// What to include, as a comma separated list. See `backup parts`.
        #[arg(long, value_delimiter = ',')]
        parts: Vec<String>,
        #[command(flatten)]
        /// Where the password comes from.
        password: PasswordArgs,
    },
    /// What can be included, and how large each part is.
    Parts,
    /// The backups kept, newest first.
    List,
    /// Check a backup from end to end, and say what's in it. Nothing changes.
    Inspect {
        /// The backup.
        file: PathBuf,
        #[command(flatten)]
        /// Where the password comes from.
        password: PasswordArgs,
    },
    /// Bring a backup back. With a server running it's asked for, and happens as that server restarts.
    Restore {
        /// The backup.
        file: PathBuf,
        /// What to bring back, as a comma separated list. Default: everything in it.
        #[arg(long, value_delimiter = ',')]
        parts: Vec<String>,
        /// Don't ask first.
        #[arg(long)]
        yes: bool,
        #[command(flatten)]
        /// Where the password comes from.
        password: PasswordArgs,
    },
    /// Put back what the last restore replaced.
    Undo {
        /// A safety copy by name. Default: the newest.
        copy: Option<String>,
    },
    /// Take back a restore waiting for the next start.
    Cancel,
}

/// A size in words.
pub fn size_words(n: u64) -> String {
    match n {
        n if n >= 1 << 30 => format!("{:.1} GB", n as f64 / (1u64 << 30) as f64),
        n if n >= 1 << 20 => format!("{:.1} MB", n as f64 / (1u64 << 20) as f64),
        n if n >= 1 << 10 => format!("{} KB", n >> 10),
        n => format!("{n} bytes"),
    }
}

fn progress() -> Hooks {
    use std::sync::Mutex;
    let last = Mutex::new(String::new());
    Hooks::default()
        .on_progress(move |s: Step| {
            let mut last = last.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if *last != s.phase {
                eprintln!("{}", s.phase);
                *last = s.phase;
            }
        })
        .on_problem(|file, why| eprintln!("Left out {file}: {why}"))
}

/// Whether a server has the data folder open: it holds the lock on `server.lock`.
pub fn server_running(data: &Path) -> bool {
    let Ok(file) = std::fs::OpenOptions::new().write(true).open(data.join("server.lock")) else { return false };
    matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock))
}

fn fail(e: impl std::fmt::Display) -> i32 {
    eprintln!("{e}");
    1
}

fn confirm(word: &str) -> bool {
    print!("Type {word} to go ahead: ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    line.trim() == word
}

impl Backup {
    /// Does it and returns the exit code: 0 worked, 1 didn't, 2 can't be used as asked. `areas` are the areas of the
    /// database this server knows, which a restore builds the new database from.
    pub fn run(self, f: &Folders, server_version: &str, areas: &[wms_db::Area]) -> i32 {
        match self {
            Backup::Create { output, parts, password } => {
                let parts: Vec<String> =
                    if parts.is_empty() { crate::default_parts().iter().map(|s| (*s).into()).collect() } else { parts };
                let first = match password.get("Password for this backup: ") {
                    Ok(p) => p,
                    Err(e) => return fail(e).max(2),
                };
                if password.ask_password && first.is_some() {
                    match rpassword::prompt_password("And again: ") {
                        Ok(again) if Some(&again) == first.as_ref() => {}
                        _ => {
                            eprintln!("The two passwords aren't the same.");
                            return 2;
                        }
                    }
                }
                let options = Options {
                    folders: Some(f.clone()),
                    parts,
                    password: first,
                    server_version: server_version.into(),
                    output,
                    hooks: progress(),
                    ..Options::default()
                };
                match create(options) {
                    Err(e) => fail(e),
                    Ok((path, man)) => {
                        let size =
                            std::fs::metadata(&path).map(|m| format!(" ({})", size_words(m.len()))).unwrap_or_default();
                        println!("Backed up {} files to {}{size}", man.files.len(), path.display());
                        if man.protected {
                            println!(
                                "It's protected with your password. If you lose the password, nobody can open it."
                            );
                        } else {
                            println!(
                                "It has no password, so API keys, two-step sign-in secrets and share links were left out. Passwords are in it as hashes: keep it private."
                            );
                        }
                        0
                    }
                }
            }
            Backup::Parts => {
                for p in estimate(f) {
                    println!(
                        "{} {:<14} {:>10}  {}",
                        if p.part.default { "*" } else { " " },
                        p.part.id,
                        size_words(p.bytes),
                        p.part.label
                    );
                }
                println!("* included unless you choose with --parts");
                0
            }
            Backup::List => {
                let all = list(f);
                if all.is_empty() {
                    println!("No backups in {}", f.archive_dir().display());
                }
                for b in all {
                    let how = if b.protected { "password protected" } else { "secrets left out" };
                    println!("{}  {:>10}  {}  {how}", b.name, size_words(b.size), date(b.created));
                }
                0
            }
            Backup::Inspect { file, password } => match open(f, &file, &password, areas) {
                Ok(inn) => {
                    println!("Every file checked out.");
                    describe(&inn);
                    0
                }
                Err(code) => code,
            },
            Backup::Restore { file, parts, yes, password } => {
                let inn = match open(f, &file, &password, areas) {
                    Ok(inn) => inn,
                    Err(code) => return code,
                };
                println!("Every file checked out.");
                describe(&inn);
                let parts: Vec<String> =
                    if parts.is_empty() { inn.parts.iter().map(|p| p.id.clone()).collect() } else { parts };
                if parts.is_empty() {
                    eprintln!("This backup holds nothing to restore.");
                    return 1;
                }
                println!(
                    "\nThis replaces {} in {}.\nWhat's there now is moved to a safety copy in its backups folder first.",
                    parts.join(", "),
                    f.data.display()
                );
                if !yes && !confirm("RESTORE") {
                    println!("Nothing changed.");
                    return 1;
                }
                if let Err(e) = inn.stage(f, &crate::StageOptions { parts, hooks: progress() }) {
                    return fail(e);
                }
                waiting_or_apply(f, "To change your mind before then: wittymediaserver backup cancel")
            }
            Backup::Undo { copy } => {
                let Some(name) = copy.or_else(|| safety_copies(f).first().map(|c| c.name.clone())) else {
                    println!("There's no safety copy to go back to.");
                    return 1;
                };
                if let Err(e) = ask_undo(f, &name) {
                    return fail(e);
                }
                waiting_or_apply(f, "")
            }
            Backup::Cancel => match cancel(f) {
                Ok(true) => {
                    println!("The restore that was waiting is canceled. Nothing changed.");
                    0
                }
                Ok(false) => {
                    println!("No restore was waiting.");
                    0
                }
                Err(e) => fail(e),
            },
        }
    }
}

fn date(at: i64) -> String {
    let t = jiff::Timestamp::from_second(at).unwrap_or(jiff::Timestamp::UNIX_EPOCH);
    t.strftime("%Y-%m-%d %H:%M UTC").to_string()
}

fn open(f: &Folders, file: &Path, password: &PasswordArgs, areas: &[wms_db::Area]) -> Result<crate::Inspection, i32> {
    let password = password.get("Password of this backup: ").map_err(|e| fail(e).max(2))?;
    inspect(file, password.as_deref(), f, areas, &progress()).map_err(fail)
}

fn describe(i: &crate::Inspection) {
    print!("Backup from {}, made by version {}", date(i.created), i.server_version);
    println!("{}:", if i.protected { ", password protected" } else { "" });
    for p in &i.parts {
        let files = if p.files > 0 { format!(" {} files, {}", p.files, size_words(p.bytes)) } else { String::new() };
        let rows = if p.rows > 0 { format!(" {} rows", p.rows) } else { String::new() };
        println!("  {:<32}{files}{rows}", p.label);
    }
    if !i.accounts.is_empty() {
        println!("Accounts afterward:");
        for a in &i.accounts {
            println!("  {}{}", a.name, if a.admin { " (administrator)" } else { "" });
        }
    }
    if !i.libraries.is_empty() {
        println!("Library folders it points at:");
        for l in &i.libraries {
            println!("  {}: {}", l.name, l.folders.join(", "));
        }
    }
    for (title, list) in [
        ("Web addresses it adds:", &i.addresses),
        ("Left out of what would be restored:", &i.dropped),
        ("Metadata files changed by hand:", &i.hand_edited),
        ("Problems in those files:", &i.problems),
        ("Good to know:", &i.notes),
    ] {
        if !list.is_empty() {
            println!("{title}");
            list.iter().for_each(|s| println!("  {s}"));
        }
    }
}

/// With a server running the swap waits for its next start; otherwise it is made now.
fn waiting_or_apply(f: &Folders, hint: &str) -> i32 {
    if server_running(&f.data) {
        println!("A server is running on this folder. Restart it, and this happens as it starts.");
        if !hint.is_empty() {
            println!("{hint}");
        }
        return 0;
    }
    match apply(f) {
        None => {
            eprintln!("Nothing was waiting.");
            1
        }
        Some(r) if !r.ok => fail(r.error),
        Some(r) => {
            if r.mode == "undo" {
                println!("Done: what the restore replaced is back.");
            } else {
                println!("Restored. Everyone signs in again with the name and password in the backup.");
            }
            if !r.safety.is_empty() {
                println!(
                    "What was there is kept in {}. To go back: wittymediaserver backup undo",
                    f.dir().join(&r.safety).display()
                );
            }
            r.notes.iter().for_each(|n| println!("{n}"));
            0
        }
    }
}

/// `reset ...`: back to a new install at the next start.
#[derive(Debug, Args)]
pub struct Reset {
    /// Delete everything for good, earlier copies too, instead of keeping a copy.
    #[arg(long)]
    pub delete: bool,
    /// Don't ask first.
    #[arg(long, short)]
    pub yes: bool,
    /// List the copies kept by earlier resets, newest first.
    #[arg(long)]
    pub list: bool,
    /// Bring a kept copy back at the next start. What's there now becomes a new copy.
    #[arg(long, value_name = "COPY")]
    pub restore: Option<String>,
    /// Take back a reset that is waiting.
    #[arg(long)]
    pub cancel: bool,
    /// Remove one kept copy for good.
    #[arg(long, value_name = "COPY")]
    pub delete_copy: Option<String>,
}

impl Reset {
    /// Does it and returns the exit code. `libraries` are the library folders, which are never touched.
    pub fn run(&self, f: &reset::Folders, libraries: &[PathBuf]) -> i32 {
        if self.list {
            reset::copies(&f.data).iter().for_each(|c| println!("{}  {} MB", c.name, c.bytes >> 20));
            return 0;
        }
        if let Some(name) = &self.delete_copy {
            return match reset::delete_copy(&f.data, name) {
                Ok(()) => {
                    println!("{name} is deleted.");
                    0
                }
                Err(e) => fail(e),
            };
        }
        if self.cancel {
            return match reset::cancel(&f.data) {
                Ok(true) => {
                    println!("The reset that was waiting is canceled. Nothing changed.");
                    0
                }
                Ok(false) => {
                    println!("No reset was waiting.");
                    0
                }
                Err(e) => fail(e),
            };
        }
        let outside = match reset::check(f, libraries) {
            Ok(o) => o,
            Err(e) => return fail(e),
        };
        let data = f.data.display();
        let mut request = reset::Request::new(reset::Mode::KeepCopy, outside);
        if let Some(copy) = &self.restore {
            request.mode = reset::Mode::Restore;
            request.copy.clone_from(copy);
            println!(
                "This replaces everything in {data} with the copy {copy}.\nWhat's there now is kept as another copy."
            );
        } else {
            if self.delete {
                request.mode = reset::Mode::Delete;
                println!("This DELETES everything in {data} for good, including copies from earlier resets:");
            } else {
                println!("This moves everything in {data} into a copy inside it, and starts again from a new install:");
            }
            println!(
                "  every account and sign-in, libraries and watch progress, all settings and keys, game saves and"
            );
            println!("  cores, TV setup and recordings kept in that folder, installed modules, logs and caches.");
            println!("Your media files, the program and its config file stay.");
        }
        if !self.yes && !confirm("RESET") {
            println!("Nothing changed.");
            return 1;
        }
        match reset::ask(&f.data, request) {
            Err(e) => fail(e),
            Ok(_) => {
                println!("It happens the next time the server starts. If it's running, restart it now.");
                println!("To change your mind before then: wittymediaserver reset --cancel");
                0
            }
        }
    }
}

/// The library folders a data folder's database names, read without changing anything. Empty if it has none.
pub fn library_folders(data: &Path) -> Vec<PathBuf> {
    let Ok(c) = create::open_read_only(&data.join(wms_db::FILE)) else { return vec![] };
    let Ok(mut q) = c.prepare("SELECT path FROM library_folders") else { return vec![] };
    q.query_map([], |r| r.get::<_, String>(0))
        .map(|r| r.filter_map(Result::ok).map(PathBuf::from).collect())
        .unwrap_or_default()
}
