// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `--secure-service-data <folder>`: the Windows installer makes the service's data folder readable by the service
//! and administrators only.

use std::path::Path;

/// Walks a folder, itself included, and says if anything in it is a link or a junction. Nothing in it should be, and
/// each of those could lead an administrator's change somewhere else.
#[cfg(any(windows, test))]
pub(crate) fn refuse_links(dir: &Path) -> Result<(), String> {
    fn is_link(meta: &std::fs::Metadata) -> bool {
        if meta.file_type().is_symlink() {
            return true;
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            // FILE_ATTRIBUTE_REPARSE_POINT: a junction or any other reparse point.
            return meta.file_attributes() & 0x400 != 0;
        }
        #[cfg(not(windows))]
        false
    }
    let meta = std::fs::symlink_metadata(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if is_link(&meta) {
        return Err(format!(
            "{} is a link, which nothing here makes. Someone may have put it there to change the rules of another folder: remove it, and try again.",
            dir.display()
        ));
    }
    if meta.is_dir() {
        for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
            let entry = entry.map_err(|e| e.to_string())?;
            refuse_links(&entry.path())?;
        }
    }
    Ok(())
}

/// Makes the service's folder in ProgramData, where every account can read new folders and add to them. It holds
/// password hashes and sessions, so only the service and administrators get in. Any account could have made the
/// folder first, and would then own it and keep what it granted itself, so ownership comes first and nothing stays
/// of the old rules. A link or a junction in it is refused.
#[cfg(windows)]
pub fn secure_service_data(dir: &Path) -> Result<(), String> {
    use super::system::command;
    if !dir.is_absolute() {
        return Err(format!("{} isn't a full path.", dir.display()));
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    // This runs as an administrator, on a folder any account could have made first.
    refuse_links(dir)?;
    let sys = std::env::var("SystemRoot").map_err(|_| "Windows' own folder couldn't be found.".to_owned())?;
    let icacls = Path::new(&sys).join("System32").join("icacls.exe");
    let icacls = icacls.to_string_lossy().into_owned();
    let run = |args: &[&str], what: &str| -> Result<(), String> {
        let out = command(&icacls, args).output().map_err(|e| format!("{what}: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(format!("{what}: {}", String::from_utf8_lossy(&out.stdout).trim()))
        }
    };
    let folder = dir.to_string_lossy();
    // Owner: administrators. Rules: the system, administrators and the local service get everything, inherited by what
    // is made inside; nothing else, and nothing inherited from ProgramData.
    run(&[&folder, "/setowner", "*S-1-5-32-544", "/C", "/Q"], &format!("taking over {folder}"))?;
    // What someone was granted on the folder itself goes first: taking the inherited rules away leaves those.
    run(&[&folder, "/reset", "/C", "/Q"], &format!("clearing the old rules of {folder}"))?;
    run(
        &[
            &folder,
            "/inheritance:r",
            "/grant:r",
            "*S-1-5-18:(OI)(CI)F",
            "*S-1-5-32-544:(OI)(CI)F",
            "*S-1-5-19:(OI)(CI)F",
            "/C",
            "/Q",
        ],
        &format!("limiting who can open {folder}"),
    )?;
    // What's already inside, from an earlier install or someone else: its rules come from the folder now, and it
    // belongs to administrators.
    if std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_some()) {
        refuse_links(dir)?;
        let all = format!("{folder}\\*");
        run(&[&all, "/setowner", "*S-1-5-32-544", "/T", "/C", "/Q", "/L"], &format!("taking over what's in {folder}"))?;
        run(&[&all, "/reset", "/T", "/C", "/Q", "/L"], &format!("resetting what's in {folder}"))?;
    }
    Ok(())
}

/// Only the Windows installer runs this.
#[cfg(not(windows))]
pub fn secure_service_data(_dir: &Path) -> Result<(), String> {
    Err("This is only for Windows.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_link_anywhere_in_the_folder_is_refused() {
        let dir = tempfile::tempdir().expect("folder");
        let data = dir.path().join("data");
        std::fs::create_dir_all(data.join("sub")).expect("dirs");
        std::fs::write(data.join("sub").join("f"), "x").expect("file");
        assert!(refuse_links(&data).is_ok());
        std::os::unix::fs::symlink(dir.path(), data.join("sub").join("out")).expect("link");
        let error = refuse_links(&data).expect_err("refused");
        assert!(error.contains("is a link"), "{error}");
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_in_the_folder_is_refused() {
        let dir = tempfile::tempdir().expect("folder");
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).expect("dirs");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(data.join("j"))
            .arg(dir.path())
            .output()
            .expect("mklink");
        assert!(status.status.success());
        assert!(refuse_links(&data).is_err());
    }

    /// Takes an administrator, as the installer is and as the test machines are.
    #[cfg(windows)]
    #[test]
    fn only_the_service_and_administrators_get_into_a_secured_folder() {
        let dir = tempfile::tempdir().expect("folder");
        let data = dir.path().join("Witty data");
        let kept = data.join("sub").join("kept.txt");
        std::fs::create_dir_all(data.join("sub")).expect("dirs");
        std::fs::write(&kept, "x").expect("file");
        // Someone made the folder first and let everyone in, on the folder and on what's in it.
        for path in [&data, &kept] {
            let out = std::process::Command::new("icacls").arg(path).args(["/grant", "*S-1-1-0:F"]).output();
            assert!(out.expect("icacls").status.success());
        }
        secure_service_data(&data).expect("secured");
        std::fs::write(data.join("new.txt"), "y").expect("an administrator still writes in it");
        for path in [data.clone(), data.join("sub"), kept, data.join("new.txt")] {
            let ask = "(Get-Acl -LiteralPath $env:WITTY_TEST_PATH).Sddl";
            let out = std::process::Command::new("powershell")
                .args(["-NoProfile", "-NonInteractive", "-Command", ask])
                .env("WITTY_TEST_PATH", &path)
                .output()
                .expect("powershell");
            let sddl = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            assert!(sddl.starts_with("O:BA"), "administrators own {}: {sddl}", path.display());
            let rules = sddl.split("D:").nth(1).unwrap_or_default();
            let mut who: Vec<&str> =
                rules.split(')').filter_map(|r| r.rsplit_once(';')).map(|(_, account)| account).collect();
            who.sort_unstable();
            assert_eq!(who, ["BA", "LS", "SY"], "{}: {sddl}", path.display());
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn securing_is_for_windows_only() {
        assert!(secure_service_data(Path::new("/tmp/x")).is_err());
    }
}
