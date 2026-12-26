// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Choosing a port: what browsers refuse, what's free, and saving the choice in the config file.

use std::{
    io::{Read, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
};

use crate::{DEFAULT_LISTEN, FILE_NAME, parse_listen};

/// The ports browsers refuse to open a page on, from the Fetch standard's list of bad ports.
const BAD_PORTS: [u16; 81] = [
    1, 7, 9, 11, 13, 15, 17, 19, 20, 21, 22, 23, 25, 37, 42, 43, 53, 69, 77, 79, 87, 95, 101, 102, 103, 104, 109, 110,
    111, 113, 115, 117, 119, 123, 135, 137, 139, 143, 161, 179, 389, 427, 465, 512, 513, 514, 515, 526, 530, 531, 532,
    540, 548, 554, 556, 563, 587, 601, 636, 989, 990, 993, 995, 1719, 1720, 1723, 2049, 3659, 4045, 4190, 5060, 5061,
    6000, 6566, 6665, 6666, 6667, 6668, 6669, 6679, 6697,
];

/// Why the server can't answer on a port.
#[derive(Debug, thiserror::Error)]
pub enum PortProblem {
    /// Port 0, which means "any".
    #[error("There's no port 0. Choose one from 1 to 65535.")]
    Zero,
    /// One browsers won't open a page on.
    #[error("Browsers refuse that port. Choose another, such as 9797 or one from 1024 up.")]
    Refused,
    /// Something else answers there.
    #[error("That port is in use: something else on this computer answers there. Choose another.")]
    InUse,
    /// The system keeps it for its administrator.
    #[error(
        "This computer keeps that port for itself. Ports below 1024 usually need the administrator. Choose one from 1024 up."
    )]
    Kept,
    /// Anything else.
    #[error("The server can't answer on that port: {0}")]
    Other(std::io::Error),
}

impl PortProblem {
    /// A few words for a heading.
    pub fn title(&self) -> &'static str {
        match self {
            PortProblem::Zero => "There's no port 0",
            PortProblem::Refused => "Browsers refuse that port",
            PortProblem::InUse => "That port is in use",
            PortProblem::Kept => "This computer keeps that port for itself",
            PortProblem::Other(_) => "The server can't answer on that port",
        }
    }
}

/// Whether the server could answer on `port`, at `address`'s address: one browsers open, and free now.
pub fn check_port(address: SocketAddr, port: u16) -> Result<(), PortProblem> {
    if port == 0 {
        return Err(PortProblem::Zero);
    }
    if BAD_PORTS.contains(&port) {
        return Err(PortProblem::Refused);
    }
    match std::net::TcpListener::bind(SocketAddr::new(address.ip(), port)) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => Err(PortProblem::InUse),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Err(PortProblem::Kept),
        Err(e) => Err(PortProblem::Other(e)),
    }
}

/// Puts a port in the config file, for the next start, on the address it had. The rest of the file stays as it was,
/// comments too. It's written whole, then moved into place, so it's never left half written.
pub fn save_port(file: &Path, address: SocketAddr, port: u16) -> std::io::Result<()> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    save_text(file, &text, address, port)
}

/// Writes `text` to `file` with its `listen` line set, or put first.
fn save_text(file: &Path, text: &str, address: SocketAddr, port: u16) -> std::io::Result<()> {
    let line = format!("listen = \"{}\"", SocketAddr::new(address.ip(), port));
    let is_listen =
        |l: &str| l.trim_start().strip_prefix("listen").is_some_and(|rest| rest.trim_start().starts_with('='));
    let mut lines: Vec<&str> = text.lines().collect();
    match lines.iter().position(|l| is_listen(l)) {
        Some(i) => lines[i] = &line,
        // First, before any table, where a key at the top of the file has to be.
        None => lines.insert(0, &line),
    }
    let mut out = lines.join("\n");
    out.push('\n');
    replace(file, &out)
}

/// Writes a new file beside `file` and moves it into place. The new one is made from nothing, so a link somebody put
/// in its name is removed rather than written through.
fn replace(file: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let part = file.with_extension("toml.part");
    match std::fs::remove_file(&part) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    std::fs::OpenOptions::new().write(true).create_new(true).open(&part)?.write_all(text.as_bytes())?;
    std::fs::rename(&part, file)
}

/// Why a port couldn't be saved in the data folder.
#[derive(Debug, thiserror::Error)]
pub enum InDataError {
    /// The config file is a link, or something else that isn't a file of its own.
    #[error("{0} is a link or isn't an ordinary file, so it was left alone. Remove it, then choose the port again.")]
    NotAFile(PathBuf),
    /// It couldn't be read or written.
    #[error("The file {path} couldn't be read or written: {source}")]
    File {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        source: std::io::Error,
    },
    /// The file, or the address in it, is wrong.
    #[error(transparent)]
    Config(#[from] crate::Error),
    /// The port can't be used.
    #[error(transparent)]
    Port(#[from] PortProblem),
}

/// Saves a port in the data folder's config file, for an installer: it runs as an administrator, so nothing of its
/// own account is read, and a link the service's account put in the file's place is not followed. Returns the file.
pub fn save_port_in_data(data_dir: &Path, port: u16) -> Result<PathBuf, InDataError> {
    let file = data_dir.join(FILE_NAME);
    let failed = |source| InDataError::File { path: file.clone(), source };
    let text = read_own(&file)?;
    let listen = match &text {
        Some(text) => crate::listen_in(&file, text)?,
        None => None,
    };
    let address = parse_listen(listen.as_deref().unwrap_or(DEFAULT_LISTEN))?;
    // The port it's on now may be busy with the server itself.
    if port != address.port() {
        check_port(address, port)?;
    }
    save_text(&file, text.as_deref().unwrap_or(""), address, port).map_err(failed)?;
    Ok(file)
}

/// The text of a file that is the folder's own: not a link to somewhere else, and not a second name for a file
/// elsewhere. None when there's no file.
fn read_own(file: &Path) -> Result<Option<String>, InDataError> {
    let failed = |source| InDataError::File { path: file.to_owned(), source };
    let found = match std::fs::symlink_metadata(file) {
        Ok(found) => found,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(failed(e)),
    };
    if !found.is_file() {
        return Err(InDataError::NotAFile(file.to_owned()));
    }
    let mut open = std::fs::File::open(file).map_err(failed)?;
    // What was opened has to be what was looked at, or it was swapped in between.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let opened = open.metadata().map_err(failed)?;
        if (opened.dev(), opened.ino()) != (found.dev(), found.ino()) || opened.nlink() > 1 {
            return Err(InDataError::NotAFile(file.to_owned()));
        }
    }
    let mut text = String::new();
    open.read_to_string(&mut text).map_err(failed)?;
    Ok(Some(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A port nothing answers on just now, another one each time. Below those the system hands out for connections, so
    /// that no program on a busy computer is given it before the test uses it.
    fn free_port() -> u16 {
        use std::sync::atomic::{AtomicU16, Ordering};
        static NEXT: AtomicU16 = AtomicU16::new(0);
        let start = (std::process::id() % 9000) as u16;
        loop {
            let port = 20_000 + (start + NEXT.fetch_add(1, Ordering::Relaxed)) % 10_000;
            if !BAD_PORTS.contains(&port) && std::net::TcpListener::bind(("::", port)).is_ok() {
                return port;
            }
        }
    }

    #[test]
    fn the_port_goes_in_the_data_folder_and_the_rest_of_the_file_stays() {
        let dir = tempfile::tempdir().expect("folder");
        let data = dir.path().join("data");
        let port = free_port();
        let file = save_port_in_data(&data, port).expect("a new file");
        assert_eq!(file, data.join(FILE_NAME));
        assert_eq!(std::fs::read_to_string(&file).expect("read"), format!("listen = \"[::]:{port}\"\n"));
        std::fs::write(&file, "# mine\nlisten = \"127.0.0.1:1234\"\nlog-level = \"debug\"\n").expect("write");
        let port = free_port();
        save_port_in_data(&data, port).expect("saved");
        assert_eq!(
            std::fs::read_to_string(&file).expect("read"),
            format!("# mine\nlisten = \"127.0.0.1:{port}\"\nlog-level = \"debug\"\n")
        );
    }

    #[test]
    fn a_bad_port_or_file_changes_nothing() {
        let dir = tempfile::tempdir().expect("folder");
        assert!(matches!(save_port_in_data(dir.path(), 0), Err(InDataError::Port(PortProblem::Zero))));
        assert!(matches!(save_port_in_data(dir.path(), 25), Err(InDataError::Port(PortProblem::Refused))));
        assert!(!dir.path().join(FILE_NAME).exists());
        std::fs::write(dir.path().join(FILE_NAME), "not toml [").expect("write");
        assert!(matches!(save_port_in_data(dir.path(), free_port()), Err(InDataError::Config(_))));
        assert_eq!(std::fs::read_to_string(dir.path().join(FILE_NAME)).expect("read"), "not toml [");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_the_files_place_is_not_followed() {
        let dir = tempfile::tempdir().expect("folder");
        let data = dir.path().join("data");
        std::fs::create_dir(&data).expect("folder");
        let outside = dir.path().join("outside");
        std::fs::write(&outside, "# not ours\n").expect("write");
        let file = data.join(FILE_NAME);
        // A symbolic link, one that leads nowhere, and a second name for a file elsewhere.
        std::os::unix::fs::symlink(&outside, &file).expect("link");
        assert!(matches!(save_port_in_data(&data, free_port()), Err(InDataError::NotAFile(_))));
        std::fs::remove_file(&file).expect("remove");
        std::os::unix::fs::symlink(dir.path().join("nowhere"), &file).expect("link");
        assert!(matches!(save_port_in_data(&data, free_port()), Err(InDataError::NotAFile(_))));
        assert!(!dir.path().join("nowhere").exists());
        std::fs::remove_file(&file).expect("remove");
        std::fs::hard_link(&outside, &file).expect("link");
        assert!(matches!(save_port_in_data(&data, free_port()), Err(InDataError::NotAFile(_))));
        std::fs::remove_file(&file).expect("remove");
        // A link where the new file is written first is removed, not written through.
        std::os::unix::fs::symlink(&outside, data.join("config.toml.part")).expect("link");
        save_port_in_data(&data, free_port()).expect("saved");
        assert_eq!(std::fs::read_to_string(&outside).expect("read"), "# not ours\n");
        assert!(std::fs::symlink_metadata(&file).expect("there").is_file());
    }
}
