// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Start at login. What each system wants is worked out here as plain text and plain argument lists, so that it is
//! tested everywhere; only the last step, writing the file or running `reg`, is the system's.
//!
//! * macOS: a launch agent, `~/Library/LaunchAgents/com.wittywilla.wittymediaserver.tray.plist`. The system reads
//!   that folder at the next sign-in, so the file is all it takes (nothing is loaded now: that would open a second
//!   copy of the app at once).
//! * Linux and the BSDs: a desktop entry in `$XDG_CONFIG_HOME/autostart` (or `~/.config/autostart`). Inside an
//!   AppImage the program runs from a folder that is gone when it closes, so the entry starts the AppImage itself.
//! * Windows: a value in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, written with the system's `reg` tool.
//!   The installer may also write one for everyone in `HKLM`; only Windows' own Settings can turn that off.

use std::{
    io,
    path::{Path, PathBuf},
    process::Command,
};

/// The launch agent's name on macOS.
pub const LAUNCH_AGENT_LABEL: &str = "com.wittywilla.wittymediaserver.tray";
/// The value's name in the Windows Run key.
pub const RUN_VALUE: &str = "WittyMediaServer";
/// The Windows key that lists what starts at sign-in.
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// Escapes text for an XML element.
fn xml(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The macOS launch agent that opens the app at sign-in.
pub fn launch_agent(exe: &Path) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\"><dict>\n\
         \x20 <key>Label</key><string>{LAUNCH_AGENT_LABEL}</string>\n\
         \x20 <key>ProgramArguments</key><array><string>{}</string></array>\n\
         \x20 <key>RunAtLoad</key><true/>\n\
         </dict></plist>\n",
        xml(&exe.display().to_string())
    )
}

/// The `Exec` value of a desktop entry: quoted when it has anything the format treats as special.
fn exec_value(exe: &str) -> String {
    let special = |c: char| c.is_whitespace() || "\"'\\><~|&;$*?#()`".contains(c);
    let exe = exe.replace('%', "%%");
    if !exe.chars().any(special) {
        return exe;
    }
    let mut out = String::from("\"");
    for c in exe.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// The desktop entry that opens the app at sign-in on Linux.
pub fn desktop_entry(exe: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=WittyMediaServer\nComment=Media server tray launcher\nExec={}\n\
         Icon=wittymediaserver\nTerminal=false\nCategories=AudioVideo;\nX-GNOME-Autostart-enabled=true\n",
        exec_value(exe)
    )
}

/// The program to start at login: inside an AppImage, the AppImage.
pub fn program_to_start(exe: &Path, appimage: Option<&str>) -> String {
    match appimage {
        Some(image) if !image.is_empty() => image.to_owned(),
        _ => exe.display().to_string(),
    }
}

/// Where the macOS launch agent goes.
pub fn agent_path(home: &Path) -> PathBuf {
    home.join("Library").join("LaunchAgents").join(format!("{LAUNCH_AGENT_LABEL}.plist"))
}

/// Where the Linux desktop entry goes: under `$XDG_CONFIG_HOME` when it names a folder, else `~/.config`.
pub fn desktop_entry_path(xdg_config_home: Option<&str>, home: &Path) -> PathBuf {
    let base = match xdg_config_home {
        Some(dir) if !dir.is_empty() && Path::new(dir).is_absolute() => PathBuf::from(dir),
        _ => home.join(".config"),
    };
    base.join("autostart").join("wittymediaserver.desktop")
}

/// What to give `reg` to turn start at login on for the person.
pub fn reg_add_args(exe: &Path) -> Vec<String> {
    ["add", &format!(r"HKCU\{RUN_KEY}"), "/v", RUN_VALUE, "/t", "REG_SZ", "/d", &format!("\"{}\"", exe.display()), "/f"]
        .map(String::from)
        .to_vec()
}

/// What to give `reg` to turn it off.
pub fn reg_delete_args() -> Vec<String> {
    ["delete", &format!(r"HKCU\{RUN_KEY}"), "/v", RUN_VALUE, "/f"].map(String::from).to_vec()
}

/// What to give `reg` to ask whether a hive has the value (`HKCU` or `HKLM`).
pub fn reg_query_args(hive: &str) -> Vec<String> {
    ["query", &format!(r"{hive}\{RUN_KEY}"), "/v", RUN_VALUE].map(String::from).to_vec()
}

/// Why start at login couldn't be changed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A file couldn't be written or removed.
    #[error("Start at login couldn't be changed: {0}")]
    Io(#[from] io::Error),
    /// There's no usual home folder.
    #[error("Start at login couldn't be changed: this account has no home folder.")]
    NoHome,
    /// The system's registry tool failed.
    #[error("Start at login couldn't be changed: the system's `reg` tool said: {0}")]
    Reg(String),
}

/// Writes a file, and the folders above it.
fn write(path: &Path, text: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, text)
}

/// Removes a file; one that isn't there is already off.
fn remove(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The file that holds start at login on macOS and Linux, for this person.
fn file_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    if cfg!(target_os = "macos") {
        Some(agent_path(&home))
    } else {
        Some(desktop_entry_path(std::env::var("XDG_CONFIG_HOME").ok().as_deref(), &home))
    }
}

fn reg(args: &[String]) -> Result<std::process::Output, Error> {
    let mut cmd = Command::new("reg");
    cmd.args(args);
    crate::desktop::hide_window(&mut cmd);
    Ok(cmd.output()?)
}

fn reg_has(hive: &str) -> bool {
    reg(&reg_query_args(hive)).is_ok_and(|o| o.status.success())
}

/// Whether the app starts at login. On Windows the installer's entry for everyone counts too.
pub fn enabled() -> bool {
    if cfg!(windows) {
        return reg_has("HKCU") || reg_has("HKLM");
    }
    file_path().is_some_and(|p| p.exists())
}

/// Turns start at login on or off.
pub fn set(on: bool) -> Result<(), Error> {
    if cfg!(windows) {
        return if on {
            let exe = std::env::current_exe()?;
            let out = reg(&reg_add_args(&exe))?;
            if out.status.success() {
                Ok(())
            } else {
                Err(Error::Reg(String::from_utf8_lossy(&out.stderr).trim().to_owned()))
            }
        } else {
            if reg_has("HKLM") {
                // The entry for everyone is Windows' own Settings' to turn off, under Apps, Startup.
                let _ = crate::desktop::open_url("ms-settings:startupapps");
            }
            let out = reg(&reg_delete_args())?;
            // A value that isn't there is already off.
            if out.status.success() || !reg_has("HKCU") {
                Ok(())
            } else {
                Err(Error::Reg(String::from_utf8_lossy(&out.stderr).trim().to_owned()))
            }
        };
    }
    let path = file_path().ok_or(Error::NoHome)?;
    if !on {
        return Ok(remove(&path)?);
    }
    let exe = std::env::current_exe()?;
    let text = if cfg!(target_os = "macos") {
        launch_agent(&exe)
    } else {
        desktop_entry(&program_to_start(&exe, std::env::var("APPIMAGE").ok().as_deref()))
    };
    Ok(write(&path, &text)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_launch_agent_runs_the_app_at_load_and_escapes_the_path() {
        let plist = launch_agent(Path::new("/Applications/Witty & Co/WittyMediaServer.app/Contents/MacOS/tray"));
        assert!(plist.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist"));
        assert!(plist.contains("<key>Label</key><string>com.wittywilla.wittymediaserver.tray</string>"));
        assert!(plist.contains(
            "<array><string>/Applications/Witty &amp; Co/WittyMediaServer.app/Contents/MacOS/tray</string></array>"
        ));
        assert!(plist.contains("<key>RunAtLoad</key><true/>"));
        assert!(plist.trim_end().ends_with("</dict></plist>"));
    }

    #[test]
    fn the_desktop_entry_starts_the_program() {
        let entry = desktop_entry("/usr/bin/wittymediaserver-tray");
        assert!(entry.starts_with("[Desktop Entry]\nType=Application\nName=WittyMediaServer\n"));
        assert!(entry.contains("\nExec=/usr/bin/wittymediaserver-tray\n"));
        assert!(entry.contains("\nX-GNOME-Autostart-enabled=true\n"));
        assert!(entry.contains("\nTerminal=false\n"));
    }

    #[test]
    fn a_path_with_spaces_or_special_characters_is_quoted_in_the_entry() {
        assert_eq!(exec_value("/opt/Witty Media/tray"), "\"/opt/Witty Media/tray\"");
        assert_eq!(exec_value("/opt/a\"b$c"), "\"/opt/a\\\"b\\$c\"");
        assert_eq!(exec_value("/opt/100%"), "/opt/100%%");
    }

    #[test]
    fn inside_an_appimage_the_appimage_is_what_starts() {
        let exe = Path::new("/tmp/.mount_abc/usr/bin/tray");
        assert_eq!(
            program_to_start(exe, Some("/home/me/WittyMediaServer.AppImage")),
            "/home/me/WittyMediaServer.AppImage"
        );
        assert_eq!(program_to_start(exe, Some("")), "/tmp/.mount_abc/usr/bin/tray");
        assert_eq!(program_to_start(exe, None), "/tmp/.mount_abc/usr/bin/tray");
    }

    #[test]
    fn the_files_go_where_each_system_looks() {
        let home = Path::new("/home/me");
        assert_eq!(
            agent_path(home),
            Path::new("/home/me/Library/LaunchAgents/com.wittywilla.wittymediaserver.tray.plist")
        );
        assert_eq!(desktop_entry_path(None, home), Path::new("/home/me/.config/autostart/wittymediaserver.desktop"));
        assert_eq!(
            desktop_entry_path(Some(""), home),
            Path::new("/home/me/.config/autostart/wittymediaserver.desktop")
        );
        assert_eq!(
            desktop_entry_path(Some("relative"), home),
            Path::new("/home/me/.config/autostart/wittymediaserver.desktop")
        );
        #[cfg(unix)]
        assert_eq!(
            desktop_entry_path(Some("/etc/xdg-me"), home),
            Path::new("/etc/xdg-me/autostart/wittymediaserver.desktop")
        );
    }

    #[test]
    fn the_registry_commands_are_what_reg_takes() {
        let add = reg_add_args(Path::new(r"C:\Program Files\WittyMediaServer\WittyMediaServer.exe"));
        assert_eq!(
            add,
            [
                "add",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "/v",
                "WittyMediaServer",
                "/t",
                "REG_SZ",
                "/d",
                r#""C:\Program Files\WittyMediaServer\WittyMediaServer.exe""#,
                "/f"
            ]
        );
        assert_eq!(reg_delete_args()[..2], ["delete", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run"]);
        assert_eq!(reg_query_args("HKLM")[1], r"HKLM\Software\Microsoft\Windows\CurrentVersion\Run");
    }

    #[test]
    fn writing_and_removing_the_file_turns_it_on_and_off() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("autostart").join("wittymediaserver.desktop");
        write(&path, &desktop_entry("/usr/bin/tray")).unwrap();
        assert!(path.exists());
        remove(&path).unwrap();
        assert!(!path.exists());
        remove(&path).unwrap(); // already off
    }
}
