// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What's running, and who has a port. The system's own tools answer the second, each with a time limit; none needs
//! administrator rights, and what they can't say is simply left out.

use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use super::data::is_session_dir;

/// A running program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ProcInfo {
    pub pid: u32,
    pub exe: String,
    pub cmdline: String,
}

/// A process proven to be this server's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedProcess {
    pub pid: u32,
    pub exe: String,
    /// The folder that proves it's ours.
    pub root: PathBuf,
}

/// Every program running that this account can see, except this one.
pub(super) fn list_processes() -> Vec<ProcInfo> {
    let Ok(mut sys) = System::new() else { return Vec::new() };
    let kind = ProcessRefreshKind::nothing().with_exe(UpdateKind::Always).with_cmd(UpdateKind::Always);
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
    let me = std::process::id();
    sys.processes()
        .iter()
        .filter(|(pid, _)| pid.as_u32() != me)
        .filter_map(|(pid, p)| {
            let exe = p.exe()?.to_string_lossy().into_owned();
            let cmdline = p.cmd().iter().map(|a| a.to_string_lossy()).collect::<Vec<_>>().join(" ");
            Some(ProcInfo { pid: pid.as_u32(), exe, cmdline })
        })
        .collect()
}

/// Ends a process, if it is still the program it was. Answers whether it was ended.
pub(super) fn end_process(pid: u32, exe: &str) -> bool {
    let Ok(mut sys) = System::new() else { return false };
    let kind = ProcessRefreshKind::nothing().with_exe(UpdateKind::Always);
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
    sys.processes()
        .iter()
        .find(|(p, _)| p.as_u32() == pid)
        .is_some_and(|(_, p)| p.exe().is_some_and(|e| e.to_string_lossy() == exe) && p.kill())
}

/// Whether `path` is `dir` or inside it. Case counts only where the system's does.
pub(super) fn path_inside(path: &str, dir: &Path) -> bool {
    if path.is_empty() || dir.as_os_str().is_empty() {
        return false;
    }
    let (a, b) = (same_path(Path::new(path)), same_path(dir));
    Path::new(&a).starts_with(Path::new(&b))
}

/// A path as one comparable word: the same place however it was written.
pub(super) fn same_path(p: &Path) -> String {
    let s: String = p.components().collect::<PathBuf>().to_string_lossy().into_owned();
    if cfg!(any(windows, target_os = "macos")) { s.to_lowercase() } else { s }
}

/// Processes running a program out of this folder.
pub(super) fn helpers_of(list: &[ProcInfo], dir: &Path) -> Vec<OwnedProcess> {
    list.iter()
        .filter(|p| path_inside(&p.exe, dir))
        .map(|p| OwnedProcess { pid: p.pid, exe: p.exe.clone(), root: dir.to_path_buf() })
        .collect()
}

/// Finds FFmpeg processes that are provably working for this server: their command line names a stream's folder in
/// its conversion folder. That folder is the owner's choice and could be anywhere, so an FFmpeg that merely mentions
/// it isn't enough.
pub(super) fn ffmpegs_of(list: &[ProcInfo], transcode: &Path) -> Vec<OwnedProcess> {
    let prefix = transcode.to_string_lossy().trim_end_matches(['/', '\\']).to_string();
    if prefix.is_empty() {
        return vec![];
    }
    let mut out = vec![];
    for p in list {
        let base = Path::new(&p.exe).file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        if base != "ffmpeg" && base != "ffmpeg.exe" {
            continue;
        }
        let mut rest = p.cmdline.as_str();
        while let Some(i) = rest.find(&prefix) {
            rest = &rest[i + prefix.len()..];
            if !rest.starts_with(['/', '\\']) {
                continue;
            }
            let seg = &rest[1..];
            let seg = seg.split(['/', '\\', ' ', '"', '\'']).next().unwrap_or("");
            if is_session_dir(seg) {
                out.push(OwnedProcess { pid: p.pid, exe: p.exe.clone(), root: transcode.join(seg) });
                break;
            }
        }
    }
    out
}

/// Runs a system tool and answers its output, giving up after `limit`. A hung tool must never hang the doctor.
pub(super) fn tool_output(name: &str, args: &[&str], limit: Duration) -> Option<String> {
    let mut command = Command::new(name);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let child = command.spawn().ok()?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(child.wait_with_output());
    });
    let out = rx.recv_timeout(limit).ok()?.ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Who is listening on a port, as well as the system will say.
pub(super) fn port_owner(port: u16) -> String {
    let p = port.to_string();
    let limit = Duration::from_secs(15);
    if cfg!(windows) {
        let Some(text) = tool_output("netstat", &["-ano", "-p", "TCP"], limit) else { return String::new() };
        for line in text.lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() >= 5 && f[1].ends_with(&format!(":{p}")) && f[3].eq_ignore_ascii_case("LISTENING") {
                let Ok(pid) = f[4].parse::<u32>() else { return String::new() };
                if let Some(x) = list_processes().iter().find(|x| x.pid == pid) {
                    let name =
                        Path::new(&x.exe).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    return format!("{name}, process {pid}");
                }
                return format!("process {pid}");
            }
        }
    } else if cfg!(target_os = "linux") {
        if let Some(text) = tool_output("ss", &["-H", "-ltnp", "sport", "=", &format!(":{p}")], limit)
            && let Some(i) = text.find("users:")
        {
            return text[i..].trim().to_string();
        }
    } else if let Some(text) = tool_output("lsof", &["-nP", &format!("-iTCP:{p}"), "-sTCP:LISTEN"], limit)
        && let Some(line) = text.lines().nth(1)
    {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() >= 2 {
            return format!("{}, process {}", f[0], f[1]);
        }
    }
    String::new()
}

/// Asks whatever is on the port on this machine whether it's a server of ours. It only ever looks at this machine,
/// and sends nothing but the request. Answers which run of a server it is, if it is one: `instance.json` in that
/// server's data folder has the same.
pub(super) fn who_answers(port: u16) -> Option<String> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    s.set_write_timeout(Some(Duration::from_secs(3))).ok()?;
    s.write_all(
        format!("GET /api/v2/health HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").as_bytes(),
    )
    .ok()?;
    let mut body = Vec::new();
    s.take(64 << 10).read_to_end(&mut body).ok()?;
    let text = String::from_utf8_lossy(&body);
    let json = text.split_once("\r\n\r\n")?.1;
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    v.get("ok")?.as_bool()?;
    Some(v.get("instance")?.as_str()?.to_owned())
}
