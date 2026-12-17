// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Windows' Smart App Control: whether it is on, whether the programs and libraries about to be installed are
//! signed so that it would let them run, and how to say so when it blocks one. On other systems it has nothing
//! to say.
//!
//! Smart App Control lets a program or library load only if Microsoft's reputation service knows it, or it is
//! signed by a publisher Windows trusts. There is no exception for one program, and once turned off it cannot
//! be turned on again without reinstalling Windows, so nothing here ever suggests turning it off.

use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::machine::exec;

/// Smart App Control's states, as Windows Security names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Not checking programs.
    Off,
    /// Blocking programs it does not trust.
    On,
    /// Watching, not blocking yet: it turns itself on or off later.
    Evaluation,
}

impl State {
    /// The state in words for a person.
    pub fn words(self) -> &'static str {
        match self {
            Self::On => "On",
            Self::Evaluation => {
                "Evaluation: Windows is watching which programs run, and will turn it on or off by itself"
            }
            Self::Off => "Off",
        }
    }
}

/// The registry key and value where Windows keeps the state: 0 off, 1 on, 2 evaluation.
pub const POLICY_KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\CI\Policy";
/// The registry value that holds the state.
pub const POLICY_VALUE: &str = "VerifiedAndReputablePolicyState";

/// Smart App Control's state on this computer, `None` where there is no such thing (not Windows, or a Windows
/// without it).
pub fn state() -> Option<State> {
    if !cfg!(windows) {
        return None;
    }
    let out = exec::run("reg", &["query", POLICY_KEY, "/v", POLICY_VALUE], Duration::from_secs(10)).ok()?;
    out.success.then(|| parse_state(&out.stdout)).flatten()
}

/// Reads the state from the text `reg query ... /v VerifiedAndReputablePolicyState` prints.
pub fn parse_state(text: &str) -> Option<State> {
    let line = text.lines().find(|l| l.contains(POLICY_VALUE))?;
    let value = line.split_whitespace().last()?;
    let n = match value.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
        None => value.parse().ok()?,
    };
    match n {
        0 => Some(State::Off),
        1 => Some(State::On),
        2 => Some(State::Evaluation),
        _ => None,
    }
}

/// True when the file is a Windows program or library, judged by its first bytes rather than its name, so a
/// renamed library is not missed.
pub fn is_pe(path: &Path) -> bool {
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    let mut head = [0u8; 64];
    if f.read_exact(&mut head).is_err() || &head[..2] != b"MZ" {
        return false;
    }
    let off = u64::from(u32::from_le_bytes([head[0x3c], head[0x3d], head[0x3e], head[0x3f]]));
    if !(64..=(1 << 20)).contains(&off) {
        return false;
    }
    use std::io::{Seek, SeekFrom};
    let mut sig = [0u8; 4];
    f.seek(SeekFrom::Start(off)).is_ok() && f.read_exact(&mut sig).is_ok() && &sig == b"PE\0\0"
}

/// Why programs could not be listed or checked.
#[derive(Debug, thiserror::Error)]
pub enum CheckError {
    /// A folder or file could not be read.
    #[error("checking the signatures of {0}: {1}")]
    Read(String, std::io::Error),
    /// Windows' own check could not be run.
    #[error("Windows' signature check could not be run: {0}")]
    Verify(String),
    /// Smart App Control would block a file.
    #[error(transparent)]
    Blocked(#[from] Blocked),
}

/// Lists the Windows programs and libraries under `dir` (or `dir` itself, if it is a file) that Windows' own
/// check does not find signed by a publisher it trusts, as paths relative to `dir` with forward slashes.
/// Elsewhere it lists nothing.
pub fn unsigned(dir: &Path) -> Result<Vec<String>, CheckError> {
    if !cfg!(windows) {
        return Ok(Vec::new());
    }
    unsigned_with(dir, &verify_signatures)
}

/// Says which of the given program files are not validly signed.
pub type Checker<'a> = dyn Fn(&[PathBuf]) -> Result<HashSet<PathBuf>, CheckError> + 'a;

/// [`unsigned`] with the checker given: `check` gets the program files and says which are not signed.
pub fn unsigned_with(dir: &Path, check: &Checker<'_>) -> Result<Vec<String>, CheckError> {
    let mut programs = Vec::new();
    collect_programs(dir, &mut programs).map_err(|e| CheckError::Read(dir.display().to_string(), e))?;
    if programs.is_empty() {
        return Ok(Vec::new());
    }
    let bad = check(&programs)?;
    let mut out: Vec<String> = programs
        .iter()
        .filter(|p| bad.contains(*p))
        .map(|p| match p.strip_prefix(dir) {
            Ok(rel) if !rel.as_os_str().is_empty() => rel.to_string_lossy().replace('\\', "/"),
            _ => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        })
        .collect();
    out.sort();
    Ok(out)
}

fn collect_programs(path: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(path)?;
    if meta.is_dir() {
        for e in std::fs::read_dir(path)? {
            collect_programs(&e?.path(), out)?;
        }
    } else if meta.is_file() && is_pe(path) {
        out.push(path.to_path_buf());
    }
    Ok(())
}

/// Asks Windows (PowerShell's `Get-AuthenticodeSignature`) which of these files are not validly signed.
fn verify_signatures(files: &[PathBuf]) -> Result<HashSet<PathBuf>, CheckError> {
    let script = "$ErrorActionPreference='SilentlyContinue';[Console]::InputEncoding=[Text.Encoding]::UTF8;[Console]::OutputEncoding=[Text.Encoding]::UTF8;foreach($p in @($input)){$s=Get-AuthenticodeSignature -LiteralPath $p;\"$($s.Status)`t$p\"}";
    let input: String = files.iter().map(|f| format!("{}\n", f.display())).collect();
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script]);
    let out = exec::run_with_input(&mut cmd, "PowerShell", Some(&input), Duration::from_secs(120))
        .map_err(|e| CheckError::Verify(e.to_string()))?;
    Ok(parse_signature_lines(&out.stdout))
}

/// Reads PowerShell's `Status<TAB>path` lines into the paths whose status is anything but `Valid`.
pub fn parse_signature_lines(text: &str) -> HashSet<PathBuf> {
    text.lines()
        .filter_map(|l| l.trim_end_matches('\r').split_once('\t'))
        .filter(|(status, _)| *status != "Valid")
        .map(|(_, p)| PathBuf::from(p))
        .collect()
}

/// The answer when Smart App Control would block, or has blocked, a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocked {
    /// What the files belong to: "this module", "this core".
    pub what: String,
    /// The files it would block, or did.
    pub files: Vec<String>,
    /// Windows refused to start it, rather than this being a check before installing.
    pub ran: bool,
    /// What to do instead.
    pub fix: String,
}

impl std::fmt::Display for Blocked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let shown = &self.files[..self.files.len().min(3)];
        let mut names = shown.join(", ");
        if self.files.len() > 3 {
            names.push_str(&format!(" and {} more", self.files.len() - 3));
        }
        if self.ran {
            write!(f, "Windows' Smart App Control blocked {names}: it isn't signed by a publisher Windows trusts.")?;
        } else {
            let (verb, it) = if self.files.len() > 1 { ("aren't", "them") } else { ("isn't", "it") };
            write!(
                f,
                "Windows' Smart App Control is on, and {names} in {} {verb} signed by a publisher Windows trusts, so Windows would block {it}. Nothing was installed.",
                self.what
            )?;
        }
        if !self.fix.is_empty() {
            write!(f, " {}", self.fix)?;
        }
        write!(
            f,
            " Turning Smart App Control off isn't the answer: Windows can't turn it back on without being reinstalled. Help, Troubleshooting, Smart App Control has more."
        )
    }
}

impl std::error::Error for Blocked {}

/// Answers before files are installed: [`Blocked`] when Smart App Control is on and any program or library under
/// `dir` is not signed. While Smart App Control is only in evaluation it blocks nothing, so neither does this.
pub fn check_install(dir: &Path, what: &str, fix: &str) -> Result<(), CheckError> {
    check_install_with(state(), dir, what, fix, &|d| unsigned(d))
}

/// [`check_install`] with the state and the listing of unsigned files given.
pub fn check_install_with(
    state: Option<State>,
    dir: &Path,
    what: &str,
    fix: &str,
    list: &dyn Fn(&Path) -> Result<Vec<String>, CheckError>,
) -> Result<(), CheckError> {
    if state != Some(State::On) {
        return Ok(());
    }
    let files = list(dir)?;
    if files.is_empty() {
        return Ok(());
    }
    Err(Blocked { what: what.to_string(), files, ran: false, fix: fix.to_string() }.into())
}

/// Windows' answers when application control refuses a file: 4551 is what starting a program blocked by Smart App
/// Control returns; the reputation answers are its other ways of saying no.
pub const POLICY_ERRORS: [i32; 7] = [4551, 4553, 4554, 4556, 4580, 4581, 4582];

/// True when this Windows error number is application control refusing a file.
pub fn policy_block_code(code: i32) -> bool {
    POLICY_ERRORS.contains(&code)
}

/// Turns a failure to start the program at `path` into [`Blocked`] when Windows refused it for its application
/// control policy, which is what Smart App Control does. Other errors give `None`.
pub fn explain(err: &std::io::Error, path: &Path, fix: &str) -> Option<Blocked> {
    if !cfg!(windows) {
        return None;
    }
    explain_code(err.raw_os_error(), path, fix)
}

/// [`explain`] for an error number, on any system.
pub fn explain_code(code: Option<i32>, path: &Path, fix: &str) -> Option<Blocked> {
    code.filter(|c| policy_block_code(*c)).map(|_| Blocked {
        what: String::new(),
        files: vec![path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()],
        ran: true,
        fix: fix.to_string(),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::unwrap_in_result)]
mod tests {
    use super::*;

    fn pe_bytes() -> Vec<u8> {
        let mut b = vec![0u8; 128];
        b[0] = b'M';
        b[1] = b'Z';
        b[0x3c] = 64;
        b[64..68].copy_from_slice(b"PE\0\0");
        b
    }

    #[test]
    fn is_pe() {
        let d = tempfile::tempdir().unwrap();
        let text = d.path().join("notes.dll");
        std::fs::write(&text, "MZ but not really a program, just words that go on for a while, and on and on and on")
            .unwrap();
        assert!(!super::is_pe(&text), "a text file named .dll was taken for a program");
        let renamed = d.path().join("helper.data");
        std::fs::write(&renamed, pe_bytes()).unwrap();
        assert!(super::is_pe(&renamed), "a renamed library is still one");
        assert!(!super::is_pe(&d.path().join("missing")));
        std::fs::write(d.path().join("short"), "MZ").unwrap();
        assert!(!super::is_pe(&d.path().join("short")));
    }

    #[test]
    fn unsigned_lists_the_programs_that_fail_the_check() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("bin")).unwrap();
        std::fs::write(d.path().join("bin/helper.data"), pe_bytes()).unwrap();
        std::fs::write(d.path().join("bin/signed.dll"), pe_bytes()).unwrap();
        std::fs::write(d.path().join("readme.txt"), "words").unwrap();
        let signed = d.path().join("bin/signed.dll");
        let got = unsigned_with(d.path(), &|files| {
            assert_eq!(files.len(), 2, "only programs are checked");
            Ok(files.iter().filter(|f| **f != signed).cloned().collect())
        })
        .unwrap();
        assert_eq!(got, vec!["bin/helper.data"]);
        // A single file is named by its own name.
        let one = d.path().join("bin/helper.data");
        assert_eq!(unsigned_with(&one, &|f| Ok(f.iter().cloned().collect())).unwrap(), vec!["helper.data"]);
        // Where there is nothing to check, nothing is listed.
        if !cfg!(windows) {
            assert!(unsigned(d.path()).unwrap().is_empty());
        }
    }

    #[test]
    fn unsigned_with_nothing_to_check_asks_nobody() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "x").unwrap();
        assert!(unsigned_with(d.path(), &|_| panic!("asked")).unwrap().is_empty());
    }

    #[test]
    fn check_install_refuses_only_when_it_is_on() {
        let d = tempfile::tempdir().unwrap();
        let list = |_: &Path| Ok(vec!["bin/helper.data".to_string()]);
        match check_install_with(Some(State::On), d.path(), "this module", "Ask its publisher.", &list) {
            Err(CheckError::Blocked(b)) => assert!(b.files[0] == "bin/helper.data" && !b.ran),
            other => panic!("{other:?}"),
        }
        assert!(check_install_with(Some(State::Evaluation), d.path(), "this module", "", &list).is_ok());
        assert!(check_install_with(Some(State::Off), d.path(), "this module", "", &list).is_ok());
        assert!(check_install_with(None, d.path(), "this module", "", &list).is_ok());
        assert!(check_install_with(Some(State::On), d.path(), "x", "", &|_| Ok(vec![])).is_ok());
    }

    #[test]
    fn blocked_words() {
        let b = Blocked {
            what: "this module".into(),
            files: ["a.exe", "b.dll", "c.dll", "d.dll"].map(String::from).to_vec(),
            ran: false,
            fix: "Ask its publisher for a signed build.".into(),
        };
        let s = b.to_string();
        for want in [
            "Smart App Control is on",
            "a.exe, b.dll, c.dll and 1 more",
            "in this module",
            "Nothing was installed",
            "Ask its publisher",
            "can't turn it back on",
        ] {
            assert!(s.contains(want), "{s:?} is missing {want:?}");
        }
        let lower = s.to_lowercase();
        assert!(
            !lower.contains("turn it off") && !lower.contains("turn smart app control off"),
            "suggests turning it off"
        );
        let one = Blocked { files: vec!["x.dll".into()], ..b.clone() }.to_string();
        assert!(one.contains("isn't signed") && one.contains("block it."));
        let ran = Blocked { ran: true, ..b }.to_string();
        assert!(ran.contains("blocked a.exe") && !ran.contains("Nothing was installed"));
    }

    #[test]
    fn state_is_read_from_the_registry_text() {
        let reg = |v: &str| {
            format!(
                "\r\nHKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Control\\CI\\Policy\r\n    VerifiedAndReputablePolicyState    REG_DWORD    {v}\r\n\r\n"
            )
        };
        assert_eq!(parse_state(&reg("0x0")), Some(State::Off));
        assert_eq!(parse_state(&reg("0x1")), Some(State::On));
        assert_eq!(parse_state(&reg("0x2")), Some(State::Evaluation));
        assert_eq!(parse_state(&reg("0x7")), None);
        assert_eq!(parse_state("ERROR: The system was unable to find the specified registry key or value."), None);
        assert!(State::On.words() == "On" && State::Evaluation.words().contains("watching"));
        if !cfg!(windows) {
            assert_eq!(state(), None);
        }
    }

    #[test]
    fn policy_blocks_are_told_from_other_errors() {
        let b = explain_code(
            Some(4551),
            Path::new(r"C:\data\modules\wittydvd\bin\wittydvd.exe"),
            "Ask its publisher for a signed build.",
        );
        let b = b.expect("a 4551 is a block");
        assert!(b.files[0].ends_with("wittydvd.exe") || cfg!(not(windows)));
        assert!(b.ran);
        assert!(explain_code(Some(2), Path::new("x"), "").is_none());
        assert!(explain_code(None, Path::new("x"), "").is_none());
        assert!(policy_block_code(4580) && !policy_block_code(4552));
        let plain = std::io::Error::other("4551");
        assert!(explain(&plain, Path::new("x"), "").is_none());
    }

    #[test]
    fn signature_lines() {
        let bad = parse_signature_lines("Valid\tC:\\a.exe\r\nNotSigned\tC:\\b.dll\r\nHashMismatch\tC:\\c.dll\r\n");
        assert_eq!(bad.len(), 2);
        assert!(bad.contains(&PathBuf::from("C:\\b.dll")));
    }
}
