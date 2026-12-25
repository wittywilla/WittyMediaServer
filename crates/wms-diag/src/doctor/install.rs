// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The install checks: the config file, FFmpeg, the folders, disk space, the port, the firewall, programs left
//! running, and where the data folder lives.

use std::{
    fs,
    net::{IpAddr, SocketAddr, TcpStream},
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

use wms_words::counted;

use super::{
    Area, Check, DoctorEnv, FixContext, FixData, FixError, Issue, Safety, Severity, number,
    proc::{self, OwnedProcess},
    safety::backups_dir,
    size_words,
};

pub(super) fn checks() -> Vec<Check> {
    vec![
        Check {
            id: "config-file",
            area: Area::Install,
            title: "Is config.toml correct?",
            run: check_config_file,
            fix: None,
        },
        Check {
            id: "ffmpeg",
            area: Area::Install,
            title: "Is FFmpeg there, and does it run?",
            run: check_ffmpeg,
            fix: None,
        },
        Check {
            id: "folders",
            area: Area::Install,
            title: "Can the server use its folders?",
            run: check_folders,
            fix: Some(fix_folders),
        },
        Check {
            id: "disk-space",
            area: Area::Install,
            title: "Is there enough disk space?",
            run: check_disk_space,
            fix: None,
        },
        Check { id: "port", area: Area::Install, title: "Is the server's port free?", run: check_port, fix: None },
        Check {
            id: "firewall",
            area: Area::Install,
            title: "Will other devices be able to connect?",
            run: check_firewall,
            fix: None,
        },
        Check {
            id: "leftover-processes",
            area: Area::Install,
            title: "Is FFmpeg still running from a server that stopped?",
            run: check_leftover_ffmpeg,
            fix: Some(fix_processes),
        },
        Check {
            id: "layout",
            area: Area::Install,
            title: "Is the data folder in a safe place?",
            run: check_layout,
            fix: None,
        },
        Check {
            id: "smart-app-control",
            area: Area::Install,
            title: "Does Windows' Smart App Control let the modules run?",
            run: check_smart_app_control,
            fix: None,
        },
    ]
}

/// The state of Windows' Smart App Control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppControlState {
    /// It is off.
    Off,
    /// Windows is watching, and blocks nothing yet.
    Evaluation,
    /// It is on.
    On,
}

/// Windows' Smart App Control. `wms_diag::appcontrol` implements this on Windows and the program puts it in
/// [`DoctorEnv::app_control`]; elsewhere it stays unset and the check says nothing.
pub trait AppControl: Send + Sync {
    /// The state, or `None` when this isn't Windows or it can't be read.
    fn state(&self) -> Option<AppControlState>;
    /// The programs and libraries in a folder that aren't signed.
    fn unsigned(&self, dir: &Path) -> std::io::Result<Vec<String>>;
}

fn os() -> &'static str {
    std::env::consts::OS
}

// --------------------------------------------------------------- config.toml

fn check_config_file(env: &DoctorEnv) -> Vec<Issue> {
    let name = env.config_file.as_ref().map_or("config.toml".to_string(), |p| p.display().to_string());
    if let Some(error) = &env.config_error {
        return vec![
            Issue::new("config-file:bad", Severity::Problem, Safety::Manual, "config.toml can't be used, so the server won't start")
                .what(error.clone())
                .fix("Correct the file, or rename it to use the defaults.")
                .steps([
                    format!("Open {name} in a text editor. It's TOML: name = \"text\", one to a line."),
                    "Only the names in Help, Config file and folders, are allowed, so a misspelled one stops the server. Correct it or remove it.".into(),
                    "Or rename the file to config.toml.old, and the server starts with its defaults.".into(),
                ]),
        ];
    }
    let mut out = vec![];
    for (what, path) in [("ffmpeg", &env.ffmpeg), ("ffprobe", &env.ffprobe)] {
        let Some(path) = path else { continue };
        let path = if path.is_absolute() {
            path.clone()
        } else {
            env.config_file.as_ref().and_then(|f| f.parent()).unwrap_or(Path::new("")).join(path)
        };
        if !path.exists() {
            out.push(
                Issue::new(format!("config-file:{what}"), Severity::Problem, Safety::Manual, format!("The settings name a {what} that isn't there"))
                    .what(format!("{what} is set to {}, and there's no such file.", path.display()))
                    .fix(format!("Correct the path in {name}, or remove the setting."))
                    .steps([format!("Open {name} and correct or remove \"{what}\". Without it the server looks beside itself and on PATH.")]),
            );
        }
    }
    out
}

// --------------------------------------------------------------- FFmpeg

fn find_program(name: &str, beside: Option<&Path>, program: Option<&Path>) -> Option<PathBuf> {
    let exe = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    if let Some(dir) = beside.and_then(Path::parent) {
        let p = dir.join(&exe);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(dir) = program {
        let p = dir.join(&exe);
        if p.is_file() {
            return Some(p);
        }
    }
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(&exe)).find(|p| p.is_file())
}

fn check_ffmpeg(env: &DoctorEnv) -> Vec<Issue> {
    let why = ffmpeg_problem(env);
    let Some(why) = why else { return vec![] };
    vec![
        Issue::new("ffmpeg", Severity::Problem, Safety::Manual, "FFmpeg is missing or won't run")
            .what(format!("The server needs FFmpeg to start and to convert video. It says: {why}."))
            .fix("Install FFmpeg, or say where it is.")
            .steps(ffmpeg_steps()),
    ]
}

fn ffmpeg_problem(env: &DoctorEnv) -> Option<String> {
    let ffmpeg = match &env.ffmpeg {
        Some(p) if p.is_file() => p.clone(),
        Some(p) => return Some(format!("there's no file at {}", p.display())),
        None => match find_program("ffmpeg", None, env.program.as_deref()) {
            Some(p) => p,
            None => return Some("it isn't beside the server or on PATH".into()),
        },
    };
    let (tx, rx) = mpsc::channel();
    let path = ffmpeg.clone();
    std::thread::spawn(move || {
        let mut c = std::process::Command::new(&path);
        c.arg("-version").stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
        let _ = tx.send(c.output());
    });
    match rx.recv_timeout(Duration::from_secs(30)) {
        Err(_) => return Some("it started, and gave no answer for 30 seconds".into()),
        Ok(Err(e)) => return Some(format!("{} is there, and doesn't run: {e}", ffmpeg.display())),
        Ok(Ok(out)) if !out.status.success() || out.stdout.is_empty() => {
            return Some(format!("{} is there, and doesn't run", ffmpeg.display()));
        }
        Ok(Ok(_)) => {}
    }
    match &env.ffprobe {
        Some(p) if p.is_file() => None,
        Some(p) => Some(format!("FFmpeg is there, but ffprobe isn't at {}", p.display())),
        None if find_program("ffprobe", Some(&ffmpeg), env.program.as_deref()).is_some() => None,
        None => Some("FFmpeg is there, but ffprobe, which comes with it, isn't".into()),
    }
}

fn ffmpeg_steps() -> Vec<String> {
    let last = "If it's somewhere else, set WITTY_FFMPEG to its full path, or name it in config.toml. Then run wittymediaserver doctor again.".to_string();
    let how = match os() {
        "windows" => {
            "Reinstall WittyMediaServer, which brings its own copy; or install one: winget install Gyan.FFmpeg"
        }
        "macos" => "Install it with Homebrew: brew install ffmpeg",
        "linux" => {
            "Install it with your system's packages, such as: sudo apt install ffmpeg, or: sudo dnf install ffmpeg"
        }
        _ => "Install FFmpeg with your system's packages, such as: pkg install ffmpeg",
    };
    vec![how.into(), "Open a new terminal and check that this works: ffmpeg -version".into(), last]
}

// --------------------------------------------------------------- folders

fn try_write(dir: &Path) -> std::io::Result<()> {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    let path = dir.join(format!(".wms-doctor-{}-{nanos}", std::process::id()));
    fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
    fs::remove_file(path)
}

fn check_folders(env: &DoctorEnv) -> Vec<Issue> {
    let mut out = vec![];
    let mut missing: Vec<PathBuf> = vec![];
    let folders = [
        ("data", &env.data),
        ("cache", &env.cache),
        ("artwork", &env.images),
        ("converted video", &env.transcode),
        ("log", &env.log_dir),
    ];
    for (name, dir) in folders {
        if dir.as_os_str().is_empty() {
            continue;
        }
        match fs::metadata(dir) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => missing.push(dir.clone()),
            Err(e) => out.push(folder_denied(name, dir, &e)),
            Ok(m) if !m.is_dir() => {
                let key = name.split(' ').next().unwrap_or(name);
                out.push(
                    Issue::new(
                        format!("folders:{key}"),
                        Severity::Problem,
                        Safety::Manual,
                        format!("The {name} folder is a file"),
                    )
                    .what(format!("{} should be a folder, and it's a file.", dir.display()))
                    .fix("Move that file away, or choose another folder in config.toml.")
                    .steps([format!("Rename or move {}.", dir.display()), "Run wittymediaserver doctor again.".into()]),
                );
            }
            Ok(_) => {
                if let Err(e) = try_write(dir) {
                    out.push(folder_denied(name, dir, &e));
                }
            }
        }
    }
    if !missing.is_empty() {
        out.push(
            Issue::new("folders:missing", Severity::Warn, Safety::Safe, "Some of the server's folders are missing")
                .count(missing.len())
                .details(missing.iter().map(|p| p.display().to_string()).collect())
                .what(counted(
                    "{count} folder doesn't exist. If one was on a drive that's away, plug it in first.",
                    "{count} folders don't exist. If one was on a drive that's away, plug it in first.",
                    number(missing.len()),
                ))
                .fix("Makes the folders, empty.")
                .data(FixData::Paths(missing)),
        );
    }
    out
}

fn folder_denied(name: &str, dir: &Path, err: &std::io::Error) -> Issue {
    let d = dir.display();
    let steps: Vec<String> = match os() {
        "windows" => vec![
            format!(
                "In File Explorer, right-click {d}, then Properties, Security, and give the account that runs the server Modify."
            ),
            format!("Or in a terminal: icacls \"{d}\" /grant \"%USERNAME%:(OI)(CI)M\" /T"),
        ],
        "macos" => vec![
            format!("In a terminal: sudo chown -R \"$(whoami)\" \"{d}\""),
            "Or in Finder, Get Info on the folder, and give your account Read & Write.".into(),
        ],
        _ => vec![
            format!("In a terminal, as the account that runs the server: sudo chown -R \"$(whoami)\" \"{d}\""),
            format!("For a service, use its user: sudo chown -R wms:wms \"{d}\". Docker: check the volume's owner."),
        ],
    };
    let key = name.split(' ').next().unwrap_or(name);
    Issue::new(
        format!("folders:denied:{key}"),
        Severity::Problem,
        Safety::Manual,
        format!("The server can't write to its {name} folder"),
    )
    .what(format!("Writing to {d} failed: {err}."))
    .fix("Change who may write there. This program won't change permissions by itself.")
    .steps(steps)
}

fn fix_folders(_: &DoctorEnv, issue: &Issue, _: &mut FixContext) -> Result<String, FixError> {
    let FixData::Paths(dirs) = &issue.data else { return Err(FixError::said("run the check again first")) };
    for d in dirs {
        fs::create_dir_all(d)?;
    }
    Ok(counted("{count} folder was made.", "{count} folders were made.", number(dirs.len())))
}

// --------------------------------------------------------------- disk space

const DISK_LOW: u64 = 5 << 30;
const DISK_VERY_LOW: u64 = 1 << 30;

fn check_disk_space(env: &DoctorEnv) -> Vec<Issue> {
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    for (name, dir) in [("data", &env.data), ("converted video", &env.transcode), ("artwork", &env.images)] {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let Some(free) = crate::machine::free_bytes(dir).filter(|f| *f > 0) else { continue };
        if !seen.insert(free >> 20) || free >= DISK_LOW {
            continue;
        }
        let severity = if free < DISK_VERY_LOW { Severity::Problem } else { Severity::Warn };
        out.push(
            Issue::new(format!("disk-space:{name}"), severity, Safety::Manual, format!("The disk holding the {name} folder is nearly full"))
                .what(format!(
                    "{} free where {} is. The database, artwork and converted video all need room, and a full disk can damage the database.",
                    size_words(free),
                    dir.display()
                ))
                .fix("Make room, or move a folder to a bigger drive.")
                .steps([
                    format!(
                        "Delete what you don't need from that drive. The safety copies in {} and copies under Settings, Reset can go.",
                        backups_dir(&env.data).display()
                    ),
                    "To move folders that fill up to another drive, name them in config.toml (see Help, Config file and folders).".into(),
                ]),
        );
    }
    out
}

// --------------------------------------------------------------- the port

fn check_port(env: &DoctorEnv) -> Vec<Issue> {
    let Some(listen) = env.listen.as_deref().filter(|l| !l.is_empty()) else { return vec![] };
    let Ok(addr) = listen.parse::<SocketAddr>() else {
        return vec![
            Issue::new("port:address", Severity::Problem, Safety::Manual, "The listen address can't be used")
                .what(format!("The server is told to listen on \"{listen}\", which isn't an address and a port."))
                .fix("Correct it, such as [::]:9797.")
                .steps([
                    "Correct \"listen\" in config.toml, --listen or WITTY_LISTEN. [::]:9797 means every network card on port 9797.",
                    "To change only the port, run: wittymediaserver config port",
                ]),
        ];
    };
    let port = addr.port();
    if port == 0 || env.in_server {
        return vec![]; // port 0 is the system's choice; and that's this server
    }
    let local = SocketAddr::from(([127, 0, 0, 1], port));
    if TcpStream::connect_timeout(&local, Duration::from_secs(1)).is_err() {
        if env.try_port {
            // Only when asked, only on this machine, and let go of at once.
            if let Err(problem) = wms_config::check_port(local, port) {
                return port_busy(port, &format!("Trying it says: {problem}"));
            }
        }
        return vec![];
    }
    let own = env.server_up().then(|| running_here(&env.data)).flatten();
    match (proc::who_answers(port), own) {
        (Some(run), Some(own)) if run == own.instance && own.version == env.version => vec![],
        (Some(run), Some(own)) if run == own.instance => vec![
            Issue::new("port:version", Severity::Warn, Safety::Manual, "A server of a different version is already running")
                .what(format!(
                    "WittyMediaServer {} answers on port {port}, and this program is {}. Running a command from one install against another's folder can change its files.",
                    own.version, env.version
                ))
                .fix("Stop the other server, or point this command at its folder.")
                .steps([
                    "If it's an older install, stop it, from its tray icon or service, before starting this one.",
                    "If that's the install you meant, use its own program: run wittymediaserver config path beside it to see where it is.",
                ]),
        ],
        (Some(_), _) => vec![
            Issue::new("port:other", Severity::Warn, Safety::Manual, "Another copy of this server is using the port")
                .what(format!("A WittyMediaServer on a different data folder answers on port {port}, so a server on this folder can't start there."))
                .fix("Stop the other copy, or give this one another port.")
                .steps(["Stop the other copy, from its tray icon or service.", "Or start this one with: --listen [::]:9798"]),
        ],
        (None, _) => port_busy(port, ""),
    }
}

/// What the server running on a data folder says of itself there.
#[derive(serde::Deserialize)]
struct RunningHere {
    instance: String,
    version: String,
}

fn running_here(data: &Path) -> Option<RunningHere> {
    serde_json::from_slice(&std::fs::read(data.join("instance.json")).ok()?).ok()
}

fn port_busy(port: u16, extra: &str) -> Vec<Issue> {
    let who = proc::port_owner(port);
    let mut what = if who.is_empty() {
        format!("Something else on this computer is using port {port}, so the server can't start there.")
    } else {
        format!(
            "Something else on this computer is using port {port}, so the server can't start there. It looks like: {who}."
        )
    };
    if !extra.is_empty() {
        what.push_str(" · ");
        what.push_str(extra);
    }
    vec![
        Issue::new("port", Severity::Problem, Safety::Manual, "The server's port is taken")
            .what(what)
            .fix("Stop that program, or give the server another port.")
            .steps([
                "Stop the program named above, if it's not needed.",
                "Or give the server another port: --listen [::]:9798, or \"listen\" in config.toml, and use that port in your browser.",
            ]),
    ]
}

// --------------------------------------------------------------- firewall

fn check_firewall(env: &DoctorEnv) -> Vec<Issue> {
    let Some(addr) = env.listen.as_deref().and_then(|l| l.parse::<SocketAddr>().ok()) else { return vec![] };
    let ip: IpAddr = addr.ip();
    if ip.is_loopback() {
        return vec![];
    }
    let p = addr.port();
    let steps: Vec<String> = match os() {
        "windows" => vec![
            "Open Windows Security, Firewall & network protection, Allow an app through firewall, and tick WittyMediaServer for Private networks.".into(),
            format!("Or in a terminal opened as administrator: netsh advfirewall firewall add rule name=\"WittyMediaServer\" dir=in action=allow protocol=TCP localport={p} profile=private"),
            "Apps find the server over UDP ports 5353 and 9797, so allow those too if apps don't list it.".into(),
        ],
        "macos" => vec![
            "Open System Settings, Network, Firewall, Options, and allow the server to receive incoming connections.".into(),
            "Apps find the server over UDP ports 5353 and 9797.".into(),
        ],
        "linux" => vec![
            format!("With ufw: sudo ufw allow {p}/tcp"),
            format!("With firewalld: sudo firewall-cmd --add-port={p}/tcp --permanent, then sudo firewall-cmd --reload"),
            "Apps find the server over UDP ports 5353 and 9797. In Docker, use host networking for that to work.".into(),
        ],
        _ => vec![format!("Allow TCP port {p} in your firewall."), "Apps find the server over UDP ports 5353 and 9797.".into()],
    };
    vec![
        Issue::new("firewall", Severity::Info, Safety::Manual, "If other devices can't connect, check the firewall")
            .what("This program can't tell what your firewall allows. If the server works on this computer and nowhere else, that's the likely reason.")
            .fix("Allow the server through. Nothing here changes firewall settings.")
            .steps(steps),
    ]
}

// --------------------------------------------------------------- FFmpeg left running

fn names_of(found: &[OwnedProcess]) -> Vec<String> {
    found
        .iter()
        .map(|p| format!("process {}: {}", p.pid, Path::new(&p.exe).file_name().unwrap_or_default().to_string_lossy()))
        .collect()
}

fn check_leftover_ffmpeg(env: &DoctorEnv) -> Vec<Issue> {
    if env.server_up() {
        return vec![]; // that server's conversions, and it looks after them
    }
    let found = proc::ffmpegs_of(&proc::list_processes(), &env.transcode);
    if found.is_empty() {
        return vec![];
    }
    vec![
        Issue::new("leftover-processes", Severity::Warn, Safety::Safe, "FFmpeg is still converting for a server that stopped")
            .count(found.len())
            .names(names_of(&found))
            .what(counted("{count} FFmpeg is running with this server's folders on the command line, and no server is running. They use the processor and hold files open.", "{count} FFmpegs are running with this server's folders on the command line, and no server is running. They use the processor and hold files open.", number(found.len())))
            .fix("Ends them. Only an FFmpeg naming this server's own folders is touched, and each is checked again just before.")
            .data(FixData::Procs(found)),
    ]
}

/// Ends what the check proved to be ours, checking again just before, in case the process number has since gone to
/// something else.
pub(super) fn fix_processes(env: &DoctorEnv, issue: &Issue, _: &mut FixContext) -> Result<String, FixError> {
    let FixData::Procs(list) = &issue.data else { return Err(FixError::said("run the check again first")) };
    if env.server_up() {
        return Err(FixError::said("a server has started since the check, so these may be its own. Nothing was ended"));
    }
    let now = proc::list_processes();
    let mut ended = 0;
    for p in list {
        let Some(current) = now.iter().find(|n| n.pid == p.pid && n.exe == p.exe) else { continue };
        if !proc::path_inside(&current.exe, &p.root)
            && !current.cmdline.contains(&p.root.to_string_lossy().into_owned())
        {
            continue;
        }
        if !proc::end_process(p.pid, &p.exe) {
            return Err(FixError::said(format!("process {} couldn't be ended", p.pid)));
        }
        ended += 1;
    }
    Ok(counted("{count} process was ended.", "{count} processes were ended.", number(ended)))
}

// --------------------------------------------------------------- layout

fn check_layout(env: &DoctorEnv) -> Vec<Issue> {
    let Some(program) = env.program.as_deref() else { return vec![] };
    if env.portable || !proc::path_inside(&env.data.to_string_lossy(), program) {
        return vec![];
    }
    vec![
        Issue::new(
            "layout:inside-program",
            Severity::Warn,
            Safety::Manual,
            "The data folder is inside the program's folder",
        )
        .what(format!(
            "Data at {} sits in with the program at {}. Reinstalling or uninstalling can remove it.",
            env.data.display(),
            program.display()
        ))
        .fix("Move the data somewhere of its own, or make this a portable install on purpose.")
        .steps([
            "Stop the server, and move the folder somewhere outside the program's folder.",
            "Point the server at it with --data, or WITTY_DATA_DIR.",
            "Or, if you do want it all in one folder, make this a portable install.",
        ]),
    ]
}

// --------------------------------------------------------------- Smart App Control

/// Says whether Windows' Smart App Control is on and, when it is, which of the installed modules' programs it blocks.
/// It never suggests turning it off: Windows can't turn it on again without being reinstalled.
fn check_smart_app_control(env: &DoctorEnv) -> Vec<Issue> {
    const KEY: &str = "smart-app-control";
    // WINDOWS HOOK: the program sets `env.app_control` to an implementation over `wms_diag::appcontrol` on Windows
    // (the machine area writes that module). Elsewhere it stays `None`, and this check says nothing.
    let Some(control) = &env.app_control else { return vec![] };
    match control.state() {
        None => return vec![],
        Some(AppControlState::Off) => {
            return vec![
                Issue::new(KEY, Severity::Info, Safety::Manual, "Smart App Control is off")
                    .what("Windows doesn't require this server's programs, its modules' or game cores to be signed."),
            ];
        }
        Some(AppControlState::Evaluation) => {
            return vec![
                Issue::new(KEY, Severity::Info, Safety::Manual, "Smart App Control is in evaluation")
                    .what("Windows is watching which programs run, and will turn Smart App Control on or off by itself. It blocks nothing yet. Once it's on, programs and libraries that aren't signed by a publisher Windows trusts can't run, and that includes modules and game cores that aren't signed yet."),
            ];
        }
        Some(AppControlState::On) => {}
    }
    // Only the versions in use: one kept for going back can't be blocked from running.
    let dir = env.modules_dir();
    let mut files = vec![];
    for m in super::installed::read(env).unwrap_or_default() {
        let version_dir = dir.join(&m.id).join(&m.version);
        if let Ok(found) = control.unsigned(&version_dir) {
            files.extend(found.into_iter().map(|f| format!("{} {}: {f}", m.id, m.version)));
        }
    }
    files.sort();
    if files.is_empty() {
        return vec![
            Issue::new(KEY, Severity::Info, Safety::Manual, "Smart App Control is on")
                .what("Windows runs only programs and libraries signed by a publisher it trusts, or that it knows. No installed module has one it would block."),
        ];
    }
    let n = files.len();
    let more = n.saturating_sub(20);
    files.truncate(20);
    let mut issue = Issue::new(
        KEY,
        Severity::Problem,
        Safety::Manual,
        counted("{count} module program isn't signed, so Smart App Control blocks it", "{count} module programs aren't signed, so Smart App Control blocks them", number(n)),
    )
    .count(n)
    .names(files)
    .what("Smart App Control is on: Windows runs only programs and libraries signed by a publisher it trusts. These are in the data folder's modules folder, and the modules they belong to can't start.")
    .fix("Install a signed version of each module from Settings, Module store when there is one. A fork's author would need to sign theirs. Turning Smart App Control off isn't the answer: Windows can't turn it back on without being reinstalled.");
    issue.more = more;
    vec![issue]
}
