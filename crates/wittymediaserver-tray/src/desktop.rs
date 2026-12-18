// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Talking to the desktop the app runs on: opening a web address or a folder, telling whether there is a desktop at
//! all, and the system's own question and folder dialogs. The system's own tools do the drawing (`open`, `xdg-open`,
//! `explorer`, `osascript`, `zenity`, `kdialog`, PowerShell), so no toolkit is built in. What each tool is given, and
//! how its answer is read, are plain functions and are tested everywhere; only running them is the system's.

use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// Why a dialog couldn't be shown.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    /// There is no desktop to show it on: a service, a container, a login over SSH, or no dialog tool installed.
    #[error("There's no desktop to show a dialog on.")]
    Unavailable,
    /// The person closed the folder picker without choosing.
    #[error("Nothing was chosen.")]
    Cancelled,
}

/// Keeps a helper program from opening a console window on Windows.
pub fn hide_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// Starts a helper and lets it go: it's the desktop's to run from here.
fn launch(program: &str, args: &[OsString]) -> io::Result<()> {
    let mut cmd = Command::new(program);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    hide_window(&mut cmd);
    let mut child = cmd.spawn()?;
    // Reap it when it ends, without waiting for it here.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// What opens a thing on this system: the program and its leading arguments.
pub fn opener(os: &str) -> (&'static str, &'static [&'static str]) {
    match os {
        "windows" => ("rundll32", &["url.dll,FileProtocolHandler"]),
        "macos" => ("open", &[]),
        _ => ("xdg-open", &[]),
    }
}

/// Opens a web address in the default browser.
pub fn open_url(url: &str) -> io::Result<()> {
    let (program, lead) = opener(std::env::consts::OS);
    let mut args: Vec<OsString> = lead.iter().map(OsString::from).collect();
    args.push(url.into());
    launch(program, &args)
}

/// Shows a folder in the system's file manager.
pub fn open_folder(dir: &Path) -> Result<(), Error> {
    if headless() {
        return Err(Error::Unavailable);
    }
    let (program, args): (&str, Vec<OsString>) = match std::env::consts::OS {
        "windows" => ("explorer", vec![dir.into()]),
        "macos" => ("open", vec![dir.into()]),
        _ => ("xdg-open", vec![dir.into()]),
    };
    launch(program, &args).map_err(|_| Error::Unavailable)
}

/// Opens a file: a text file in the system's text viewer, on Windows in Notepad, which is what a `.log` has no other
/// owner for.
pub fn open_file(file: &Path) -> Result<(), Error> {
    if headless() {
        return Err(Error::Unavailable);
    }
    let (program, args): (&str, Vec<OsString>) = match std::env::consts::OS {
        "windows" => ("notepad", vec![file.into()]),
        "macos" => ("open", vec!["-t".into(), file.into()]),
        _ => ("xdg-open", vec![file.into()]),
    };
    launch(program, &args).map_err(|_| Error::Unavailable)
}

/// What the answer to "is there a desktop" depends on, so that it can be tested with any values.
#[derive(Debug, Default, Clone)]
pub struct Surroundings {
    /// `WITTY_NO_BROWSER` is `1`.
    pub told_no_browser: bool,
    /// `/.dockerenv` exists.
    pub docker_file: bool,
    /// `container` or `KUBERNETES_SERVICE_HOST` is set.
    pub container_variable: bool,
    /// `DISPLAY` or `WAYLAND_DISPLAY` is set.
    pub display: bool,
    /// `SSH_CONNECTION` is set and `TERM_PROGRAM` is not.
    pub ssh_only: bool,
    /// Windows: `SESSIONNAME` is `Services`, which is the services' session with no desktop.
    pub services_session: bool,
}

impl Surroundings {
    /// What this process sees.
    pub fn current() -> Surroundings {
        let set = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
        Surroundings {
            told_no_browser: std::env::var("WITTY_NO_BROWSER").is_ok_and(|v| v == "1"),
            docker_file: Path::new("/.dockerenv").exists(),
            container_variable: set("container") || set("KUBERNETES_SERVICE_HOST"),
            display: set("DISPLAY") || set("WAYLAND_DISPLAY"),
            ssh_only: set("SSH_CONNECTION") && !set("TERM_PROGRAM"),
            services_session: std::env::var("SESSIONNAME").is_ok_and(|v| v == "Services"),
        }
    }

    /// Whether there is no interactive desktop: a service, a container, a login over SSH without a display, or told
    /// so with `WITTY_NO_BROWSER=1`.
    pub fn headless(&self, os: &str) -> bool {
        if self.told_no_browser || self.docker_file || self.container_variable {
            return true;
        }
        match os {
            "windows" => self.services_session,
            "macos" => self.ssh_only,
            _ => !self.display,
        }
    }
}

/// Whether this process has no interactive desktop.
pub fn headless() -> bool {
    Surroundings::current().headless(std::env::consts::OS)
}

// What the dialog tools are given and how their answers are read.

/// Quotes text for AppleScript: quotes and backslashes are the only special characters.
fn apple_script(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// What `osascript` is given. A Mac lays buttons out right to left with the default on the right, so the list is
/// reversed. The last button is the cancel button (Escape).
pub fn osascript_args(title: &str, text: &str, buttons: &[&str]) -> Vec<String> {
    let quoted: Vec<String> = buttons.iter().rev().map(|b| apple_script(b)).collect();
    let text = if title.is_empty() { text.to_owned() } else { format!("{title}\n\n{text}") };
    let mut line = format!(
        "display dialog {} with title {} buttons {{{}}} default button {}",
        apple_script(&text),
        apple_script("WittyMediaServer"),
        quoted.join(", "),
        apple_script(buttons[0])
    );
    if buttons.len() > 1 {
        line.push_str(&format!(" cancel button {}", apple_script(buttons[buttons.len() - 1])));
    }
    vec!["-e".into(), "activate".into(), "-e".into(), line]
}

/// Reads `button returned:<label>`. A cancel button ends the script with an error instead, which is no answer.
pub fn osascript_answer(out: &str, buttons: &[&str]) -> Option<usize> {
    let (_, label) = out.trim().split_once("button returned:")?;
    let label = label.split(',').next().unwrap_or("");
    buttons.iter().position(|b| *b == label)
}

/// Zenity reads Pango markup in its text.
fn zenity_text(title: &str, text: &str) -> String {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    if title.is_empty() { esc(text) } else { format!("<b>{}</b>\n\n{}", esc(title), esc(text)) }
}

/// What `zenity` is given: OK is the first button, Cancel the last, extra buttons the ones between.
pub fn zenity_args(title: &str, text: &str, buttons: &[&str]) -> Vec<String> {
    let kind = if buttons.len() == 1 { "--info" } else { "--question" };
    let mut args = vec![
        kind.to_owned(),
        "--title=WittyMediaServer".into(),
        "--width=440".into(),
        format!("--text={}", zenity_text(title, text)),
        format!("--ok-label={}", buttons[0]),
    ];
    if buttons.len() > 1 {
        args.push(format!("--cancel-label={}", buttons[buttons.len() - 1]));
        args.extend(buttons[1..buttons.len() - 1].iter().map(|b| format!("--extra-button={b}")));
    }
    args
}

/// Exit 0 is OK; an extra button prints its label and exits 1, as Cancel and Escape do without printing anything.
pub fn zenity_answer(code: i32, out: &str, buttons: &[&str]) -> Option<usize> {
    if code == 0 {
        return Some(0);
    }
    let label = out.trim();
    if let Some(i) = buttons.iter().enumerate().skip(1).find(|(_, b)| **b == label).map(|(i, _)| i) {
        return Some(i);
    }
    (code == 1 && buttons.len() > 1).then(|| buttons.len() - 1)
}

/// What `kdialog` is given: it has yes, no and cancel, which is all these questions need.
pub fn kdialog_args(title: &str, text: &str, buttons: &[&str]) -> Vec<String> {
    let body = if title.is_empty() { text.to_owned() } else { format!("{title}\n\n{text}") };
    let mut a = vec!["--title".to_owned(), "WittyMediaServer".into()];
    match buttons.len() {
        1 => a.extend(["--msgbox".into(), body, "--ok-label".into(), buttons[0].into()]),
        2 => a.extend([
            "--yesno".into(),
            body,
            "--yes-label".into(),
            buttons[0].into(),
            "--no-label".into(),
            buttons[1].into(),
        ]),
        _ => a.extend([
            "--yesnocancel".into(),
            body,
            "--yes-label".into(),
            buttons[0].into(),
            "--no-label".into(),
            buttons[1].into(),
            "--cancel-label".into(),
            buttons[2].into(),
        ]),
    }
    a
}

/// 0 yes, 1 no, 2 cancel (and Escape).
pub fn kdialog_answer(code: i32, buttons: &[&str]) -> Option<usize> {
    match code {
        0 => Some(0),
        1 if buttons.len() > 1 => Some(1),
        2 if buttons.len() > 2 => Some(2),
        _ => None,
    }
}

/// The PowerShell that shows a question with the buttons in `WITTY_DIALOG_BUTTONS` (one a line) and the words in
/// `WITTY_DIALOG_TEXT`, and prints the number of the button pressed, or -1 when closed. The words travel in the
/// environment, never in the script, so nothing in them can be taken for code.
pub const POWERSHELL_ASK: &str = r#"
Add-Type -AssemblyName System.Windows.Forms; Add-Type -AssemblyName System.Drawing
[System.Windows.Forms.Application]::EnableVisualStyles()
$b = $env:WITTY_DIALOG_BUTTONS -split "`n"
$f = New-Object System.Windows.Forms.Form
$f.Text = 'WittyMediaServer'; $f.StartPosition = 'CenterScreen'; $f.FormBorderStyle = 'FixedDialog'
$f.MaximizeBox = $false; $f.MinimizeBox = $false; $f.TopMost = $true; $f.ClientSize = New-Object System.Drawing.Size(460, 170)
$l = New-Object System.Windows.Forms.Label; $l.Text = $env:WITTY_DIALOG_TEXT; $l.SetBounds(16, 16, 428, 100); $f.Controls.Add($l)
$p = New-Object System.Windows.Forms.FlowLayoutPanel; $p.Dock = 'Bottom'; $p.Height = 46; $p.Padding = New-Object System.Windows.Forms.Padding(12, 6, 12, 6); $f.Controls.Add($p)
$script:r = -1
for ($i = 0; $i -lt $b.Count; $i++) {
  $n = New-Object System.Windows.Forms.Button; $n.Text = $b[$i]; $n.AutoSize = $true; $n.Tag = $i
  $n.Add_Click({ $script:r = [int]$this.Tag; $f.Close() }); $p.Controls.Add($n)
  if ($i -eq 0) { $f.AcceptButton = $n }
}
[void]$f.ShowDialog()
Write-Output $script:r
"#;

/// The PowerShell that shows the folder picker, with the title in `WITTY_DIALOG_TEXT`, and prints the folder.
pub const POWERSHELL_PICK: &str = r#"
Add-Type -AssemblyName System.Windows.Forms
$d = New-Object System.Windows.Forms.FolderBrowserDialog
$d.Description = $env:WITTY_DIALOG_TEXT; $d.ShowNewFolderButton = $true
if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { Write-Output $d.SelectedPath } else { exit 1 }
"#;

fn has(tool: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else { return false };
    std::env::split_paths(&path).any(|d| {
        let p = d.join(tool);
        p.is_file() || (cfg!(windows) && p.with_extension("exe").is_file())
    })
}

fn run(cmd: &mut Command) -> Result<(i32, String, String), Error> {
    hide_window(cmd);
    let out = cmd.stdin(Stdio::null()).output().map_err(|_| Error::Unavailable)?;
    Ok((
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    ))
}

/// Shows a question in the system's own dialog and returns the index of the button chosen, or `None` when it was
/// closed or Escape was pressed. The first button is the default (Enter). Tests never call this: it opens a real
/// window on someone's screen.
pub fn ask(title: &str, text: &str, buttons: &[&str]) -> Result<Option<usize>, Error> {
    if buttons.is_empty() || headless() {
        return Err(Error::Unavailable);
    }
    match std::env::consts::OS {
        "macos" => {
            let mut cmd = Command::new("/usr/bin/osascript");
            cmd.args(osascript_args(title, text, buttons));
            // A cancel button ends the script with an error: that is an answer, not a failure.
            let (code, out, _) = run(&mut cmd)?;
            Ok(if code == 0 { osascript_answer(&out, buttons) } else { None })
        }
        "windows" => {
            let mut cmd = Command::new("powershell");
            cmd.args(["-NoProfile", "-NonInteractive", "-STA", "-Command", POWERSHELL_ASK])
                .env("WITTY_DIALOG_TEXT", if title.is_empty() { text.to_owned() } else { format!("{title}\n\n{text}") })
                .env("WITTY_DIALOG_BUTTONS", buttons.join("\n"));
            let (_, out, _) = run(&mut cmd)?;
            Ok(out.trim().parse::<i64>().ok().and_then(|i| usize::try_from(i).ok()).filter(|i| *i < buttons.len()))
        }
        _ if has("zenity") => {
            let mut cmd = Command::new("zenity");
            cmd.args(zenity_args(title, text, buttons));
            let (code, out, _) = run(&mut cmd)?;
            Ok(zenity_answer(code, &out, buttons))
        }
        _ if has("kdialog") && buttons.len() <= 3 => {
            let mut cmd = Command::new("kdialog");
            cmd.args(kdialog_args(title, text, buttons));
            let (code, ..) = run(&mut cmd)?;
            Ok(kdialog_answer(code, buttons))
        }
        _ => Err(Error::Unavailable),
    }
}

/// Reads what a folder tool printed: one path, with no closing slash unless it's the root.
pub fn picked_folder(out: &str) -> Option<PathBuf> {
    let p = out.trim();
    if p.is_empty() {
        return None;
    }
    let trimmed = if p.len() > 1 { p.trim_end_matches('/') } else { p };
    Some(PathBuf::from(if trimmed.is_empty() { "/" } else { trimmed }))
}

/// Shows the system's own folder chooser: Finder (macOS), zenity or kdialog (Linux), a folder picker in PowerShell
/// (Windows). `Cancelled` when the person closes it. Tests never call this.
pub fn pick_folder(title: &str) -> Result<PathBuf, Error> {
    if headless() {
        return Err(Error::Unavailable);
    }
    let (code, out) = match std::env::consts::OS {
        "macos" => {
            let prompt = title.replace(['\\'], "").replace('"', "'");
            let mut cmd = Command::new("osascript");
            cmd.args(["-e", "activate", "-e", &format!("POSIX path of (choose folder with prompt \"{prompt}\")")]);
            let (code, out, err) = run(&mut cmd)?;
            if code != 0 {
                return Err(if err.contains("-128") { Error::Cancelled } else { Error::Unavailable });
            }
            (code, out)
        }
        "windows" => {
            let mut cmd = Command::new("powershell");
            cmd.args(["-NoProfile", "-NonInteractive", "-STA", "-Command", POWERSHELL_PICK])
                .env("WITTY_DIALOG_TEXT", title);
            let (code, out, _) = run(&mut cmd)?;
            (code, out)
        }
        _ if has("zenity") => {
            let mut cmd = Command::new("zenity");
            cmd.args(["--file-selection", "--directory", &format!("--title={title}")]);
            let (code, out, _) = run(&mut cmd)?;
            (code, out)
        }
        _ if has("kdialog") => {
            let home = std::env::var("HOME").unwrap_or_default();
            let mut cmd = Command::new("kdialog");
            cmd.args(["--title", title, "--getexistingdirectory", &home]);
            let (code, out, _) = run(&mut cmd)?;
            (code, out)
        }
        _ => return Err(Error::Unavailable),
    };
    // Every tool but the Mac's: 1 means cancelled.
    match (code, picked_folder(&out)) {
        (0, Some(p)) => Ok(p),
        (1, _) | (0, None) => Err(Error::Cancelled),
        _ => Err(Error::Unavailable),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const THREE: [&str; 3] = ["Open WittyMediaServer", "Start another server…", "Exit"];

    #[test]
    fn osascript_gets_buttons_reversed_and_quoted() {
        let args = osascript_args("Running", "It's at \"here\"", &THREE);
        let line = args.last().unwrap();
        assert!(line.contains(r#"buttons {"Exit", "Start another server…", "Open WittyMediaServer"}"#), "{line}");
        assert!(line.contains(r#"default button "Open WittyMediaServer""#));
        assert!(line.contains(r#"cancel button "Exit""#));
        assert!(line.contains(r#"It's at \"here\""#));
        assert!(!osascript_args("", "x", &["OK"]).last().unwrap().contains("cancel button"));
    }

    #[test]
    fn osascript_answers_are_read_by_label() {
        assert_eq!(osascript_answer("button returned:Start another server…\n", &THREE), Some(1));
        assert_eq!(osascript_answer("button returned:Open WittyMediaServer", &THREE), Some(0));
        assert_eq!(osascript_answer("button returned:Something else", &THREE), None);
        assert_eq!(osascript_answer("", &THREE), None);
    }

    #[test]
    fn zenity_gets_ok_cancel_and_extra_buttons_and_safe_text() {
        let args = zenity_args("A <b>", "x & y", &THREE).join("|");
        for want in [
            "--question",
            "--ok-label=Open WittyMediaServer",
            "--cancel-label=Exit",
            "--extra-button=Start another server…",
            "A &lt;b&gt;",
            "x &amp; y",
        ] {
            assert!(args.contains(want), "{args} lacks {want}");
        }
        assert_eq!(zenity_args("", "x", &["OK"])[0], "--info");
        for (code, out, want) in
            [(0, "", Some(0)), (1, "Start another server…\n", Some(1)), (1, "", Some(2)), (5, "", None), (-1, "", None)]
        {
            assert_eq!(zenity_answer(code, out, &THREE), want, "{code} {out:?}");
        }
    }

    #[test]
    fn kdialog_uses_yes_no_cancel() {
        let a = kdialog_args("T", "x", &THREE).join("|");
        assert!(a.contains("--yesnocancel") && a.contains("--no-label|Start another server…"), "{a}");
        assert_eq!(kdialog_args("", "x", &THREE[..2])[2], "--yesno");
        assert_eq!(kdialog_args("", "x", &THREE[..1])[2], "--msgbox");
        for (code, want) in [(0, Some(0)), (1, Some(1)), (2, Some(2)), (3, None)] {
            assert_eq!(kdialog_answer(code, &THREE), want);
        }
    }

    #[test]
    fn headless_follows_what_the_process_can_see() {
        let desk = Surroundings { display: true, ..Surroundings::default() };
        assert!(!desk.headless("linux"));
        assert!(Surroundings::default().headless("linux"), "no display");
        assert!(!Surroundings::default().headless("macos") && !Surroundings::default().headless("windows"));
        assert!(Surroundings { ssh_only: true, ..Surroundings::default() }.headless("macos"));
        assert!(Surroundings { services_session: true, ..Surroundings::default() }.headless("windows"));
        for s in [
            Surroundings { told_no_browser: true, display: true, ..Surroundings::default() },
            Surroundings { docker_file: true, display: true, ..Surroundings::default() },
            Surroundings { container_variable: true, display: true, ..Surroundings::default() },
        ] {
            assert!(s.headless("linux") && s.headless("macos") && s.headless("windows"));
        }
    }

    #[test]
    fn each_system_opens_things_its_own_way() {
        assert_eq!(opener("macos").0, "open");
        assert_eq!(opener("linux").0, "xdg-open");
        assert_eq!(opener("freebsd").0, "xdg-open");
        assert_eq!(opener("windows"), ("rundll32", &["url.dll,FileProtocolHandler"][..]));
    }

    #[test]
    fn a_picked_folder_loses_its_closing_slash_but_the_root_stays() {
        assert_eq!(picked_folder("/Users/me/Media/\n"), Some(PathBuf::from("/Users/me/Media")));
        assert_eq!(picked_folder("/"), Some(PathBuf::from("/")));
        assert_eq!(picked_folder("  \n"), None);
    }

    #[test]
    fn the_powershell_scripts_take_words_from_the_environment() {
        for script in [POWERSHELL_ASK, POWERSHELL_PICK] {
            assert!(script.contains("$env:WITTY_DIALOG_TEXT"));
        }
        assert!(POWERSHELL_ASK.contains("$env:WITTY_DIALOG_BUTTONS"));
    }

    #[test]
    fn asking_with_no_buttons_is_unavailable() {
        assert_eq!(ask("t", "x", &[]), Err(Error::Unavailable));
    }
}
