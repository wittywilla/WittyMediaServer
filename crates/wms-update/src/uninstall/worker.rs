// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Windows won't delete a running program, so the work is done by a copy in the temp folder.

/// The flags as PowerShell's `-ArgumentList` takes them. It joins them with spaces and quotes nothing, so each is in
/// double quotes itself, or `C:\Program Files` would arrive as two. A path can't hold a double quote on Windows.
#[cfg(any(windows, test))]
fn argument_list(flags: &[String]) -> String {
    let quoted = |f: &String| {
        // A backslash before the closing quote would make it part of the text.
        let end = "\\".repeat(f.len() - f.trim_end_matches('\\').len());
        format!("'\"{}{end}\"'", f.replace('"', "").replace('\'', "''"))
    };
    flags.iter().map(quoted).collect::<Vec<_>>().join(",")
}

/// Copies this program to the temp folder and starts the copy with `flags`, because Windows won't delete a running
/// program, and the copy can delete this one. It doesn't wait: this process has to end for its own file to go. With
/// `elevate`, the copy asks for administrator rights.
#[cfg(windows)]
pub fn start_worker(flags: &[String], elevate: bool) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("wittymediaserver-uninstall-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let copy = dir.join(me.file_name().ok_or("the program has no name")?);
    if let Err(e) = std::fs::copy(&me, &copy) {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(e.to_string());
    }
    let started = if elevate {
        let list = argument_list(flags);
        let script = format!(
            "Start-Process -Verb RunAs -WorkingDirectory '{}' -FilePath '{}' -ArgumentList {list}",
            dir.display(),
            copy.display()
        );
        std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .creation_flags(0x0800_0000)
            .status()
            .map_err(|e| e.to_string())
            .and_then(|s| if s.success() { Ok(()) } else { Err("Administrator rights were not given.".to_owned()) })
    } else {
        std::process::Command::new(&copy)
            .args(flags)
            .current_dir(&dir)
            .creation_flags(0x0800_0000 | 0x0000_0008)
            .spawn()
            .map(drop)
            .map_err(|e| e.to_string())
    };
    if started.is_err() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    started
}

/// Only Windows needs a copy to do the work.
#[cfg(not(windows))]
pub fn start_worker(_flags: &[String], _elevate: bool) -> Result<(), String> {
    Err("That isn't needed here.".into())
}

/// Clears a worker's temp folder after it has exited. Programs by their full path: cmd.exe looks in the current
/// folder first, and anything may be in a temp folder.
#[cfg(windows)]
pub fn remove_self_later() {
    use std::os::windows::process::CommandExt;
    let Ok(me) = std::env::current_exe() else { return };
    let Some(dir) = me.parent() else { return };
    let named =
        dir.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with("wittymediaserver-uninstall-"));
    let Ok(root) = std::env::var("SystemRoot") else { return };
    if !named {
        return;
    }
    let system = std::path::Path::new(&root).join("System32");
    // cmd.exe takes off the first and last quote of what follows /c, so all of it is in quotes.
    let line = format!(
        r#"/d /c ""{}" -n 2 127.0.0.1 >nul & rmdir /s /q "{}"""#,
        system.join("PING.EXE").display(),
        dir.display()
    );
    let _ = std::process::Command::new(system.join("cmd.exe"))
        .current_dir(std::env::temp_dir())
        .raw_arg(line)
        .creation_flags(0x0800_0000)
        .spawn();
}

/// Only Windows needs a copy to do the work.
#[cfg(not(windows))]
pub fn remove_self_later() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_with_spaces_stays_one_argument() {
        let flags = ["--program-folder", r"C:\Program Files\WittyMediaServer", r"D:\it's here\"].map(String::from);
        assert_eq!(
            argument_list(&flags),
            r#"'"--program-folder"','"C:\Program Files\WittyMediaServer"','"D:\it''s here\\"'"#
        );
    }
}
