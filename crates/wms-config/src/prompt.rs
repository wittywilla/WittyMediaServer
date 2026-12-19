// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Asking for a password at a terminal without showing it. Every command that needs one uses this.

use std::io::{BufRead, Write};

/// Why a password couldn't be asked for.
#[derive(Debug, thiserror::Error)]
pub enum PromptError {
    /// What's typed here would show on the screen, so it isn't asked for.
    #[error(
        "This terminal can't hide what's typed, so it won't ask for a password here. Use --password-stdin to pipe it in instead."
    )]
    CantHide,
    /// The terminal failed.
    #[error("The password couldn't be read: {0}")]
    Io(#[from] std::io::Error),
}

/// Shows `question` on the screen (the error stream, so that a piped answer stays clean), then reads a line from the
/// terminal with what's typed hidden. The terminal is put back as it was, also when the program is interrupted.
/// Refused when the text would show.
pub fn prompt_password(question: &str) -> Result<String, PromptError> {
    let mut screen = std::io::stderr();
    write!(screen, "{question}")?;
    screen.flush()?;
    let line = read_hidden();
    // The Enter that was typed isn't echoed either.
    writeln!(screen)?;
    line
}

/// Reads one line from `input`, without its line ending.
pub fn read_line(input: &mut impl BufRead) -> std::io::Result<String> {
    let mut line = String::new();
    input.read_line(&mut line)?;
    Ok(line.trim_end_matches(['\r', '\n']).to_owned())
}

/// Unix: the shell turns echo off and puts it back on every way out, an interrupt included, so the terminal is never
/// left hiding what the person types afterwards. The password goes through a pipe, never a file or an argument.
#[cfg(unix)]
fn read_hidden() -> Result<String, PromptError> {
    hidden_from(std::process::Stdio::inherit())
}

#[cfg(unix)]
fn hidden_from(input: std::process::Stdio) -> Result<String, PromptError> {
    use std::process::{Command, Stdio};
    const SCRIPT: &str = r#"old=$(stty -g) || exit 3
trap 'stty "$old"' EXIT
trap 'exit 130' INT TERM HUP
stty -echo || exit 3
IFS= read -r line
printf '%s' "$line""#;
    let out = Command::new("sh")
        .args(["-c", SCRIPT])
        .stdin(input)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .output()?;
    match out.status.code() {
        Some(0) => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
        Some(3) => Err(PromptError::CantHide),
        _ => Err(PromptError::Io(std::io::Error::new(std::io::ErrorKind::Interrupted, "it was interrupted"))),
    }
}

/// Windows: the console is told to stop echoing, and `rpassword` puts it back.
#[cfg(windows)]
fn read_hidden() -> Result<String, PromptError> {
    rpassword::read_password().map_err(|e| match e.kind() {
        std::io::ErrorKind::Other | std::io::ErrorKind::InvalidInput => PromptError::CantHide,
        _ => PromptError::Io(e),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_loses_its_ending() {
        let mut input = std::io::Cursor::new("secret\r\nnext\n");
        assert_eq!(read_line(&mut input).expect("a line"), "secret");
        assert_eq!(read_line(&mut input).expect("a line"), "next");
        assert_eq!(read_line(&mut input).expect("the end"), "");
    }

    /// With no terminal to hide on (a pipe, a service), the prompt is refused and reads nothing.
    #[cfg(unix)]
    #[test]
    fn without_a_terminal_it_refuses() {
        let refused = hidden_from(std::process::Stdio::null());
        assert!(matches!(refused, Err(PromptError::CantHide)), "{refused:?}");
    }
}
