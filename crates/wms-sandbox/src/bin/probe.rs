// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Does one thing, and says whether it could: the tests run it in the box.

use std::{io::Read, net, process::ExitCode};

fn main() -> ExitCode {
    wms_sandbox::run_if_asked();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["read", path] => std::fs::read(path).map(drop),
        ["list", path] => std::fs::read_dir(path).map(drop),
        ["write", path] => std::fs::write(path, "written"),
        ["copy", from, to] => std::fs::copy(from, to).map(drop),
        ["empty", path] => std::fs::OpenOptions::new().write(true).truncate(true).open(path).map(drop),
        ["remove", path] => std::fs::remove_file(path),
        ["run", program] => std::process::Command::new(program).arg("true").output().map(drop),
        ["connect", port] => net::TcpStream::connect(format!("127.0.0.1:{port}")).map(drop),
        ["listen", port] => net::TcpListener::bind(format!("127.0.0.1:{port}")).map(drop),
        ["packets", port] => net::UdpSocket::bind(format!("127.0.0.1:{port}")).map(drop),
        #[cfg(unix)]
        ["reach", path] => std::os::unix::net::UnixStream::connect(path).map(drop),
        #[cfg(unix)]
        ["answer", path] => std::os::unix::net::UnixListener::bind(path).map(drop),
        #[cfg(unix)]
        ["chmod", path] => {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o777))
        }
        #[cfg(unix)]
        ["signal", pid] => {
            let pid = pid.parse().ok().and_then(rustix::process::Pid::from_raw);
            pid.map_or(Err(std::io::ErrorKind::InvalidInput.into()), |p| {
                rustix::process::test_kill_process(p).map_err(Into::into)
            })
        }
        ["echo"] => std::io::stdin().read_to_string(&mut String::new()).map(drop),
        ["true"] => Ok(()),
        _ => return ExitCode::from(99),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}
