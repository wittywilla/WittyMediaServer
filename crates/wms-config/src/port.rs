// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Choosing a port: what browsers refuse, what's free, and saving the choice in the config file.

use std::{net::SocketAddr, path::Path};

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
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let part = file.with_extension("toml.part");
    std::fs::write(&part, out)?;
    std::fs::rename(&part, file)
}
