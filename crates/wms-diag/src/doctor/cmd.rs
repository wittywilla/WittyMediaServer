// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The `doctor` command: `doctor`, `doctor list`, `doctor remap` and `doctor reinstall`.
//!
//! It doesn't start a server, open a port or need FFmpeg, so it works when nothing else does, and it runs even when
//! the config file is bad: that is one of the things it is for.

use std::{
    io::{BufRead, Write},
    path::PathBuf,
    process::ExitCode,
    sync::Arc,
};

use super::{
    AppControl, DoctorEnv, FixResult, Issue, MetadataSource, ModuleHost, ModuleStore, Safety, all_checks, apply_fixes,
    apply_remap, plan_remap, run_doctor, selected,
};

/// Nothing needs attention.
pub const EXIT_CLEAN: u8 = 0;
/// Something does.
pub const EXIT_PROBLEMS: u8 = 1;
/// The doctor couldn't run.
pub const EXIT_FAILED: u8 = 2;

/// What the program passes in from the parts of the server the doctor doesn't own. Everything is optional: what's
/// missing is said plainly, and the checks that need it say they weren't made.
#[derive(Default, Clone)]
pub struct Hooks {
    /// The module host, for `doctor reinstall`.
    pub module_host: Option<Arc<dyn ModuleHost>>,
    /// The metadata area's tables.
    pub metadata: Option<Arc<dyn MetadataSource>>,
    /// How installed modules are read, if the module host does it better than the built-in way.
    pub module_store: Option<Arc<dyn ModuleStore>>,
    /// Every part of the database the server keeps tables in, for a rebuild.
    pub areas: Vec<wms_db::Area>,
    /// Windows' Smart App Control.
    pub app_control: Option<Arc<dyn AppControl>>,
}

/// The `doctor` command.
#[derive(Debug, clap::Args)]
#[command(
    about = "Find and fix problems with this server's data and install",
    long_about = "Finds and fixes problems with this server's data and install. It works with the server stopped, when \
nothing else will. Without --fix it only looks, and changes nothing.\n\nExit code: 0 nothing needs attention, 1 something \
does, 2 it couldn't run."
)]
pub struct DoctorArgs {
    /// What to do instead of looking at everything.
    #[command(subcommand)]
    pub command: Option<DoctorCommand>,
    /// The server's folders and settings, as for the server itself.
    #[command(flatten)]
    pub options: wms_config::Options,
    /// Fix what can be fixed. A safety copy is made first.
    #[arg(long)]
    pub fix: bool,
    /// Only these checks: ids separated by commas, or an area (data, metadata, modules, install, features).
    #[arg(long, value_delimiter = ',', value_name = "IDS OR AREA")]
    pub only: Vec<String>,
    /// With --fix, only fixes that can't lose anything.
    #[arg(long)]
    pub safe_only: bool,
    /// One report for a program on standard output.
    #[arg(long)]
    pub json: bool,
    /// With --fix, don't ask before the fixes that change data.
    #[arg(long)]
    pub yes: bool,
    /// Also try the port by listening on it for a moment, on this machine only.
    #[arg(long)]
    pub try_port: bool,
}

/// The things the doctor does besides looking.
#[derive(Debug, clap::Subcommand)]
pub enum DoctorCommand {
    /// Every check, its area and its question.
    List,
    /// A library's drive or folder moved: rewrite the paths. Only with --fix, and only if most of its files are in the
    /// new place.
    Remap {
        /// The server's folders and settings.
        #[command(flatten)]
        options: wms_config::Options,
        /// Where the folder was.
        #[arg(long, value_name = "OLD")]
        from: String,
        /// Where the folder is now.
        #[arg(long, value_name = "NEW")]
        to: String,
        /// Do it. A safety copy is made first.
        #[arg(long)]
        fix: bool,
    },
    /// Download a module again from its publisher. Needs the internet.
    Reinstall {
        /// The server's folders and settings.
        #[command(flatten)]
        options: wms_config::Options,
        /// The module's id.
        module: String,
    },
}

/// Runs the command for the program, with the terminal as input and output.
pub fn run(args: DoctorArgs, hooks: Hooks) -> ExitCode {
    let stdin = std::io::stdin();
    let code = run_with(args, hooks, &mut stdin.lock(), &mut std::io::stdout(), &mut std::io::stderr());
    ExitCode::from(code)
}

/// Runs the command with its input and output given, and answers the exit code.
pub fn run_with(
    args: DoctorArgs,
    hooks: Hooks,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    match args.command {
        Some(DoctorCommand::List) => {
            for c in all_checks() {
                let _ = writeln!(out, "{:<20} {:<9} {}", c.id, c.area.word(), c.title);
            }
            EXIT_CLEAN
        }
        Some(DoctorCommand::Remap { options, from, to, fix }) => remap(options, &from, &to, fix, hooks, out, err),
        Some(DoctorCommand::Reinstall { options, module }) => reinstall(options, &module, hooks, out, err),
        None => look_and_fix(args, hooks, input, out, err),
    }
}

/// The system's usual place for a program's data, which the config crate doesn't hand out when its file is bad.
fn default_data_dir() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(windows) {
        Some(var("LOCALAPPDATA")?.join("WittyMediaServer"))
    } else if cfg!(target_os = "macos") {
        Some(var("HOME")?.join("Library/Application Support/WittyMediaServer"))
    } else {
        let base = var("XDG_DATA_HOME").or_else(|| Some(var("HOME")?.join(".local/share")))?;
        Some(base.join("wittymediaserver"))
    }
}

/// Works out the folders. A config file that can't be used doesn't stop the doctor: it says so, and carries on with
/// the defaults, or `--data`.
fn make_env(options: wms_config::Options, hooks: &Hooks, try_port: bool) -> Result<DoctorEnv, String> {
    let version = env!("CARGO_PKG_VERSION");
    let (asked_data, asked_file) = (options.data_dir.clone(), options.config.clone());
    let mut env = match wms_config::Config::load(options) {
        Ok(config) => {
            let mut env = DoctorEnv::new(&config.data_dir, version);
            env.log_dir = config.log_dir.clone();
            env.listen = Some(config.listen.to_string());
            env.config_file = Some(config.file.clone());
            env
        }
        Err(error) => {
            let data = asked_data
                .or_else(default_data_dir)
                .ok_or("there's no usual place for data on this system. Name a folder with --data.")?;
            let data = std::path::absolute(&data).unwrap_or(data);
            if let Err(e) = std::fs::metadata(&data) {
                return Err(format!(
                    "the data folder {} can't be used: {e}, and the settings couldn't be read: {error}",
                    data.display()
                ));
            }
            let mut env = DoctorEnv::new(&data, version);
            env.config_file = Some(asked_file.unwrap_or_else(|| data.join("config.toml")));
            env.config_error = Some(error.to_string());
            env
        }
    };
    env.program = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from));
    env.try_port = try_port;
    if let Some(m) = &hooks.metadata {
        env.metadata = Arc::clone(m);
    }
    if let Some(s) = &hooks.module_store {
        env.module_store = Arc::clone(s);
    }
    env.areas = hooks.areas.clone();
    env.app_control = hooks.app_control.clone();
    Ok(env)
}

fn exit_for(report: &super::DoctorReport) -> u8 {
    if report.healthy() { EXIT_CLEAN } else { EXIT_PROBLEMS }
}

fn look_and_fix(
    args: DoctorArgs,
    hooks: Hooks,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let checks = match selected(&args.only) {
        Ok(c) => c,
        Err(e) => {
            let _ = writeln!(err, "{e}. `wittymediaserver doctor list` shows the checks.");
            return EXIT_FAILED;
        }
    };
    let env = match make_env(args.options, &hooks, args.try_port) {
        Ok(e) => e,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return EXIT_FAILED;
        }
    };
    let mut report = run_doctor(&env, &checks, None, None);
    // With --json, standard output holds nothing but the one report: the words go to standard error.
    let json = args.json;
    macro_rules! say {
        ($($t:tt)*) => {
            if json { let _ = writeln!(err, $($t)*); } else { let _ = writeln!(out, $($t)*); }
        };
    }
    let write_report = |r: &super::DoctorReport, out: &mut dyn Write| {
        if json {
            let _ = writeln!(out, "{}", r.json());
        } else {
            let _ = write!(out, "{}", r.text());
        }
        exit_for(r)
    };
    if !args.fix {
        let code = write_report(&report, out);
        if report.fixable > 0 {
            say!(
                "\nThis was only a look: nothing was changed. To fix what can be fixed: wittymediaserver doctor --fix"
            );
        }
        return code;
    }
    if !json {
        let _ = write!(out, "{}", report.text());
    }
    // A fix can bring what was hidden behind it into view, such as the rows of a database that couldn't be read until
    // now, so it looks again a few times.
    let mut declined: Vec<String> = vec![];
    let mut copy_at = String::new();
    for _ in 0..3 {
        let mut todo: Vec<Issue> = vec![];
        for issue in &report.issues {
            if !issue.can_fix() || declined.contains(&issue.key) || (args.safe_only && issue.safety != Safety::Safe) {
                continue;
            }
            if issue.safety == Safety::Careful && !args.yes {
                if json {
                    let _ = write!(
                        err,
                        "\n{}\n  {}\nA safety copy is made first. Go ahead? Type yes: ",
                        issue.title, issue.fix
                    );
                } else {
                    let _ = write!(
                        out,
                        "\n{}\n  {}\nA safety copy is made first. Go ahead? Type yes: ",
                        issue.title, issue.fix
                    );
                    let _ = out.flush();
                }
                let mut line = String::new();
                let _ = input.read_line(&mut line);
                if line.trim().to_lowercase() != "yes" {
                    say!("  Left as it is.");
                    declined.push(issue.key.clone());
                    continue;
                }
            }
            todo.push(issue.clone());
        }
        if todo.is_empty() {
            break;
        }
        say!("\nFixing {}...", todo.len());
        let refs: Vec<&Issue> = todo.iter().collect();
        let results: Vec<FixResult> = apply_fixes(&env, &refs, "");
        let mut failed = false;
        for r in &results {
            if !r.copy.is_empty() {
                copy_at = r.copy.clone();
            }
            if r.ok {
                say!("  Fixed: {}\n    {}", r.title, r.done);
            } else {
                failed = true;
                say!("  Not fixed: {}\n    {}", r.title, r.error);
            }
        }
        report = run_doctor(&env, &checks, None, None);
        if failed {
            break; // a fix that failed would only fail again
        }
    }
    if !copy_at.is_empty() {
        say!("\nSafety copy: {copy_at}");
    }
    say!("\nAfterwards:");
    write_report(&report, out)
}

fn remap(
    options: wms_config::Options,
    from: &str,
    to: &str,
    fix: bool,
    hooks: Hooks,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let env = match make_env(options, &hooks, false) {
        Ok(e) => e,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return EXIT_FAILED;
        }
    };
    let plan = match plan_remap(&env, from, to) {
        Ok(p) => p,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return EXIT_FAILED;
        }
    };
    let _ = writeln!(out, "From: {}\nTo:   {}", plan.from, plan.to);
    if !plan.why.is_empty() {
        let _ = writeln!(out, "{}", plan.why);
    }
    if plan.roots > 0 {
        let _ = writeln!(out, "{} library folder(s) would change, and about {} values in all.", plan.roots, plan.rows);
    }
    if plan.checked > 0 {
        let _ = writeln!(out, "Looked for {} files, and {} are in the new place.", plan.checked, plan.found);
    }
    for s in &plan.sample {
        let _ = writeln!(out, "  found:     {s}");
    }
    for s in &plan.not_found {
        let _ = writeln!(out, "  not found: {s}");
    }
    if !plan.can_apply {
        return EXIT_PROBLEMS;
    }
    if !fix {
        let _ = writeln!(
            out,
            "\nThis was only a look: nothing was changed. Add --fix to do it. A safety copy is made first."
        );
        return EXIT_CLEAN;
    }
    match apply_remap(&env, from, to) {
        Err(e) => {
            let _ = writeln!(err, "Nothing was changed: {e}");
            EXIT_FAILED
        }
        Ok(done) if !done.applied => {
            let _ = writeln!(out, "{}", done.why);
            EXIT_PROBLEMS
        }
        Ok(done) => {
            let _ = writeln!(out, "\nDone. Scan the library to pick up anything new.\nSafety copy: {}", done.copy);
            EXIT_CLEAN
        }
    }
}

/// The one thing here that goes online, and only because someone asked.
fn reinstall(options: wms_config::Options, module: &str, hooks: Hooks, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let env = match make_env(options, &hooks, false) {
        Ok(e) => e,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return EXIT_FAILED;
        }
    };
    if env.server_up() {
        let _ = writeln!(err, "A server is running on this folder. Use Settings, Modules, or stop the server first.");
        return EXIT_FAILED;
    }
    let Some(host) = &hooks.module_host else {
        let _ = writeln!(err, "Modules aren't available in this build, so there is nothing to install {module} with.");
        return EXIT_FAILED;
    };
    let _ = writeln!(out, "Looking for the newest compatible version of {module} ...");
    match host.reinstall(&env.data, module) {
        Ok(()) => {
            let _ = writeln!(out, "Done. {module} was installed.");
            EXIT_CLEAN
        }
        Err(e) => {
            let _ = writeln!(err, "That didn't work: {e}");
            EXIT_PROBLEMS
        }
    }
}
