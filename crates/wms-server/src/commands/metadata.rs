// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `metadata`: the folder of text files for putting titles right by hand, for when the server can't start or a terminal
//! is handier. It works on the same files as Settings.

use std::{
    io::Write,
    path::{Path, PathBuf},
};

use wms_config::Config;
use wms_core::Core;
use wms_db::Db;
use wms_library::{Library, StopFlag};
use wms_pictures::ImageCache;
use wms_scan::{
    metafolder::{folder, plan::FileChange},
    sidecars::{Problem, Severity, has_errors},
};

/// What `metadata` can do.
#[derive(Debug, clap::Subcommand)]
pub enum MetadataCommand {
    /// Write a plain text file for each title into the metadata folder. Files you've edited are left alone.
    Export {
        /// Only this library, by its number.
        #[arg(long, value_name = "ID", value_parser = clap::value_parser!(i64).range(1..))]
        library: Option<i64>,
    },
    /// Say what's wrong with any file there, by file and line. It needs no database.
    Check,
    /// Say what the files would change, and with --apply change it.
    Apply {
        /// Change the titles. Without it nothing is changed.
        #[arg(long)]
        apply: bool,
        /// Only say what would change, which is what happens anyway.
        #[arg(long, conflicts_with = "apply")]
        dry_run: bool,
    },
    /// Take back everything one apply changed.
    Undo {
        /// The name `apply` gave when it was done.
        batch: String,
    },
}

/// Runs `metadata` and gives the exit code: 0 all is well, 1 something needs a look.
pub fn run(command: &MetadataCommand, config: &Config) -> i32 {
    let (mut out, mut err) = (std::io::stdout().lock(), std::io::stderr().lock());
    match work(command, config, &mut out) {
        Ok(code) => code,
        Err(Stop::Said(why)) => {
            let _ = writeln!(err, "{why}");
            1
        }
        // Whoever was reading has gone, which is how `| head` ends.
        Err(Stop::Unread) => 0,
    }
}

/// Why it ended early.
enum Stop {
    Said(String),
    Unread,
}

impl From<std::io::Error> for Stop {
    fn from(_: std::io::Error) -> Self {
        Stop::Unread
    }
}

fn said(error: impl std::fmt::Display) -> Stop {
    Stop::Said(error.to_string())
}

fn work(command: &MetadataCommand, config: &Config, out: &mut impl Write) -> Result<i32, Stop> {
    let dir = config.data_dir.join(folder::DIR_NAME);
    if matches!(command, MetadataCommand::Check) {
        return check(&dir, out);
    }
    let changes = matches!(command, MetadataCommand::Undo { .. } | MetadataCommand::Apply { apply: true, .. });
    if changes && wms_instance::lock::Instance::held(&config.data_dir) {
        return Err(said(
            "A server is running on this data folder. Use Settings > Repair instead, or stop the server first.",
        ));
    }
    if !config.data_dir.join(wms_db::FILE).is_file() {
        return Err(Stop::Said(format!(
            "There's no database in {}, so there's nothing to compare the files with. Is that the right folder? --data sets it.",
            config.data_dir.display()
        )));
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().map_err(said)?;
    runtime.block_on(async {
        let db = Db::open(&config.data_dir).map_err(|e| Stop::Said(format!("The database can't be opened: {e}")))?;
        let core = Core::new(db.clone()).await.map_err(said)?;
        let library = Library::start(db, core).await.map_err(said)?;
        let stop = StopFlag::default();
        match command {
            MetadataCommand::Check => check(&dir, out),
            MetadataCommand::Export { library: only } => {
                let done = library
                    .metafolder_export(*only, &dir, &stop)
                    .await
                    .map_err(|e| Stop::Said(format!("The export stopped: {e}")))?;
                problems(out, &done.problems)?;
                writeln!(
                    out,
                    "{}: {} written, {} already up to date, {} left alone because they have edits you haven't applied.",
                    count(done.total, "title"),
                    done.written,
                    done.unchanged,
                    done.kept
                )?;
                writeln!(out, "The files are in {}", dir.display())?;
                Ok(0)
            }
            MetadataCommand::Apply { apply: false, .. } => {
                let found = library.metafolder_preview(&dir).await.map_err(said)?;
                problems(out, &found.problems)?;
                changed(out, &found.changes)?;
                if found.total == 0 {
                    writeln!(out, "Nothing would change.")?;
                } else {
                    writeln!(
                        out,
                        "{} would change. Nothing has yet: run this with --apply to change them.",
                        count(found.total, "title")
                    )?;
                }
                Ok(i32::from(has_errors(&found.problems)))
            }
            MetadataCommand::Apply { apply: true, .. } => {
                let images = ImageCache::new(PathBuf::from(&config.metadata_dir));
                let done = library.metafolder_apply(&dir, &images, None, &stop).await.map_err(said)?;
                problems(out, &done.result.problems)?;
                changed(out, &done.result.changes)?;
                writeln!(
                    out,
                    "{} changed, {} left out.",
                    count(done.result.applied, "title"),
                    count(done.result.skipped, "file")
                )?;
                if !done.batch.is_empty() {
                    writeln!(out, "To take it all back: wittymediaserver metadata undo {}", done.batch)?;
                }
                Ok(i32::from(has_errors(&done.result.problems)))
            }
            MetadataCommand::Undo { batch } => {
                let back = library.metafolder_undo(batch).await.map_err(said)?;
                writeln!(out, "Undone: {} back as before.", count(back, "title"))?;
                Ok(0)
            }
        }
    })
}

fn check(dir: &Path, out: &mut impl Write) -> Result<i32, Stop> {
    let (found, files) = folder::check_dir_count(dir);
    problems(out, &found)?;
    if files == 0 && found.is_empty() {
        writeln!(out, "{} has no files in it yet. Make them with: wittymediaserver metadata export", dir.display())?;
        return Ok(0);
    }
    if has_errors(&found) {
        writeln!(
            out,
            "{} looked at: there's something to fix. The other files are fine, and apply without these.",
            count(files, "file")
        )?;
        return Ok(1);
    }
    writeln!(out, "{} looked at, and all can be used.", count(files, "file"))?;
    Ok(0)
}

fn count(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

fn problems(out: &mut impl Write, list: &[Problem]) -> Result<(), Stop> {
    for problem in list {
        let word = if problem.severity == Severity::Error { "problem" } else { "note" };
        writeln!(out, "{word}: {problem}")?;
    }
    Ok(())
}

fn changed(out: &mut impl Write, list: &[FileChange]) -> Result<(), Stop> {
    for change in list {
        writeln!(out, "{}", change.file)?;
        for field in &change.fields {
            writeln!(out, "  {}: {:?} -> {:?}", field.label, field.old, field.new)?;
        }
    }
    Ok(())
}
