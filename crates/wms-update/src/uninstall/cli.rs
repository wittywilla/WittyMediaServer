// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `wittymediaserver --uninstall` and the separate uninstaller program: the same flags, and questions in plain words.

use std::{
    io::{BufRead, Write},
    path::{Path, PathBuf},
};

use super::{Env, Group, Options, Os, Outcome, Plan, here, make_plan, remove_self_later, start_worker};

/// How the uninstallers are told what to do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Args {
    /// What to remove.
    pub options: Options,
    /// The answer to the data question, given up front: keep it.
    pub keep_data: bool,
    /// Don't ask anything.
    pub yes: bool,
    /// Say what would go, and stop.
    pub dry_run: bool,
    /// The result as JSON.
    pub json: bool,
    /// The folder a copy in the temp folder was started from.
    pub program_folder: Option<PathBuf>,
    /// The questions were asked: do the work.
    pub worker: bool,
    /// Write the result here as well.
    pub report: Option<PathBuf>,
    /// Nobody is there: a worker shows no dialog when it's done.
    pub unattended: bool,
}

const USAGE: &str = "usage: wittymediaserver --uninstall [--keep-data | --remove-data] [--remove-recordings] [--remove-backups] [--yes] [--dry-run] [--json] [--report <file>]";

/// Reads the flags both uninstallers share: `--name` for the command line, and `/Name`, as Windows installers have
/// them.
pub fn parse_args(argv: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut i = 0;
    while i < argv.len() {
        let raw = &argv[i];
        let name = raw.trim_start_matches(['-', '/']).to_lowercase();
        let mut value = || -> Result<String, String> {
            i += 1;
            argv.get(i).cloned().ok_or_else(|| format!("{raw} needs a value."))
        };
        match name.as_str() {
            "uninstall" => {}
            "remove-data" | "removedata" => a.options.remove_data = true,
            "keep-data" | "keepdata" => a.keep_data = true,
            "remove-recordings" | "removerecordings" => a.options.remove_recordings = true,
            "remove-backups" | "removebackups" => a.options.remove_backups = true,
            "yes" | "y" | "s" | "silent" | "quiet" | "q" => a.yes = true,
            "dry-run" | "dryrun" => a.dry_run = true,
            "json" => a.json = true,
            "worker" => a.worker = true,
            "unattended" => a.unattended = true,
            "program-folder" => a.program_folder = Some(value()?.into()),
            "report" => a.report = Some(value()?.into()),
            _ => return Err(format!("{raw} isn't an option of the uninstaller.")),
        }
        i += 1;
    }
    if a.unattended {
        a.yes = true;
    }
    if a.options.remove_data && a.keep_data {
        return Err("--remove-data and --keep-data can't go together.".into());
    }
    Ok(a)
}

impl Args {
    /// The worker's command line for these answers.
    pub fn flags(&self) -> Vec<String> {
        let mut f: Vec<String> = vec!["--worker".into(), "--yes".into()];
        f.push(if self.options.remove_data { "--remove-data" } else { "--keep-data" }.into());
        if self.options.remove_recordings {
            f.push("--remove-recordings".into());
        }
        if self.options.remove_backups {
            f.push("--remove-backups".into());
        }
        if let Some(p) = &self.program_folder {
            f.extend(["--program-folder".into(), p.to_string_lossy().into_owned()]);
        }
        if let Some(r) = &self.report {
            f.extend(["--report".into(), r.to_string_lossy().into_owned()]);
        }
        f
    }

    /// The worker's command line when the program is the server, which would otherwise take flags it doesn't know for
    /// flags to serve with.
    fn command_flags(&self) -> Vec<String> {
        std::iter::once("--uninstall".to_owned()).chain(self.flags()).collect()
    }
}

/// A place for the list of what was removed that outlives everything removed.
pub fn report_path() -> PathBuf {
    let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    std::env::temp_dir().join(format!("WittyMediaServer-uninstall-{seconds}.txt"))
}

/// Keeps the result where it was asked for.
pub fn write_report(path: Option<&Path>, outcome: &Outcome) {
    if let Some(path) = path {
        let _ = std::fs::write(path, outcome.report());
    }
}

const NO_MEDIA: &str = "Your movies, shows, music, photos, books and games are never touched.";

fn ask_yes(input: &mut dyn BufRead, out: &mut dyn Write, question: &str) -> bool {
    let _ = write!(out, "{question} [y/N] ");
    let _ = out.flush();
    let mut line = String::new();
    let _ = input.read_line(&mut line);
    matches!(line.trim().to_lowercase().as_str(), "y" | "yes")
}

/// `wittymediaserver --uninstall`, for people whose installer has gone missing as much as for scripts. It asks in
/// plain words unless told the answers. Returns the exit code.
pub fn run_cli(argv: &[String], input: &mut dyn BufRead, out: &mut dyn Write) -> i32 {
    let args = match parse_args(argv) {
        Ok(a) => a,
        Err(e) => {
            let _ = writeln!(out, "{e}\n{USAGE}");
            return 2;
        }
    };
    let mut env = here();
    if let Some(folder) = &args.program_folder {
        env.self_root = Some(folder.clone());
    }
    run_with(&env, args, input, out)
}

fn print_kept(plan: &Plan, out: &mut dyn Write) {
    for k in &plan.kept {
        let _ = writeln!(out, "  {}: {}", k.name, k.reason);
    }
}

/// [`run_cli`] on a given machine, which is how it is tested.
pub(crate) fn run_with(env: &Env, mut a: Args, input: &mut dyn BufRead, out: &mut dyn Write) -> i32 {
    let plan = make_plan(env);
    if plan.items.is_empty() {
        let _ = writeln!(out, "Nothing of WittyMediaServer was found on this computer.");
        print_kept(&plan, out);
        return 0;
    }
    if !a.json {
        let _ = writeln!(out, "This removes WittyMediaServer from this computer:");
        let _ = write!(out, "{}", plan.describe(Group::Program));
        let _ = writeln!(out, "{NO_MEDIA}");
    }
    let asking = !a.yes && !a.dry_run;
    if asking && plan.has(Group::Data) && !a.keep_data && !a.options.remove_data {
        let _ = writeln!(out, "\nYour library, accounts and settings:");
        let _ = write!(out, "{}", plan.describe(Group::Data));
        a.options.remove_data =
            ask_yes(input, out, "Delete these too? If you keep them, they're there if you install it again.");
    }
    if asking && plan.has(Group::Recordings) && !a.options.remove_recordings {
        let _ = writeln!(out, "\nRecorded TV:");
        let _ = write!(out, "{}", plan.describe(Group::Recordings));
        a.options.remove_recordings = ask_yes(input, out, "Delete your recordings too?");
    }
    if asking && plan.has(Group::Backups) && !a.options.remove_backups {
        let _ = writeln!(out, "\nYour backups:");
        let _ = write!(out, "{}", plan.describe(Group::Backups));
        a.options.remove_backups = ask_yes(
            input,
            out,
            "Delete your backups too? If you keep them, you can restore from them after installing it again.",
        );
    }
    if a.dry_run {
        if a.json {
            if let Ok(text) = serde_json::to_string(&plan) {
                let _ = writeln!(out, "{text}");
            }
            return 0;
        }
        for (flag, group) in [
            ("--remove-data", Group::Data),
            ("--remove-recordings", Group::Recordings),
            ("--remove-backups", Group::Backups),
        ] {
            if group == Group::Data || plan.has(group) {
                let _ = writeln!(out, "\nWith {flag} it would also remove:");
                let _ = write!(out, "{}", plan.describe(group));
            }
        }
        if !plan.kept.is_empty() {
            let _ = writeln!(out, "\nIt would leave in place:");
            print_kept(&plan, out);
        }
        let _ = writeln!(out, "\nNothing was changed.");
        return 0;
    }
    if !a.yes && !ask_yes(input, out, "\nGo ahead?") {
        let _ = writeln!(out, "Nothing was changed.");
        return 1;
    }
    if plan.needs_admin(a.options) && !env.is_admin && !a.worker {
        let _ = writeln!(
            out,
            "{}",
            if env.os == Os::Windows {
                "Some of this needs an administrator. Open a terminal with Run as administrator and try again, or use Uninstall WittyMediaServer."
            } else {
                "Some of this needs root. Try again with sudo."
            }
        );
        return 1;
    }
    if cfg!(windows)
        && env.os == Os::Windows
        && !a.worker
        && let Some(root) = &env.self_root
    {
        // A running program can't be deleted here. A copy in the temp folder does the work.
        a.program_folder = Some(root.clone());
        let report = a.report.get_or_insert_with(report_path).clone();
        if let Err(e) = start_worker(&a.command_flags(), false) {
            let _ = writeln!(out, "Could not start: {e}");
            return 1;
        }
        let _ = writeln!(
            out,
            "Removing it now, in the background. The list of what was removed will be in {}",
            report.display()
        );
        return 0;
    }
    let outcome = plan.execute(a.options);
    if a.json {
        if let Ok(text) = serde_json::to_string(&outcome) {
            let _ = writeln!(out, "{text}");
        }
    } else {
        let _ = writeln!(out, "\n{}", outcome.report());
    }
    write_report(a.report.as_deref(), &outcome);
    if a.worker {
        remove_self_later();
    }
    i32::from(!outcome.ok())
}

/// Takes the program's own command line when it is one of the removal commands, and runs it. Call it first in `main`:
/// `uninstall`, `--uninstall`, `-uninstall` and `/uninstall` remove the program; `--secure-service-data <folder>` is
/// what the Windows installer runs as an administrator. Everything else is `None`, for the program to go on with.
pub fn intercept(args: &[String]) -> Option<i32> {
    let first = args.first()?.as_str();
    match first {
        "uninstall" | "--uninstall" | "-uninstall" | "/uninstall" => {
            let stdin = std::io::stdin();
            Some(run_cli(&args[1..], &mut stdin.lock(), &mut std::io::stdout()))
        }
        "--secure-service-data" => {
            if args.len() != 2 {
                eprintln!("usage: wittymediaserver --secure-service-data <folder>");
                return Some(2);
            }
            Some(match super::secure_service_data(Path::new(&args[1])) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            })
        }
        _ => None,
    }
}
