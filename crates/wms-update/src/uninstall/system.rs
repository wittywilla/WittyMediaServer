// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! This machine, as the running program sees it.

use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::{Duration, Instant},
};

use super::{DataFacts, Env, Note, Os, System};
use crate::layout::{Kind, Package};

/// Starts a program without a window flashing on Windows.
pub(crate) fn command(name: &str, args: &[&str]) -> Command {
    let mut cmd = Command::new(name);
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

fn run_program(name: &str, args: &[&str]) -> Result<String, String> {
    let out = command(name, args).output().map_err(|e| format!("{name} couldn't start: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        return Ok(text);
    }
    let said = String::from_utf8_lossy(&out.stderr);
    let said: String = said.trim().chars().take(300).collect();
    let code = out.status.code().map_or_else(|| "it was stopped".to_owned(), |c| format!("exit status {c}"));
    Err(if said.is_empty() { code } else { format!("{code}: {said}") })
}

/// The real machine.
pub struct RealSystem;

impl RealSystem {
    #[cfg(not(windows))]
    fn programs_in(dir: &Path) -> Vec<u32> {
        let me = std::process::id();
        let prefix = format!("{}/", dir.to_string_lossy().trim_end_matches('/'));
        let mut out = Vec::new();
        if let Ok(entries) = std::fs::read_dir("/proc") {
            for e in entries.flatten() {
                let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else { continue };
                if pid != me
                    && std::fs::read_link(e.path().join("exe")).is_ok_and(|x| x.to_string_lossy().starts_with(&prefix))
                {
                    out.push(pid);
                }
            }
            if !out.is_empty() {
                return out;
            }
        }
        let Ok(text) = run_program("ps", &["-axo", "pid=,comm="]) else { return out };
        for line in text.lines() {
            if let Some((pid, comm)) = line.trim().split_once(' ')
                && let Ok(pid) = pid.parse::<u32>()
                && pid != me
                && comm.trim().starts_with(&prefix)
            {
                out.push(pid);
            }
        }
        out
    }
}

impl System for RealSystem {
    fn run(&self, name: &str, args: &[&str]) -> Result<String, String> {
        run_program(name, args)
    }

    #[cfg(not(windows))]
    fn stop_programs_in(&self, dir: &Path) {
        for pid in Self::programs_in(dir) {
            let _ = run_program("kill", &["-TERM", &pid.to_string()]);
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if Self::programs_in(dir).is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        for pid in Self::programs_in(dir) {
            let _ = run_program("kill", &["-KILL", &pid.to_string()]);
        }
    }

    #[cfg(windows)]
    fn stop_programs_in(&self, dir: &Path) {
        // Ends whatever runs from inside the folder, but not this program.
        let script = format!(
            "Get-Process | Where-Object {{ $_.Path -and $_.Path -like '{}\\*' -and $_.Id -ne {} }} | Stop-Process -Force",
            dir.to_string_lossy().replace('\'', "''"),
            std::process::id()
        );
        let _ = run_program("powershell", &["-NoProfile", "-NonInteractive", "-Command", &script]);
        let _ = (Instant::now(), Duration::ZERO);
    }

    #[cfg(windows)]
    fn reg_key_exists(&self, hive: &str, key: &str) -> bool {
        run_program("reg", &["query", &format!(r"{hive}\{key}")]).is_ok()
    }

    #[cfg(not(windows))]
    fn reg_key_exists(&self, _hive: &str, _key: &str) -> bool {
        false
    }

    #[cfg(windows)]
    fn reg_value(&self, hive: &str, key: &str, name: &str) -> Option<String> {
        let out = run_program("reg", &["query", &format!(r"{hive}\{key}"), "/v", name]).ok()?;
        out.lines().find_map(|l| {
            let l = l.trim();
            let (first, rest) = l.split_once(char::is_whitespace)?;
            let rest = rest.trim_start();
            (first.eq_ignore_ascii_case(name))
                .then(|| rest.split_once(char::is_whitespace).map(|(_, v)| v.trim().to_owned()))?
        })
    }

    #[cfg(not(windows))]
    fn reg_value(&self, _hive: &str, _key: &str, _name: &str) -> Option<String> {
        None
    }

    #[cfg(windows)]
    fn reg_delete_key(&self, hive: &str, key: &str) -> Result<(), String> {
        if !self.reg_key_exists(hive, key) {
            return Ok(());
        }
        run_program("reg", &["delete", &format!(r"{hive}\{key}"), "/f"]).map(|_| ())
    }

    #[cfg(not(windows))]
    fn reg_delete_key(&self, _hive: &str, _key: &str) -> Result<(), String> {
        Err("there is no registry here".into())
    }

    #[cfg(windows)]
    fn reg_delete_value(&self, hive: &str, key: &str, name: &str) -> Result<(), String> {
        if self.reg_value(hive, key, name).is_none() {
            return Ok(());
        }
        run_program("reg", &["delete", &format!(r"{hive}\{key}"), "/v", name, "/f"]).map(|_| ())
    }

    #[cfg(not(windows))]
    fn reg_delete_value(&self, _hive: &str, _key: &str, _name: &str) -> Result<(), String> {
        Err("there is no registry here".into())
    }
}

/// Whether this program runs as an administrator or root.
fn is_admin() -> bool {
    if cfg!(windows) {
        // Only an administrator can read this key.
        run_program("reg", &["query", r"HKU\S-1-5-19"]).is_ok()
    } else {
        run_program("id", &["-u"]).is_ok_and(|id| id.trim() == "0")
    }
}

/// Reads a data folder's database, read-only: which folders are libraries, and which were chosen in Settings.
pub fn read_libraries(data_dir: &Path) -> Result<DataFacts, String> {
    use wms_db::rusqlite::{Connection, OpenFlags};
    let file = data_dir.join(wms_db::FILE);
    let db = Connection::open_with_flags(&file, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(|e| e.to_string())?;
    let _ = db.busy_timeout(Duration::from_secs(3));
    let mut facts = DataFacts::default();
    let mut folders =
        db.prepare("SELECT path FROM library_folders").map_err(|e| format!("reading the libraries: {e}"))?;
    let rows = folders.query_map([], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
    for path in rows.flatten().filter(|p| !p.is_empty()) {
        facts.libraries.push(path);
    }
    for (key, what) in [("logDir", "a log folder"), ("dvrFolder", "a folder for recorded TV")] {
        let value = db.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get::<_, String>(0));
        if let Ok(v) = value.map(|v| v.trim().to_owned())
            && !v.is_empty()
        {
            facts.chosen.push(Note {
                name: v,
                reason: format!("you chose it as {what}: delete it yourself if you no longer want it"),
            });
        }
    }
    Ok(facts)
}

/// This machine, as the running program sees it.
pub fn here() -> Env {
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let home = var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_default();
    let package = Package::current();
    Env {
        os: Os::current(),
        getenv: Box::new(|name| std::env::var(name).ok()),
        home,
        is_admin: is_admin(),
        prefix: PathBuf::new(),
        self_root: (package.kind != Kind::Source).then_some(package.root),
        sys: Arc::new(RealSystem),
        libraries: Box::new(read_libraries),
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn registry_keys_are_read_and_deleted_and_only_the_named_ones() {
        // A key of this test's own, gone again at the end.
        let key = format!(r"Software\WittyMediaServer test {}", std::process::id());
        let sys = RealSystem;
        assert!(!sys.reg_key_exists("HKCU", &key));
        assert_eq!(sys.reg_value("HKCU", &key, "Folder"), None);
        for (name, value) in [("Folder", r"C:\Program Files\Witty Media"), ("Other", "stays")] {
            let full = format!(r"HKCU\{key}");
            run_program("reg", &["add", &full, "/v", name, "/t", "REG_SZ", "/d", value, "/f"]).expect("made");
        }
        assert_eq!(sys.reg_value("HKCU", &key, "folder").as_deref(), Some(r"C:\Program Files\Witty Media"));
        sys.reg_delete_value("HKCU", &key, "Folder").expect("the value goes");
        sys.reg_delete_value("HKCU", &key, "Folder").expect("a value that is gone is fine");
        assert_eq!(sys.reg_value("HKCU", &key, "Folder"), None);
        assert_eq!(sys.reg_value("HKCU", &key, "Other").as_deref(), Some("stays"));
        sys.reg_delete_key("HKCU", &key).expect("the key goes");
        sys.reg_delete_key("HKCU", &key).expect("a key that is gone is fine");
        assert!(!sys.reg_key_exists("HKCU", &key));
    }
}
