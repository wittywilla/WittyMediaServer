// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The system's own folder chooser, shown on the server's screen. The system's tools do the drawing (`osascript`,
//! `zenity`, `kdialog`, PowerShell), so no toolkit is built in. What a tool is given and how its answer is read are
//! plain functions, tested everywhere; only running it is the system's.

use std::{
    fmt,
    path::PathBuf,
    process::{Command, Stdio},
    sync::Arc,
};

/// The chooser couldn't be shown: no tool for it, or it failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unavailable;

type Show = dyn Fn() -> Result<Option<PathBuf>, Unavailable> + Send + Sync;

/// Something that shows a folder chooser.
#[derive(Clone)]
pub struct Picker(Arc<Show>);

impl Picker {
    /// A chooser made of this.
    pub fn new(show: impl Fn() -> Result<Option<PathBuf>, Unavailable> + Send + Sync + 'static) -> Picker {
        Picker(Arc::new(show))
    }

    /// Shows it and waits for it to close: the folder, or `None` when nothing was chosen.
    pub fn show(&self) -> Result<Option<PathBuf>, Unavailable> {
        (self.0)()
    }
}

impl fmt::Debug for Picker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Picker")
    }
}

const TITLE: &str = "Choose a folder";

/// Shows the chooser, with the title from the environment so that no words are ever taken for code.
const POWERSHELL: &str = r#"
Add-Type -AssemblyName System.Windows.Forms
$d = New-Object System.Windows.Forms.FolderBrowserDialog
$d.Description = $env:WITTY_DIALOG_TEXT; $d.ShowNewFolderButton = $true
if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { Write-Output $d.SelectedPath } else { exit 1 }
"#;

/// This computer's own chooser.
pub fn system() -> Picker {
    Picker::new(show)
}

fn show() -> Result<Option<PathBuf>, Unavailable> {
    let os = std::env::consts::OS;
    let mut command = command(os, has).ok_or(Unavailable)?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = command.stdin(Stdio::null()).output().map_err(|_| Unavailable)?;
    answer(os, out.status.code(), &String::from_utf8_lossy(&out.stdout), &String::from_utf8_lossy(&out.stderr))
}

/// What runs the chooser on `os`, when something can.
fn command(os: &str, has: impl Fn(&str) -> bool) -> Option<Command> {
    let (program, args): (&str, Vec<String>) = match os {
        "macos" => {
            let choose = format!("POSIX path of (choose folder with prompt \"{TITLE}\")");
            ("/usr/bin/osascript", vec!["-e".into(), "activate".into(), "-e".into(), choose])
        }
        "windows" => {
            ("powershell", ["-NoProfile", "-NonInteractive", "-STA", "-Command", POWERSHELL].map(Into::into).to_vec())
        }
        _ if has("zenity") => {
            ("zenity", vec!["--file-selection".into(), "--directory".into(), format!("--title={TITLE}")])
        }
        _ if has("kdialog") => {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
            ("kdialog", vec!["--title".into(), TITLE.into(), "--getexistingdirectory".into(), home])
        }
        _ => return None,
    };
    let mut command = Command::new(program);
    command.args(args).env("WITTY_DIALOG_TEXT", TITLE);
    Some(command)
}

/// Reads how the chooser ended. Every tool but the Mac's ends with 1 when cancelled.
fn answer(os: &str, code: Option<i32>, out: &str, err: &str) -> Result<Option<PathBuf>, Unavailable> {
    match code {
        Some(0) => Ok(chosen(out)),
        // The Mac's says so in words: error -128 is "the user cancelled".
        Some(1) if os == "macos" => err.contains("-128").then_some(None).ok_or(Unavailable),
        Some(1) => Ok(None),
        _ => Err(Unavailable),
    }
}

/// The one path a tool printed, with no closing slash unless it's the root.
fn chosen(out: &str) -> Option<PathBuf> {
    let path = out.trim_end_matches(['\r', '\n']);
    if path.is_empty() {
        return None;
    }
    let trimmed = if path.len() > 1 { path.trim_end_matches('/') } else { path };
    Some(PathBuf::from(if trimmed.is_empty() { "/" } else { trimmed }))
}

fn has(tool: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else { return false };
    std::env::split_paths(&path).any(|dir| dir.join(tool).is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(command: &Command) -> String {
        let args: Vec<_> = command.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        format!("{} {}", command.get_program().to_string_lossy(), args.join(" "))
    }

    #[test]
    fn each_system_has_its_chooser() {
        let run = |os, tool: &str| command(os, |t| t == tool).map(|c| line(&c));
        assert!(run("macos", "").is_some_and(|l| l.starts_with("/usr/bin/osascript") && l.contains("choose folder")));
        assert!(
            run("windows", "").is_some_and(|l| l.starts_with("powershell") && l.contains("$env:WITTY_DIALOG_TEXT"))
        );
        assert!(run("linux", "zenity").is_some_and(|l| l.starts_with("zenity --file-selection --directory")));
        assert!(run("linux", "kdialog").is_some_and(|l| l.contains("--getexistingdirectory")));
        assert_eq!(run("linux", "neither"), None);
    }

    #[test]
    fn a_folder_a_closed_chooser_and_a_broken_one_are_told_apart() {
        let folder = |p: &str| Ok(Some(PathBuf::from(p)));
        assert_eq!(answer("linux", Some(0), "/srv/my media/\n", ""), folder("/srv/my media"));
        assert_eq!(answer("linux", Some(0), "/\n", ""), folder("/"));
        assert_eq!(answer("linux", Some(1), "", ""), Ok(None));
        assert_eq!(answer("linux", Some(0), "\n", ""), Ok(None));
        assert_eq!(answer("macos", Some(1), "", "User canceled. (-128)"), Ok(None));
        assert_eq!(answer("macos", Some(1), "", "not allowed"), Err(Unavailable));
        assert_eq!(answer("linux", Some(5), "", ""), Err(Unavailable));
        assert_eq!(answer("linux", None, "", ""), Err(Unavailable));
    }
}
