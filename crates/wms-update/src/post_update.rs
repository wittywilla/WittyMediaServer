// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! After an update to a new minor version nobody can use the server until every module made for the older version
//! is updated or removed. This is the part of that which lives with updating: what the server remembers between
//! versions (SET-172), and `wittymediaserver setup --post-update` for an admin in a terminal (SYS-293, SET-258).
//!
//! The module host, a later crate, implements [`PostUpdateHost`]; this crate words the command and runs it in order.

use std::io::Write;

use crate::version::Version;

/// The version that last finished starting up (or finished setup): what an update is measured from.
pub const LAST_RUN_VERSION: &str = "lastRunVersion";
/// The version updated from while post-update setup waits; empty when it doesn't.
pub const POST_UPDATE_FROM: &str = "postUpdateFrom";
/// The modules that needed a choice when setup was first opened, so finishing can say how many were updated and removed.
pub const POST_UPDATE_MODULES: &str = "postUpdateModules";
/// The modules an administrator chose to keep turned off for now, as a JSON list of ids.
pub const POST_UPDATE_KEPT_OFF: &str = "postUpdateKeptOff";
/// Prefix of the setting that is `1` once an administrator turned off What's new; the administrator's id follows.
pub const WHATS_NEW_HIDDEN: &str = "whatsNewHidden.";

/// Whether an update from `last` to `current` needs post-update setup: only a new minor does (0.9 to 0.10), never a
/// patch or a step back. `None` for `last` means the server never wrote one: a fresh start has first run instead,
/// so nothing waits.
pub fn needs_post_update(last: Option<&str>, current: &str) -> bool {
    let (Some(last), Some(current)) = (last.and_then(Version::parse), Version::parse(current)) else { return false };
    last.minor() < current.minor()
}

/// What a module needs a choice about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Situation {
    /// A version made for this server is ready.
    NeedsUpdate,
    /// No version for this server yet.
    NotReady,
    /// Taken back by its publisher for a security problem.
    Withdrawn,
    /// Refused: signature or publisher rules.
    Refused,
    /// The catalogue can't be reached to know.
    Offline,
}

/// One installed module the server won't run after an update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleChoice {
    /// Its id.
    pub id: String,
    /// The version installed.
    pub version: String,
    /// What it needs.
    pub situation: Situation,
    /// The version that would replace it.
    pub offer: Option<String>,
    /// The module's own words about why, when it has some.
    pub why: Option<String>,
}

/// Where setup stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostUpdateState {
    /// Setup waits for an administrator.
    pub pending: bool,
    /// The version updated from.
    pub from: String,
    /// The modules that still need a choice.
    pub choices: Vec<ModuleChoice>,
}

/// What the module host does for the command. All of it runs with the server stopped.
pub trait PostUpdateHost {
    /// The version of this server.
    fn version(&self) -> String;
    /// A server is running on this data folder.
    fn server_running(&self) -> bool;
    /// Where setup stands now.
    fn state(&mut self) -> Result<PostUpdateState, String>;
    /// Installs the version made for this server, from the catalogue (goes online).
    fn update_module(&mut self, id: &str) -> Result<(), String>;
    /// Removes a module, keeping its settings and saved data. Returns what was kept waiting for it.
    fn remove_module(&mut self, id: &str) -> Result<Vec<String>, String>;
    /// Ends setup. Returns the modules still needing a choice, which stop it.
    fn finish(&mut self) -> Result<Vec<String>, String>;
}

/// The command's usage.
pub const USAGE: &str =
    "wittymediaserver setup --post-update: post-update setup in a terminal, for an admin who can't reach the
web page. After the server updates to a new minor version, nobody can use it until every module made for the older
version is updated or removed. This does the same, with the server stopped, on the machine that runs it.

  wittymediaserver setup --post-update [--data <dir>]
                            says whether setup waits, and lists every module that needs a choice
    --update <module>       installs the version made for this server, from the catalogue (goes online)
    --remove <module>       removes it; its settings and saved data are kept for a later install
    --remove-all            removes every module that needs a choice, keeping their data
    --finish                finishes setup once no module needs a choice, so everyone can use the server

--update and --remove can be given more than once. They run in the order given, then --finish.";

/// What `setup` was asked.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SetupArgs {
    /// `--post-update` was given.
    pub post_update: bool,
    /// `--remove-all`.
    pub remove_all: bool,
    /// `--finish`.
    pub finish: bool,
    /// `--update` ids, in order.
    pub updates: Vec<String>,
    /// `--remove` ids, in order.
    pub removes: Vec<String>,
    /// `--help`.
    pub help: bool,
}

/// Reads the command's flags. Flags it doesn't know (such as `--data`) are left for the program's own options.
pub fn parse_setup(args: &[String]) -> Result<(SetupArgs, Vec<String>), String> {
    let mut a = SetupArgs::default();
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        let name = arg.trim_start_matches('-');
        match name {
            "help" | "h" => a.help = true,
            "post-update" => a.post_update = true,
            "remove-all" => a.remove_all = true,
            "finish" => a.finish = true,
            _ if name.starts_with("update") || name.starts_with("remove") => {
                let (kind, inline) = match name.split_once('=') {
                    Some((k, v)) => (k, Some(v.to_owned())),
                    None => (name, None),
                };
                let value = match inline {
                    Some(v) if !v.is_empty() => Some(v),
                    Some(_) => None,
                    None => args.get(i + 1).filter(|n| !n.starts_with('-')).inspect(|_| i += 1).cloned(),
                };
                match (kind, value) {
                    ("update", Some(v)) => a.updates.push(v),
                    ("remove", Some(v)) => a.removes.push(v),
                    _ => return Err("usage: wittymediaserver setup --post-update [--data <dir>] [--update <module>] [--remove <module>] [--remove-all] [--finish]".into()),
                }
            }
            _ => {
                rest.push(arg.clone());
                if !arg.contains('=') && args.get(i + 1).is_some_and(|n| !n.starts_with('-')) {
                    i += 1;
                    rest.push(args[i].clone());
                }
            }
        }
        i += 1;
    }
    Ok((a, rest))
}

fn plural<'a>(n: usize, one: &'a str, other: &'a str) -> &'a str {
    if n == 1 { one } else { other }
}

fn print_choices(out: &mut dyn Write, list: &[ModuleChoice]) {
    for c in list {
        let what = match (c.situation, &c.offer) {
            (Situation::NeedsUpdate, offer) => {
                format!("{} is ready for this version: --update {}", offer.clone().unwrap_or_default(), c.id)
            }
            (Situation::Withdrawn, Some(offer)) => {
                format!("withdrawn by its publisher for a security problem; {offer} replaces it: --update {}", c.id)
            }
            (Situation::Withdrawn, None) => "withdrawn by its publisher for a security problem".to_owned(),
            (Situation::Offline, _) => "can't check for updates right now".to_owned(),
            (Situation::Refused, _) => c.why.clone().unwrap_or_default(),
            (Situation::NotReady, _) => "no version for this server yet".to_owned(),
        };
        let _ = writeln!(out, "  {:<28} {:<10} {}", c.id, c.version, what);
    }
}

/// `wittymediaserver setup ...`: returns the exit code. The host does the work on the data folder.
pub fn setup_command(args: &[String], host: &mut dyn PostUpdateHost, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let (a, _rest) = match parse_setup(args) {
        Ok(x) => x,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return 2;
        }
    };
    if a.help {
        let _ = writeln!(out, "{USAGE}");
        return 0;
    }
    if !a.post_update {
        let _ = writeln!(
            err,
            "First-time setup happens in a web browser. For setup after an update: wittymediaserver setup --post-update (--help says more)."
        );
        return 2;
    }
    if host.server_running() {
        let _ = writeln!(
            err,
            "A server is running on this folder. Finish setup in a web browser at /setup/update, or stop the server first."
        );
        return 1;
    }
    let version = host.version();
    let state = match host.state() {
        Ok(s) => s,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return 1;
        }
    };
    let PostUpdateState { pending, from, choices } = state;
    let mut list = choices;
    if pending {
        let _ = writeln!(
            out,
            "This server was updated from {from} to {version}. Nobody can use it until setup is finished."
        );
    } else {
        let _ = writeln!(out, "Nothing waits: this server ({version}) isn't waiting for setup after an update.");
        if !list.is_empty() {
            let _ =
                writeln!(out, "These modules need a choice all the same. They are turned off; nobody else is stopped:");
            print_choices(out, &list);
        }
        if a.updates.is_empty() && a.removes.is_empty() && !a.remove_all {
            return 0;
        }
    }
    let mut removes = a.removes.clone();
    if a.remove_all {
        removes.extend(list.iter().map(|c| c.id.clone()));
    }
    let mut failed = false;
    for id in &a.updates {
        let _ = writeln!(out, "Updating {id} ...");
        match host.update_module(id) {
            Ok(()) => {
                let _ = writeln!(out, "  Done.");
            }
            Err(e) => {
                let _ = writeln!(err, "  That didn't work: {e}");
                failed = true;
            }
        }
    }
    for id in &removes {
        match host.remove_module(id) {
            Ok(kept) => {
                let _ = writeln!(
                    out,
                    "Removed {id}. Its settings and saved data are kept; installing it again picks them up."
                );
                if !kept.is_empty() {
                    let _ = writeln!(out, "  Kept, waiting for it to be installed again: {}", kept.join(", "));
                }
            }
            Err(e) => {
                let _ = writeln!(err, "Couldn't remove {id}: {e}");
                failed = true;
            }
        }
    }
    if pending || !a.updates.is_empty() || !removes.is_empty() {
        match host.state() {
            Ok(s) => list = s.choices,
            Err(e) => {
                let _ = writeln!(err, "{e}");
                return 1;
            }
        }
    }
    if list.is_empty() {
        let _ = writeln!(out, "All your modules are ready for this version.");
    } else {
        let n = list.len();
        let _ = writeln!(out, "{n} {} still {} a choice:", plural(n, "module", "modules"), plural(n, "needs", "need"));
        print_choices(out, &list);
    }
    if !a.finish || !pending {
        if pending && list.is_empty() {
            let _ = writeln!(out, "Run it again with --finish to let everyone use the server.");
        }
        return i32::from(failed);
    }
    match host.finish() {
        Err(e) => {
            let _ = writeln!(err, "Setup couldn't be finished: {e}");
            1
        }
        Ok(left) if !left.is_empty() => {
            let _ = writeln!(err, "Setup isn't finished: update or remove the modules above first.");
            1
        }
        Ok(_) => {
            let _ = writeln!(out, "Setup is finished. Everyone can use the server once it starts.");
            i32::from(failed)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        running: bool,
        pending: bool,
        modules: Vec<ModuleChoice>,
        calls: Vec<String>,
    }

    impl PostUpdateHost for Fake {
        fn version(&self) -> String {
            "0.10.0".into()
        }
        fn server_running(&self) -> bool {
            self.running
        }
        fn state(&mut self) -> Result<PostUpdateState, String> {
            Ok(PostUpdateState { pending: self.pending, from: "0.9.4".into(), choices: self.modules.clone() })
        }
        fn update_module(&mut self, id: &str) -> Result<(), String> {
            self.calls.push(format!("update {id}"));
            self.modules.retain(|m| m.id != id);
            Ok(())
        }
        fn remove_module(&mut self, id: &str) -> Result<Vec<String>, String> {
            self.calls.push(format!("remove {id}"));
            self.modules.retain(|m| m.id != id);
            Ok(vec![])
        }
        fn finish(&mut self) -> Result<Vec<String>, String> {
            self.calls.push("finish".into());
            self.pending = false;
            Ok(self.modules.iter().map(|m| m.id.clone()).collect())
        }
    }

    fn module(id: &str, situation: Situation) -> ModuleChoice {
        ModuleChoice { id: id.into(), version: "0.7.1".into(), situation, offer: Some("0.8.0".into()), why: None }
    }

    fn run(host: &mut Fake, args: &[&str]) -> (i32, String, String) {
        let args: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = setup_command(&args, host, &mut out, &mut err);
        (code, String::from_utf8_lossy(&out).into_owned(), String::from_utf8_lossy(&err).into_owned())
    }

    #[test]
    fn options_run_in_the_order_given_then_finish() {
        let mut host = Fake {
            running: false,
            pending: true,
            modules: vec![module("a", Situation::NeedsUpdate), module("b", Situation::NotReady)],
            calls: vec![],
        };
        let (code, out, _) = run(&mut host, &["--post-update", "--update", "a", "--remove", "b", "--finish"]);
        assert_eq!(code, 0, "{out}");
        assert_eq!(host.calls, ["update a", "remove b", "finish"]);
        assert!(out.contains("Setup is finished"));
    }

    #[test]
    fn remove_all_removes_every_module_that_needs_a_choice() {
        let mut host = Fake {
            running: false,
            pending: true,
            modules: vec![module("a", Situation::NeedsUpdate), module("b", Situation::Offline)],
            calls: vec![],
        };
        let (code, out, _) = run(&mut host, &["--post-update", "--remove-all"]);
        assert_eq!(code, 0);
        assert_eq!(host.calls, ["remove a", "remove b"]);
        assert!(out.contains("Run it again with --finish"));
    }

    #[test]
    fn a_running_server_or_a_missing_flag_stops_it() {
        let mut host = Fake { running: true, pending: true, modules: vec![], calls: vec![] };
        let (code, _, err) = run(&mut host, &["--post-update"]);
        assert_eq!(code, 1);
        assert!(err.contains("A server is running"));
        let (code, _, err) = run(&mut host, &[]);
        assert_eq!(code, 2);
        assert!(err.contains("web browser"));
        let (code, _, _) = run(&mut host, &["--post-update", "--update"]);
        assert_eq!(code, 2);
    }

    #[test]
    fn finishing_with_modules_left_fails_and_a_calm_server_only_lists() {
        let mut host =
            Fake { running: false, pending: true, modules: vec![module("a", Situation::NotReady)], calls: vec![] };
        let (code, out, err) = run(&mut host, &["--post-update", "--finish"]);
        assert_eq!(code, 1);
        assert!(out.contains("1 module still needs a choice") && err.contains("isn't finished"));
        let mut calm =
            Fake { running: false, pending: false, modules: vec![module("a", Situation::NotReady)], calls: vec![] };
        let (code, out, _) = run(&mut calm, &["--post-update"]);
        assert_eq!(code, 0);
        assert!(
            out.contains("Nothing waits") && out.contains("no version for this server yet") && calm.calls.is_empty()
        );
    }

    #[test]
    fn a_new_minor_waits_and_a_patch_does_not() {
        assert!(needs_post_update(Some("0.9.4-alpha"), "0.10.0-alpha"));
        assert!(!needs_post_update(Some("0.10.0"), "0.10.3"));
        assert!(!needs_post_update(Some("0.10.3"), "0.9.4"));
        assert!(!needs_post_update(None, "0.10.0"));
        assert!(!needs_post_update(Some("0.9.0"), "dev"));
    }

    #[test]
    fn flags_are_read_with_equals_and_unknown_ones_are_passed_on() {
        let args: Vec<String> =
            ["--post-update", "--update=a", "--data", "/x", "--remove", "b"].iter().map(|s| (*s).to_owned()).collect();
        let (a, rest) = parse_setup(&args).expect("args");
        assert_eq!(
            (a.updates, a.removes, rest),
            (vec!["a".to_owned()], vec!["b".to_owned()], vec!["--data".to_owned(), "/x".to_owned()])
        );
    }
}
