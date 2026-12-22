// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The uninstaller with windows and buttons: `Uninstall WittyMediaServer.exe` on Windows, `Uninstall
//! WittyMediaServer.app` on a Mac. What it removes and how is `wms_update::uninstall`, the same as `wittymediaserver
//! --uninstall`, with the same flags: `/S` alone is silent and keeps the data, `/S /RemoveData` is a full clean-up.
//!
//! It asks first, with nobody's special rights. A worker then does the removing: raised to an administrator when
//! something needs that, and on Windows a copy in the temp folder, since a running program can't be deleted there.

// No console window opens behind the dialogs.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod questions;

use std::{path::PathBuf, process::ExitCode};

use wittymediaserver_tray::desktop;
use wms_update::uninstall::{Args, Env, here, make_plan, parse_args, remove_self_later, run_cli, write_report};

/// Why nothing was removed.
#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("There's nowhere to ask: {0}. Use wittymediaserver --uninstall in a terminal instead.")]
    Dialog(#[from] desktop::Error),
    #[error("{0}")]
    Start(String),
    #[error("There's no room for the list of what is removed: {0}")]
    Report(#[from] std::io::Error),
    #[cfg(not(windows))]
    #[error("It needs an administrator's password, and that wasn't given.")]
    NotAllowed,
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let args = match parse_args(&argv) {
        Ok(args) => args,
        Err(why) => {
            say(false, "That can't be done", &why);
            return ExitCode::from(2);
        }
    };
    if args.dry_run {
        return dry_run(&argv, &args);
    }
    let mut env = here();
    if let Some(folder) = &args.program_folder {
        env.self_root = Some(folder.clone());
    }
    if args.worker {
        return done(work(&env, &args));
    }
    let quiet = args.yes;
    match ask(&env, args) {
        Ok(ok) => done(ok),
        Err(error) => {
            say(quiet, "WittyMediaServer wasn't removed", &error.to_string());
            ExitCode::FAILURE
        }
    }
}

fn done(ok: bool) -> ExitCode {
    if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

/// Tells someone, in a dialog when there is a desktop.
fn say(quiet: bool, title: &str, text: &str) {
    if quiet || desktop::ask(title, text, &["OK"]).is_err() {
        eprintln!("{title}\n{text}");
    }
}

/// Says what would go and changes nothing, as the command line's `--dry-run` does.
fn dry_run(argv: &[String], args: &Args) -> ExitCode {
    let mut out = Vec::new();
    let code = run_cli(argv, &mut std::io::empty(), &mut out);
    let text = String::from_utf8_lossy(&out);
    if args.yes || args.json || desktop::headless() {
        print!("{text}");
    } else {
        say(false, "What would be removed", &questions::shorten(&text));
    }
    done(code == 0)
}

/// The part a person sees first. Whether everything asked for went, as far as is known when this returns.
fn ask(env: &Env, mut args: Args) -> Result<bool, Error> {
    let plan = make_plan(env);
    let found = questions::Found::in_plan(&plan);
    if !found.anything {
        say(args.yes, "There's nothing to remove", "Nothing of WittyMediaServer was found on this computer.");
        return Ok(true);
    }
    args.unattended = args.yes;
    if !args.yes {
        match questions::put(found, &args, |q| desktop::ask(q.title, &q.text, q.buttons))? {
            Some(wanted) => args.options = wanted,
            None => return Ok(false),
        }
    }
    args.program_folder = env.self_root.clone();
    if args.report.is_none() {
        args.report = Some(report_file()?);
    }
    start(&args, plan.needs_admin(args.options) && !env.is_admin)
}

/// Where the list of what was removed goes: a new folder only this person can write in, as an administrator's worker
/// may be the one to write it. It outlives everything removed.
fn report_file() -> std::io::Result<PathBuf> {
    let folder = tempfile::Builder::new().prefix("WittyMediaServer-removed-").tempdir()?.keep();
    Ok(folder.join("What was removed.txt"))
}

/// Removes everything asked for, and says what happened if someone is there to read it.
fn work(env: &Env, args: &Args) -> bool {
    let outcome = make_plan(env).execute(args.options);
    write_report(args.report.as_deref(), &outcome);
    remove_self_later();
    if !args.unattended {
        say(false, questions::verdict(outcome.ok()), &questions::result(&outcome, args.report.as_deref()));
    }
    outcome.ok()
}

/// Starts the worker. This program has to end for its own file to go, so the worker is the one that says how it went.
#[cfg(windows)]
fn start(args: &Args, elevate: bool) -> Result<bool, Error> {
    let mut flags = args.flags();
    if args.unattended {
        flags.push("--unattended".into());
    }
    wms_update::uninstall::start_worker(&flags, elevate).map(|()| true).map_err(Error::Start)
}

/// Runs the worker and says how it went: a running program can be deleted here. It asks for an administrator's
/// password in the system's own dialog, and the worker, which may be root, shows nothing itself.
#[cfg(not(windows))]
fn start(args: &Args, elevate: bool) -> Result<bool, Error> {
    let me = std::env::current_exe().map_err(|e| Error::Start(e.to_string()))?;
    let mut flags = args.flags();
    flags.push("--unattended".into());
    let mut command = if elevate { raised(&me, &flags) } else { std::process::Command::new(&me) };
    if !elevate {
        command.args(&flags);
    }
    let status = command.status().map_err(|e| Error::Start(e.to_string()))?;
    // It leaves its list whatever happened, so without one it never ran.
    let list = args.report.as_deref().and_then(|p| std::fs::read_to_string(p).ok());
    let Some(list) = list else {
        return Err(if elevate { Error::NotAllowed } else { Error::Start("The removal didn't start.".into()) });
    };
    let mut text = questions::shorten(&list);
    if let Some(path) = &args.report {
        text.push_str(&format!("\n\nThe full list is in {}", path.display()));
    }
    say(args.unattended, questions::verdict(status.success()), &text);
    Ok(status.success())
}

/// The worker's command with administrator's rights, which the system asks for.
#[cfg(target_os = "macos")]
fn raised(me: &std::path::Path, flags: &[String]) -> std::process::Command {
    let line = std::iter::once(me.to_string_lossy().into_owned()).chain(flags.iter().cloned());
    let line = line.map(|word| format!("'{}'", word.replace('\'', r"'\''"))).collect::<Vec<_>>().join(" ");
    let script = line.replace('\\', r"\\").replace('"', "\\\"");
    let mut command = std::process::Command::new("/usr/bin/osascript");
    command.args(["-e", &format!("do shell script \"{script}\" with administrator privileges")]);
    command
}

/// The worker's command with administrator's rights, which the system asks for.
#[cfg(not(any(windows, target_os = "macos")))]
fn raised(me: &std::path::Path, flags: &[String]) -> std::process::Command {
    let mut command = std::process::Command::new("pkexec");
    command.arg(me).args(flags);
    command
}
