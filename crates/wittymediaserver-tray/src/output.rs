// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The file the server's own output goes to while the tray app runs it. It starts over in a second file at a size,
//! so a server that runs for months can't fill the disk with it: at most twice the limit is ever kept.

use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

/// The size at which the file starts over.
pub const LIMIT: u64 = 20 << 20;

struct Open {
    file: Option<File>,
    size: u64,
}

/// A log file that rolls over at a size. Cheap to share between the two readers of the server's output.
pub struct ServerOutput {
    path: PathBuf,
    limit: u64,
    inner: Mutex<Open>,
}

fn open(path: &Path) -> io::Result<(File, u64)> {
    let file = OpenOptions::new().create(true).append(true).open(path)?;
    let size = file.metadata().map(|m| m.len()).unwrap_or(0);
    Ok((file, size))
}

impl ServerOutput {
    /// Opens the file, making its folder if need be.
    pub fn open(path: &Path, limit: u64) -> io::Result<ServerOutput> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let (file, size) = open(path)?;
        Ok(ServerOutput { path: path.to_owned(), limit, inner: Mutex::new(Open { file: Some(file), size }) })
    }

    /// The file's path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Adds bytes. What the server says isn't worth stopping it for, so a failure to write is not reported.
    pub fn write(&self, bytes: &[u8]) {
        let Ok(mut inner) = self.inner.lock() else { return };
        if inner.size + bytes.len() as u64 > self.limit && inner.file.is_some() {
            inner.file = None;
            let mut old = self.path.clone().into_os_string();
            old.push(".1");
            let _ = std::fs::rename(&self.path, old);
        }
        if inner.file.is_none() {
            match open(&self.path) {
                Ok((file, size)) => (inner.file, inner.size) = (Some(file), size),
                Err(_) => return,
            }
        }
        if let Some(file) = inner.file.as_mut()
            && file.write_all(bytes).is_ok()
        {
            inner.size += bytes.len() as u64;
        }
    }

    /// Copies everything a reader gives, until it ends.
    pub fn copy_from<R: Read>(&self, mut reader: R) {
        let mut buf = [0u8; 8192];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            self.write(&buf[..n]);
        }
    }
}

/// The last thing the server said, for the status line: from the end of its log, skipping the app's own `---` lines,
/// and keeping what follows `msg=` or `"message":` when the line is a log record.
pub fn last_line(path: &Path) -> String {
    let Ok(mut file) = File::open(path) else { return "exited".into() };
    if file.metadata().is_ok_and(|m| m.len() > 8192) {
        let _ = file.seek(SeekFrom::End(-8192));
    }
    let mut text = String::new();
    let mut bytes = Vec::new();
    let _ = file.read_to_end(&mut bytes);
    text.push_str(&String::from_utf8_lossy(&bytes));
    let last = text.lines().map(str::trim).rfind(|l| !l.is_empty() && !l.starts_with("---")).unwrap_or("");
    let last = match last.find("msg=") {
        Some(i) => &last[i + 4..],
        None => last,
    };
    if let Ok(serde_json::Value::Object(record)) = serde_json::from_str::<serde_json::Value>(last)
        && let Some(message) = record
            .get("message")
            .or_else(|| record.get("fields").and_then(|f| f.get("message")))
            .and_then(|m| m.as_str())
    {
        return message.to_owned();
    }
    if last.is_empty() { "exited".into() } else { last.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_starts_over_in_a_second_file_at_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("logs").join("console.log");
        let out = ServerOutput::open(&path, 10).unwrap();
        out.write(b"123456");
        out.write(b"789012");
        out.write(b"x");
        assert_eq!(std::fs::read(dir.path().join("logs").join("console.log.1")).unwrap(), b"123456");
        assert_eq!(std::fs::read(&path).unwrap(), b"789012x");
    }

    #[test]
    fn it_carries_on_after_a_restart_of_the_app() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("console.log");
        ServerOutput::open(&path, 1000).unwrap().write(b"one\n");
        let again = ServerOutput::open(&path, 1000).unwrap();
        again.copy_from(&b"two\n"[..]);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "one\ntwo\n");
    }

    #[test]
    fn the_last_line_is_what_the_server_said_last() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("console.log");
        assert_eq!(last_line(&path), "exited");
        std::fs::write(
            &path,
            "--- tray: starting x ---\nfirst\nlevel=ERROR msg=port in use\n\n--- tray: the server stopped ---\n",
        )
        .unwrap();
        assert_eq!(last_line(&path), "port in use");
        std::fs::write(&path, "{\"level\":\"ERROR\",\"message\":\"The server can't answer on 0.0.0.0:80\"}\n").unwrap();
        assert_eq!(last_line(&path), "The server can't answer on 0.0.0.0:80");
        std::fs::write(&path, "--- only ours ---\n").unwrap();
        assert_eq!(last_line(&path), "exited");
    }
}
