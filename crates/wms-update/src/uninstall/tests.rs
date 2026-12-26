// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Plans are made on a temp tree under a fake system, so nothing real is ever removed.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use super::*;
use crate::layout::MARKER;

/// A system that answers from a table, and keeps a list of what it was asked to do.
#[derive(Default)]
struct Fake {
    /// "program arg arg" that succeeds, with its output.
    answers: Mutex<HashMap<String, String>>,
    calls: Mutex<Vec<String>>,
    keys: Mutex<HashSet<String>>,
    values: Mutex<HashMap<String, String>>,
}

impl Fake {
    fn answer(&self, line: &str, out: &str) {
        self.answers.lock().expect("lock").insert(line.to_owned(), out.to_owned());
    }
    fn calls(&self) -> Vec<String> {
        self.calls.lock().expect("lock").clone()
    }
}

impl System for Fake {
    fn run(&self, name: &str, args: &[&str]) -> Result<String, String> {
        let line = std::iter::once(name).chain(args.iter().copied()).collect::<Vec<_>>().join(" ");
        self.calls.lock().expect("lock").push(line.clone());
        let found = self.answers.lock().expect("lock").get(&line).cloned();
        if let Some(out) = found {
            return Ok(out);
        }
        // Questions about the machine fail unless answered; commands that change it work.
        let probes = ["dpkg-query", "rpm -q", "pkg info", "id ", "dnf --version", "sysrc -qn", "pkgutil --pkgs"];
        if probes.iter().any(|p| line.starts_with(p)) || line.contains(" qc ") || line.contains("firewall show") {
            return Err("exit status 1".to_owned());
        }
        Ok(String::new())
    }
    fn stop_programs_in(&self, dir: &Path) {
        self.calls.lock().expect("lock").push(format!("stop {}", dir.display()));
    }
    fn reg_key_exists(&self, hive: &str, key: &str) -> bool {
        self.keys.lock().expect("lock").contains(&format!("{hive}\\{key}"))
    }
    fn reg_value(&self, hive: &str, key: &str, name: &str) -> Option<String> {
        self.values.lock().expect("lock").get(&format!("{hive}\\{key}\\{name}")).cloned()
    }
    fn reg_delete_key(&self, hive: &str, key: &str) -> Result<(), String> {
        self.keys.lock().expect("lock").remove(&format!("{hive}\\{key}"));
        Ok(())
    }
    fn reg_delete_value(&self, hive: &str, key: &str, name: &str) -> Result<(), String> {
        self.values.lock().expect("lock").remove(&format!("{hive}\\{key}\\{name}"));
        Ok(())
    }
}

fn put(path: &Path, body: &str) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("folder");
    std::fs::write(path, body).expect("write");
}

struct Machine {
    root: tempfile::TempDir,
    sys: Arc<Fake>,
    vars: HashMap<String, String>,
}

impl Machine {
    fn new() -> Machine {
        Machine { root: tempfile::tempdir().expect("folder"), sys: Arc::new(Fake::default()), vars: HashMap::new() }
    }
    fn path(&self, rel: &str) -> PathBuf {
        self.root.path().join(rel)
    }
    fn env(&self, os: Os, admin: bool) -> Env {
        let vars = self.vars.clone();
        let sys: Arc<dyn System> = self.sys.clone();
        Env {
            os,
            getenv: Box::new(move |n| vars.get(n).cloned()),
            home: self.path("home/me"),
            is_admin: admin,
            prefix: self.root.path().join("fs"),
            self_root: None,
            sys,
            libraries: Box::new(|_| Ok(DataFacts::default())),
        }
    }
    fn fs(&self, rel: &str) -> PathBuf {
        self.root.path().join("fs").join(rel.trim_start_matches('/'))
    }
}

fn names(items: &[&Item]) -> Vec<String> {
    items.iter().map(|i| i.name.clone()).collect()
}

fn full(o: bool) -> Options {
    Options { remove_data: o, remove_recordings: o, remove_backups: o }
}

/// An install.sh copy with a service, shortcuts and data, as on Linux.
fn linux_install(m: &Machine) {
    put(&m.fs("/opt/wittymediaserver").join(MARKER), "{}");
    put(&m.fs("/opt/wittymediaserver/bin/wittymediaserver"), "x");
    put(
        &m.fs("/etc/systemd/system/wittymediaserver.service"),
        "[Service]\nExecStart=/opt/wittymediaserver/bin/wittymediaserver --data /var/lib/wittymediaserver\n",
    );
    put(&m.fs("/usr/local/bin/wittymediaserver"), "link");
    put(&m.fs("/var/lib/wittymediaserver/server.db"), "db");
    put(&m.fs("/var/lib/wittymediaserver/config.toml"), "");
    put(&m.fs("/var/lib/wittymediaserver/logs/a.log"), "l");
    put(&m.fs("/var/lib/wittymediaserver/recordings/show.ts"), "rec");
    put(&m.fs("/var/lib/wittymediaserver/backups/b1.zip"), "bak");
    put(&m.fs("/var/lib/wittymediaserver/notes.txt"), "mine");
    put(&m.path("home/me/.local/share/wittymediaserver/server.db"), "db");
    put(&m.path("home/me/.config/autostart/wittymediaserver.desktop"), "x");
}

#[test]
fn linux_full_clean_leaves_only_what_is_not_ours() {
    let m = Machine::new();
    linux_install(&m);
    let env = m.env(Os::Linux, true);
    let plan = make_plan(&env);
    assert!(
        plan.has(Group::Program) && plan.has(Group::Data) && plan.has(Group::Recordings) && plan.has(Group::Backups)
    );
    let out = plan.execute(full(true));
    assert!(out.ok(), "{}", out.report());
    assert!(!m.fs("/opt/wittymediaserver").exists());
    assert!(!m.fs("/etc/systemd/system/wittymediaserver.service").exists());
    assert!(
        !m.fs("/var/lib/wittymediaserver/server.db").exists() && !m.fs("/var/lib/wittymediaserver/recordings").exists()
    );
    assert!(
        !m.path("home/me/.local/share/wittymediaserver").exists()
            && !m.path("home/me/.config/autostart/wittymediaserver.desktop").exists()
    );
    // What someone put in the folder isn't ours, so the folder stays, and the report says so.
    assert!(m.fs("/var/lib/wittymediaserver/notes.txt").exists());
    assert!(out.kept.iter().any(|k| k.name.ends_with("notes.txt") && k.reason.contains("wasn't made")));
    assert!(m.sys.calls().iter().any(|c| c == "systemctl disable --now wittymediaserver.service"));
}

#[test]
fn keeping_data_removes_only_the_program() {
    let m = Machine::new();
    linux_install(&m);
    let plan = make_plan(&m.env(Os::Linux, true));
    let out = plan.execute(full(false));
    assert!(out.ok(), "{}", out.report());
    assert!(!m.fs("/opt/wittymediaserver").exists());
    for kept in ["server.db", "config.toml", "logs/a.log", "recordings/show.ts", "backups/b1.zip"] {
        assert!(m.fs("/var/lib/wittymediaserver").join(kept).exists(), "{kept}");
    }
    assert!(out.kept.iter().any(|k| k.reason == "you chose to keep it"));
}

#[test]
fn what_the_server_writes_as_it_stops_goes_too_and_libraries_of_modules_stay() {
    let data = "/var/lib/wittymediaserver";
    let full_plan = |with_library: bool| {
        let m = Machine::new();
        put(&m.fs(data).join("server.db"), "db");
        put(&m.fs(data).join("module-cache/a/b"), "x");
        if with_library {
            put(&m.fs(data).join("library-storage/a1/A Made-Up Game.rom"), "game");
        }
        let plan = make_plan(&m.env(Os::Linux, true));
        put(&m.fs(data).join("statistics.json"), "{}");
        let out = plan.execute(full(true));
        assert!(out.ok(), "{}", out.report());
        m
    };
    assert!(!full_plan(false).fs(data).exists());
    let m = full_plan(true);
    let left: Vec<_> =
        std::fs::read_dir(m.fs(data)).expect("the data folder").flatten().map(|e| e.file_name()).collect();
    assert_eq!(left, ["library-storage"]);
    assert!(m.fs(data).join("library-storage/a1/A Made-Up Game.rom").exists());
}

#[test]
fn recordings_and_backups_each_have_their_own_question() {
    let m = Machine::new();
    linux_install(&m);
    let only = |o: Options| {
        let m2 = Machine::new();
        linux_install(&m2);
        make_plan(&m2.env(Os::Linux, true)).execute(o);
        m2
    };
    let a = only(Options { remove_data: true, remove_recordings: false, remove_backups: true });
    assert!(
        a.fs("/var/lib/wittymediaserver/recordings/show.ts").exists()
            && !a.fs("/var/lib/wittymediaserver/backups").exists()
    );
    let b = only(Options { remove_data: true, remove_recordings: true, remove_backups: false });
    assert!(
        !b.fs("/var/lib/wittymediaserver/recordings").exists()
            && b.fs("/var/lib/wittymediaserver/backups/b1.zip").exists()
    );
    let plan = make_plan(&m.env(Os::Linux, true));
    assert!(!plan.select(Options::default()).iter().any(|i| i.group != Group::Program));
    assert!(
        names(&plan.select(Options { remove_recordings: true, ..Options::default() }))
            .iter()
            .any(|n| n.ends_with("recordings"))
    );
}

#[test]
fn a_library_folder_is_never_touched() {
    let m = Machine::new();
    linux_install(&m);
    put(&m.fs("/var/lib/wittymediaserver/movies/film.mkv"), "film");
    let library = m.fs("/var/lib/wittymediaserver/movies");
    let mut env = m.env(Os::Linux, true);
    let l = library.to_string_lossy().into_owned();
    env.libraries = Box::new(move |_| Ok(DataFacts { libraries: vec![l.clone()], chosen: vec![] }));
    let out = make_plan(&env).execute(full(true));
    assert!(m.fs("/var/lib/wittymediaserver/movies/film.mkv").exists());
    assert!(out.kept.iter().any(|k| k.reason.contains("your library")));
}

#[test]
fn a_folder_with_the_right_name_is_not_enough_and_a_chosen_folder_is_reported() {
    let m = Machine::new();
    // Named something else, with no database: not taken for a data folder.
    put(&m.path("elsewhere/server.txt"), "x");
    let mut m2 = Machine::new();
    put(&m2.path("custom/server.db"), "db");
    put(
        &m2.path("custom/config.toml"),
        &format!("log-dir = \"{}\"\n", m2.path("elsewhere-logs").to_string_lossy().replace('\\', "/")),
    );
    std::fs::create_dir_all(m2.path("elsewhere-logs")).expect("dir");
    m2.vars.insert("WITTY_DATA_DIR".into(), m2.path("custom").to_string_lossy().into_owned());
    let plan = make_plan(&m2.env(Os::Linux, false));
    assert!(names(&plan.select(full(true))).iter().any(|n| n.ends_with("server.db")));
    assert!(plan.kept.iter().any(|k| k.name.ends_with("elsewhere-logs") && k.reason.contains("log folder")));
    assert!(make_plan(&m.env(Os::Linux, false)).items.is_empty());
}

#[test]
fn a_dry_run_changes_nothing_and_a_report_file_is_written() {
    let m = Machine::new();
    linux_install(&m);
    let env = m.env(Os::Linux, true);
    let report = m.path("report/result.txt");
    std::fs::create_dir_all(report.parent().expect("parent")).expect("dir");
    let args =
        parse_args(&["--dry-run".into(), "--report".into(), report.to_string_lossy().into_owned()]).expect("args");
    let mut out = Vec::new();
    assert_eq!(cli::run_with(&env, args, &mut std::io::empty(), &mut out), 0);
    let text = String::from_utf8_lossy(&out).into_owned();
    assert!(text.contains("Nothing was changed") && text.contains("With --remove-data it would also remove"), "{text}");
    assert!(m.fs("/opt/wittymediaserver").exists() && m.fs("/var/lib/wittymediaserver/server.db").exists());

    let args =
        parse_args(&["--yes".into(), "--remove-data".into(), "--report".into(), report.to_string_lossy().into_owned()])
            .expect("args");
    let mut out = Vec::new();
    assert_eq!(cli::run_with(&env, args, &mut std::io::empty(), &mut out), 0, "{}", String::from_utf8_lossy(&out));
    let written = std::fs::read_to_string(&report).expect("report");
    assert!(written.contains("Removed:") && written.contains("wittymediaserver.service"), "{written}");
    assert!(!m.fs("/opt/wittymediaserver").exists());
}

#[test]
fn the_command_line_asks_in_plain_words_and_json_works() {
    let m = Machine::new();
    linux_install(&m);
    let env = m.env(Os::Linux, true);
    // "n" to data, "n" to recordings, "n" to backups, then "n" to go ahead: nothing changes.
    let mut out = Vec::new();
    let code = cli::run_with(&env, Args::default(), &mut "n\nn\nn\nn\n".as_bytes(), &mut out);
    let text = String::from_utf8_lossy(&out).into_owned();
    assert_eq!(code, 1, "{text}");
    for words in
        ["Delete these too?", "Delete your recordings too?", "Delete your backups too?", "Go ahead?", "never touched"]
    {
        assert!(text.contains(words), "{words}: {text}");
    }
    assert!(m.fs("/opt/wittymediaserver").exists());
    let mut json = Vec::new();
    let a = parse_args(&["--dry-run".into(), "--json".into()]).expect("args");
    assert_eq!(cli::run_with(&env, a, &mut std::io::empty(), &mut json), 0);
    let v: serde_json::Value = serde_json::from_slice(&json).expect("json");
    assert!(v["items"].as_array().is_some_and(|a| !a.is_empty()));
}

#[test]
fn needing_an_administrator_is_said_up_front() {
    let m = Machine::new();
    linux_install(&m);
    let env = m.env(Os::Linux, false);
    let plan = make_plan(&env);
    assert!(plan.needs_admin(Options::default()));
    let mut out = Vec::new();
    let a = parse_args(&["--yes".into()]).expect("args");
    assert_eq!(cli::run_with(&env, a, &mut std::io::empty(), &mut out), 1);
    assert!(String::from_utf8_lossy(&out).contains("needs root"));
    assert!(m.fs("/opt/wittymediaserver").exists());
}

#[test]
fn arguments_are_read_in_every_spelling_and_odd_ones_refused() {
    let a = |v: &[&str]| parse_args(&v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
    for yes in ["--yes", "-y", "-s", "silent", "quiet", "q", "/Yes"] {
        assert!(a(&[yes]).expect("yes").yes, "{yes}");
    }
    assert!(a(&["--remove-data", "--remove-recordings", "--remove-backups"]).expect("all").options == full(true));
    assert!(a(&["/RemoveData"]).expect("slash").options.remove_data);
    assert!(a(&["--remove-data", "--keep-data"]).is_err());
    assert!(a(&["--nonsense"]).is_err());
    assert!(a(&["--report"]).is_err());
    assert!(a(&["--unattended"]).expect("unattended").yes);
    let worker = a(&["--program-folder", "/p", "--report", "/r", "--remove-data"]).expect("worker");
    assert_eq!(worker.flags(), ["--worker", "--yes", "--remove-data", "--program-folder", "/p", "--report", "/r"]);
    assert_eq!(a(&[]).expect("none").flags()[2], "--keep-data");
}

#[test]
fn a_deb_package_is_removed_by_its_manager_and_purged_with_data() {
    let m = Machine::new();
    m.sys.answer("dpkg-query -W -f=${Status} wittymediaserver", "install ok installed");
    m.sys.answer("id wms", "uid=1(wms)");
    put(&m.fs("/var/lib/wittymediaserver/server.db"), "db");
    let env = m.env(Os::Linux, true);
    let plan = make_plan(&env);
    assert!(
        plan.items.iter().any(|i| i.kind == "package (deb)")
            && plan.items.iter().any(|i| i.kind == "package settings (deb)")
    );
    // A package owns the service's account, so none is listed for removal.
    assert!(!plan.items.iter().any(|i| i.kind == "service account"));
    plan.execute(full(true));
    let calls = m.sys.calls();
    assert!(
        calls.contains(&"apt-get remove -y wittymediaserver".to_owned())
            && calls.contains(&"apt-get purge -y wittymediaserver".to_owned()),
        "{calls:?}"
    );
}

#[test]
fn freebsd_removes_its_rc_script_settings_and_package() {
    let m = Machine::new();
    m.sys.answer("pkg info -e wittymediaserver", "");
    m.sys.answer("sysrc -qn wittymediaserver_enable", "YES");
    m.sys.answer("sysrc -qn wittymediaserver_data", "/var/db/wms");
    put(&m.fs("/usr/local/etc/rc.d/wittymediaserver"), ": ${wittymediaserver_data:=/var/db/wittymediaserver}\n");
    put(&m.fs("/var/db/wittymediaserver/server.db"), "db");
    put(&m.fs("/var/db/wms/server.db"), "db");
    let plan = make_plan(&m.env(Os::FreeBsd, true));
    let kinds: Vec<_> = plan.items.iter().map(|i| i.kind.clone()).collect();
    assert!(
        kinds.contains(&"package (pkg)".to_owned()) && kinds.iter().any(|k| k == "service setting in rc.conf"),
        "{kinds:?}"
    );
    plan.execute(full(true));
    let calls = m.sys.calls();
    assert!(
        calls.contains(&"service wittymediaserver onestop".to_owned())
            && calls.contains(&"sysrc -x wittymediaserver_enable".to_owned()),
        "{calls:?}"
    );
    assert!(!m.fs("/var/db/wms/server.db").exists() && !m.fs("/var/db/wittymediaserver/server.db").exists());
}

#[test]
fn a_mac_full_clean_leaves_nothing() {
    let m = Machine::new();
    put(&m.fs("/Applications/WittyMediaServer.app/Contents/Info.plist"), "x");
    put(&m.fs("/Applications/Uninstall WittyMediaServer.app/Contents/x"), "x");
    put(
        &m.fs("/Library/LaunchDaemons/com.wittywilla.wittymediaserver.plist"),
        "<key>WITTY_DATA_DIR</key><string>/Volumes/x &amp; y</string>",
    );
    put(&m.fs("/usr/local/bin/wittymediaserver"), "x");
    put(&m.fs("/Library/Application Support/WittyMediaServer/server.db"), "db");
    put(&m.path("home/me/Library/Application Support/WittyMediaServer/server.db"), "db");
    put(&m.path("home/me/Library/Caches/com.wittywilla.wittymediaserver/c"), "x");
    put(&m.path("home/me/Library/LaunchAgents/com.wittywilla.wittymediaserver.tray.plist"), "x");
    m.sys.answer("pkgutil --pkgs=com.wittywilla.wittymediaserver.*", "com.wittywilla.wittymediaserver.app\n");
    let plan = make_plan(&m.env(Os::Mac, true));
    let out = plan.execute(full(true));
    assert!(out.ok(), "{}", out.report());
    assert!(
        !m.fs("/Applications/WittyMediaServer.app").exists()
            && !m.fs("/Library/Application Support/WittyMediaServer").exists()
    );
    assert!(
        !m.path("home/me/Library/Application Support/WittyMediaServer").exists()
            && !m.path("home/me/Library/Caches").join("com.wittywilla.wittymediaserver").exists()
    );
    assert!(!m.path("home/me/Library/LaunchAgents/com.wittywilla.wittymediaserver.tray.plist").exists());
    let calls = m.sys.calls();
    assert!(
        calls.iter().any(|c| c.starts_with("launchctl bootout system"))
            && calls.contains(&"pkgutil --forget com.wittywilla.wittymediaserver.app".to_owned()),
        "{calls:?}"
    );
}

#[test]
fn windows_full_clean_leaves_nothing() {
    let mut m = Machine::new();
    let (pf, pd, la) = (m.path("ProgramFiles"), m.path("ProgramData"), m.path("Local"));
    for (k, v) in [("ProgramFiles", &pf), ("ProgramData", &pd), ("LOCALAPPDATA", &la)] {
        m.vars.insert(k.into(), v.to_string_lossy().into_owned());
    }
    m.vars.insert("SystemRoot".into(), m.path("Windows").to_string_lossy().into_owned());
    m.vars.insert("APPDATA".into(), m.path("Roaming").to_string_lossy().into_owned());
    m.vars.insert("USERPROFILE".into(), m.path("Users/me").to_string_lossy().into_owned());
    put(&pf.join("WittyMediaServer").join(MARKER), "{}");
    put(&pf.join("WittyMediaServer/bin/wittymediaserver.exe"), "x");
    put(&pd.join("WittyMediaServer/server.db"), "db");
    put(&la.join("WittyMediaServer/server.db"), "db");
    let start = ["Microsoft", "Windows", "Start Menu", "Programs"]
        .iter()
        .fold(m.path("Roaming"), |p, n| p.join(n))
        .join("WittyMediaServer.lnk");
    put(&start, "lnk");
    let key = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\WittyMediaServer";
    m.sys.keys.lock().expect("lock").insert(format!("HKCU\\{key}"));
    m.sys.keys.lock().expect("lock").insert(r"HKCU\Software\WittyWilla\WittyMediaServer".to_owned());
    m.sys.values.lock().expect("lock").insert(format!("HKLM\\{key}\\ProductCode"), "{ABC}".to_owned());
    m.sys
        .values
        .lock()
        .expect("lock")
        .insert(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run\WittyMediaServer".to_owned(), "x".to_owned());
    let sc = m.path("Windows").join("System32").join("sc.exe").to_string_lossy().into_owned();
    m.sys.answer(&format!("{sc} qc WittyMediaServer"), "BINARY_PATH_NAME : x.exe --data \"zzz\"");
    let plan = make_plan(&m.env(Os::Windows, true));
    let kinds: HashSet<_> = plan.items.iter().map(|i| i.kind.as_str()).collect();
    for kind in [
        "service",
        "Windows Installer product",
        "Installed apps entry",
        "start at sign-in",
        "shortcut",
        "installer's choices",
    ] {
        assert!(kinds.contains(kind), "{kind}: {kinds:?}");
    }
    assert!(plan.items.iter().any(|i| i.name == "{ABC}" && i.admin));
    let out = plan.execute(full(true));
    assert!(out.ok(), "{}", out.report());
    assert!(
        !pf.join("WittyMediaServer").exists()
            && !pd.join("WittyMediaServer").exists()
            && !la.join("WittyMediaServer").exists()
            && !start.exists()
    );
    assert!(
        !m.sys.reg_key_exists("HKCU", key)
            && m.sys.reg_value("HKCU", r"Software\Microsoft\Windows\CurrentVersion\Run", "WittyMediaServer").is_none()
    );
    let calls = m.sys.calls();
    assert!(
        calls.iter().any(|c| c.contains("msiexec.exe /x {ABC} /qn /norestart"))
            && calls.iter().any(|c| c.ends_with("sc.exe delete WittyMediaServer")),
        "{calls:?}"
    );
}

#[cfg(unix)]
#[test]
fn another_persons_link_is_not_followed_as_an_administrator() {
    let m = Machine::new();
    put(&m.path("elsewhere/server.db"), "must stay");
    let other = m.fs("/home/other");
    std::fs::create_dir_all(other.join(".local/share")).expect("dirs");
    std::fs::create_dir_all(other.join(".config")).expect("dirs");
    std::os::unix::fs::symlink(m.path("elsewhere"), other.join(".local/share/wittymediaserver")).expect("link");
    let plan = make_plan(&m.env(Os::Linux, true));
    let out = plan.execute(full(true));
    assert!(m.path("elsewhere/server.db").exists(), "{}", out.report());
    assert!(out.kept.iter().any(|k| k.reason.contains("leads out")));
}

/// The folder someone moved the data to is found through the file Settings wrote, on every system.
#[test]
fn a_folder_the_data_was_moved_to_is_found_and_someone_elses_is_not_followed() {
    for (os, settings) in [
        (Os::Linux, "home/me/.config/wittymediaserver"),
        (Os::Mac, "home/me/Library/Application Support/WittyMediaServer"),
        (Os::Windows, "Roaming/WittyMediaServer"),
    ] {
        let mut m = Machine::new();
        m.vars.insert("APPDATA".into(), m.path("Roaming").to_string_lossy().into_owned());
        let point = |file: PathBuf, folder: &Path| put(&file, &format!("data-dir = '{}'\n", folder.display()));
        let (moved, theirs) = (m.path("drive/films-server"), m.path("drive/theirs"));
        for folder in [&moved, &theirs] {
            put(&folder.join("server.db"), "db");
            put(&folder.join("run/last-run.json"), "{}");
            put(&folder.join("instance.lock"), "");
        }
        put(&moved.join("notes.txt"), "mine");
        point(m.path(settings).join("data-location.toml"), &moved);
        point(m.fs("/home/other/.config/wittymediaserver/data-location.toml"), &theirs);
        point(m.fs("/Users/other/Library/Application Support/WittyMediaServer/data-location.toml"), &theirs);
        let out = make_plan(&m.env(os, true)).execute(full(true));
        assert!(out.ok(), "{}", out.report());
        let left: Vec<_> = std::fs::read_dir(&moved).expect("kept").flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, ["notes.txt"], "{os:?}");
        assert!(!m.path(settings).exists(), "{os:?}");
        assert!(theirs.join("server.db").exists(), "{os:?}");
    }
}

#[test]
fn nothing_found_says_so() {
    let m = Machine::new();
    let mut out = Vec::new();
    assert_eq!(cli::run_with(&m.env(Os::Linux, false), Args::default(), &mut std::io::empty(), &mut out), 0);
    assert!(String::from_utf8_lossy(&out).contains("Nothing of WittyMediaServer was found"));
}

#[test]
fn sizes_are_in_words() {
    assert_eq!(
        (size(10), size(2048), size(5 << 20), size(3 << 30)),
        ("10 bytes".into(), "2 KB".into(), "5 MB".into(), "3.0 GB".into())
    );
}
