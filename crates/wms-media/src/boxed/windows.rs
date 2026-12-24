// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! FFmpeg's box on Windows. The server's own program stands between the server and FFmpeg: it starts FFmpeg in an
//! AppContainer of its own, in a job, through [`witty_sandbox`], hands it the server's pipes, and ends with it.
//! Ending this program ends FFmpeg, as the job closes with it.
//!
//! - **Files.** One file that is read is handed over open, as standard input, so nothing about the person's file
//!   changes and it also works where its permissions can't. Where more is needed (several files, a list, a folder
//!   to write in), the AppContainer is let at exactly those, and that is taken back when the job ends. A job that is
//!   ended from outside leaves it to the next job in the same place, under a lock, before anything is started.
//! - **Network.** None, unless the command line names an address. The one port of this computer an input is at is
//!   reached through a bridge in the same AppContainer and a pipe only it may open; no other port is reachable.
//! - **Programs and memory.** It can start none, and the job holds it to its memory.

use std::ffi::{OsStr, OsString};
use std::fs::{File, TryLockError};
use std::io::{self, BufRead as _, BufReader};
use std::os::windows::io::{AsHandle as _, OwnedHandle};
use std::path::{Path, PathBuf};

use wms_sandbox::{Network, Policy};
use witty_sandbox::{Launch, Room, Sandbox, Stdio, bridge_port, withdraw};

/// The argument that asks for the box, followed by the policy, the program and its arguments.
pub const BOX: &str = "--wms-box-child";
/// The argument that asks for the bridge, followed by the pipe it leads to.
const BRIDGE: &str = "--wms-box-bridge";
/// The most jobs at once, each in an AppContainer of its own.
const PLACES: u32 = 256;
/// What the system needs to be told, and nothing of the server's besides.
const PASSED: [&str; 5] = ["SystemRoot", "windir", "SystemDrive", "FONTCONFIG_FILE", "FONTCONFIG_PATH"];

/// Becomes the box or its bridge when this program was started as one, and then never returns.
pub fn run_if_asked() {
    let args: Vec<OsString> = std::env::args_os().collect();
    match args.get(1) {
        Some(a) if a == BOX => match boxed(&args[2..]) {
            Ok(code) => std::process::exit(code as i32),
            Err(why) => {
                eprintln!("FFmpeg's box: {why}");
                std::process::exit(127)
            }
        },
        Some(a) if a == BRIDGE => {
            if let Some(pipe) = args.get(2)
                && let Err(e) = witty_sandbox::bridge(&pipe.to_string_lossy())
            {
                eprintln!("FFmpeg's box: the bridge: {e}");
            }
            std::process::exit(127)
        }
        _ => {}
    }
}

/// The arguments this program takes to run `program` in the box.
pub fn box_args(policy: &Policy, program: &Path, args: &[OsString]) -> io::Result<Vec<OsString>> {
    let policy = serde_json::to_string(policy).map_err(io::Error::other)?;
    let mut all: Vec<OsString> = vec![BOX.into(), policy.into(), program.as_os_str().to_owned()];
    all.extend(args.iter().cloned());
    Ok(all)
}

fn found(program: &Path) -> Result<PathBuf, String> {
    if program.components().count() > 1 {
        return Ok(super::absolute(program));
    }
    let name = if program.extension().is_some() { program.to_path_buf() } else { program.with_extension("exe") };
    std::env::var_os("PATH")
        .and_then(|p| std::env::split_paths(&p).map(|d| d.join(&name)).find(|f| f.is_file()))
        .ok_or_else(|| format!("{} isn't there", program.display()))
}

/// The one file a job reads, when it can be handed over open: the command line then reads standard input in its
/// place. FFmpeg can seek in it as in the file itself.
fn handed_over(program: &Path, args: &mut [OsString], read: &[PathBuf]) -> Result<Option<File>, String> {
    let [only] = read else { return Ok(None) };
    let kind = only.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    // These name other files, or come as a pair.
    if ["m3u8", "m3u", "mpd", "cue", "ffconcat", "idx", "vob", "ifo"].contains(&kind.as_str()) || !only.is_file() {
        return Ok(None);
    }
    let probing = super::name_of(program).starts_with("ffprobe");
    let inputs: Vec<usize> = (1..args.len()).filter(|i| args[i - 1] == "-i").collect();
    let at = match inputs.as_slice() {
        [one] => *one,
        // ffprobe also takes its input as a name on its own, the last one.
        [] if probing && !args.is_empty() => args.len() - 1,
        _ => return Ok(None),
    };
    if args.iter().any(|a| a == "concat") {
        return Ok(None);
    }
    let value = args[at].to_string_lossy().into_owned();
    let (wrap, path) = match value.strip_prefix("subfile,").and_then(|r| r.split_once(",,:")) {
        Some((range, path)) => (format!("subfile,{range},,:"), path.to_owned()),
        None => (String::new(), value.clone()),
    };
    let path = path.strip_prefix("file:").unwrap_or(&path);
    if super::absolute(Path::new(path)) != *only {
        return Ok(None);
    }
    // The same name elsewhere on the line (a filter, an attachment) would still need the file itself.
    if args.iter().enumerate().any(|(i, a)| i != at && a.to_string_lossy().contains(path)) {
        return Ok(None);
    }
    let file = File::open(only).map_err(|e| format!("{}: {e}", only.display()))?;
    args[at] = format!("{wrap}fd:").into();
    for i in 1..args.len() {
        if args[i - 1] == "-protocol_whitelist" {
            let mut list = args[i].clone();
            list.push(",fd");
            args[i] = list;
        }
    }
    Ok(Some(file))
}

/// Where the places and their notes are.
fn folder() -> Result<PathBuf, String> {
    let base = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from);
    let folder = base.join("wms-ffmpeg-box");
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    Ok(folder)
}

fn lock_file(path: &Path) -> Result<File, String> {
    File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// A place no other job is in: its AppContainer's name, and the note of what that was let at.
struct Place {
    name: String,
    notes: PathBuf,
    /// Held while the job runs; the system lets go of it however this program ends.
    _held: File,
    /// Held around every change of permissions, as two changes at once of one file would lose one.
    changing: File,
    given: Vec<PathBuf>,
}

impl Place {
    fn take() -> Result<Place, String> {
        let folder = folder()?;
        let changing = lock_file(&folder.join("changing.lock"))?;
        for n in 0..PLACES {
            let held = lock_file(&folder.join(format!("{n}.lock")))?;
            match held.try_lock() {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => continue,
                Err(TryLockError::Error(e)) => return Err(e.to_string()),
            }
            let place = Place {
                name: format!("ffmpeg.{n}"),
                notes: folder.join(format!("{n}.given")),
                _held: held,
                changing: lock_file(&folder.join("changing.lock"))?,
                given: Vec::new(),
            };
            // What an ended job was let at is taken back first. A place where that fails is passed over.
            let left: Vec<PathBuf> =
                std::fs::read_to_string(&place.notes).unwrap_or_default().lines().map(PathBuf::from).collect();
            changing.lock().map_err(|e| e.to_string())?;
            let done = left.iter().all(|p| withdraw(&place.name, p).is_ok());
            changing.unlock().map_err(|e| e.to_string())?;
            if done {
                let _ = std::fs::remove_file(&place.notes);
                return Ok(place);
            }
        }
        Err("too many jobs at once".to_owned())
    }

    fn note(&self) -> Result<(), String> {
        let text: String = self.given.iter().map(|p| format!("{}\n", p.display())).collect();
        std::fs::write(&self.notes, text).map_err(|e| format!("{}: {e}", self.notes.display()))
    }

    /// Lets this place at one file or folder. The note is written first, so it is taken back however this ends.
    fn give(&mut self, path: &Path, write: bool) -> Result<(), String> {
        if path.parent().is_none() {
            return Err(format!("a whole drive ({}) is never given", path.display()));
        }
        self.given.push(path.to_path_buf());
        self.note()?;
        let one = Sandbox::new(&self.name);
        let one = if write { one.write(path) } else { one.read(path) };
        self.changing.lock().map_err(|e| e.to_string())?;
        let done = one.prepare();
        self.changing.unlock().map_err(|e| e.to_string())?;
        done.map_err(|e| {
            self.given.pop();
            let _ = self.note();
            format!("it can't be let at {}: {e}", path.display())
        })
    }

    fn give_back(&mut self) {
        if self.changing.lock().is_err() {
            return;
        }
        self.given.retain(|p| withdraw(&self.name, p).is_err());
        let _ = self.changing.unlock();
        if self.given.is_empty() {
            let _ = std::fs::remove_file(&self.notes);
        } else {
            let _ = self.note();
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.give_back();
    }
}

fn own_handle(h: impl std::os::windows::io::AsHandle) -> Option<OwnedHandle> {
    h.as_handle().try_clone_to_owned().ok()
}

/// Serves the pipe the bridge leads to, and passes each connection to the one port of this computer the job has.
fn way_out(sandbox: &Sandbox, port: u16) -> Result<String, String> {
    use tokio::net::windows::named_pipe::ServerOptions;
    let now = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_nanos());
    let address = format!(r"\\.\pipe\witty-ffmpeg-{}-{now}", std::process::id());
    let security = sandbox.pipe_security().map_err(|e| e.to_string())?;
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let at = address.clone();
    let first = {
        let _in = runtime.enter();
        security.create(ServerOptions::new().first_pipe_instance(true), &at).map_err(|e| format!("its way out: {e}"))?
    };
    std::thread::spawn(move || {
        runtime.block_on(async move {
            let mut next = first;
            loop {
                if next.connect().await.is_err() {
                    return;
                }
                let Ok(after) = security.create(&ServerOptions::new(), &at) else { return };
                let mut pipe = std::mem::replace(&mut next, after);
                tokio::spawn(async move {
                    let Ok(there) = tokio::net::TcpStream::connect(("127.0.0.1", port)).await else { return };
                    let (mut back, mut on) = there.into_split();
                    let (mut asked, mut answer) = tokio::io::split(&mut pipe);
                    // A pipe can't say that nothing more comes, so it is closed once the answer has ended.
                    tokio::select! {
                        _ = tokio::io::copy(&mut back, &mut answer) => {}
                        () = async {
                            let _ = tokio::io::copy(&mut asked, &mut on).await;
                            std::future::pending::<()>().await;
                        } => {}
                    }
                });
            }
        });
    });
    Ok(address)
}

/// Starts the bridge in the room, and gives the port it listens on in there.
fn bridge_in(room: &Room, program: &Path, pipe: &str, env: &[(OsString, OsString)]) -> Result<(witty_sandbox::Sandboxed, u16), String> {
    let (said, stdout) = io::pipe().map_err(|e| e.to_string())?;
    let launch = Launch {
        program: program.to_path_buf(),
        args: vec![BRIDGE.into(), pipe.into()],
        env: env.to_vec(),
        dir: None,
    };
    let io = Stdio { stdin: None, stdout: Some(stdout.into()), stderr: own_handle(io::stderr()) };
    let bridge = room.spawn(&launch, io).map_err(|e| format!("its way out: {e}"))?;
    let mut line = String::new();
    // Ends with the bridge's, should it fail to start.
    BufReader::new(said).read_line(&mut line).map_err(|e| e.to_string())?;
    let port = bridge_port(&line).ok_or("its way out didn't start")?;
    Ok((bridge, port))
}

/// Runs a program in the box and waits for it. Its exit code.
fn boxed(rest: &[OsString]) -> Result<u32, String> {
    let [policy, program, args @ ..] = rest else { return Err("too few arguments".to_owned()) };
    let policy: Policy = serde_json::from_str(&policy.to_string_lossy()).map_err(|e| e.to_string())?;
    let program = found(Path::new(program))?;
    let mut args = args.to_vec();

    // What it reads and writes besides itself and its fonts, which may not be there.
    let own = super::own(&program);
    // Of its own folder, only the program and the libraries beside it: a folder may hold more than that.
    let beside = program.parent().and_then(|d| std::fs::read_dir(d).ok());
    let parts: Vec<PathBuf> = beside
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll")))
        .chain([program.clone()])
        .collect();
    let fonts = super::fonts();
    let read: Vec<PathBuf> =
        policy.read.iter().filter(|p| !own.contains(p) && !fonts.0.contains(p) && p.exists()).cloned().collect();
    let stdin = handed_over(&program, &mut args, &read)?;

    let mut place = Place::take()?;
    Sandbox::new(&place.name).prepare().map_err(|e| e.to_string())?;
    // Its own folders and the fonts are often readable by every AppContainer already, and not the server's to
    // change. Where they aren't and can't be given, it doesn't start.
    for p in parts.iter().chain(&fonts.0).filter(|p| p.exists()) {
        let _ = place.give(p, false);
    }
    if stdin.is_none() {
        for p in &read {
            place.give(p, false)?;
        }
    }
    for p in &policy.write {
        // A file the job makes is let in by its folder; a folder that isn't there is made by nobody.
        if p.exists() && !fonts.1.contains(p) {
            place.give(p, true)?;
        }
    }

    let memory = if policy.memory == 0 { super::JOB_MEMORY } else { policy.memory };
    let network = match policy.network {
        Network::None | Network::Proxy(_) => witty_sandbox::Network::None,
        _ => witty_sandbox::Network::Open,
    };
    let sandbox = Sandbox::new(&place.name).memory(memory).network(network);

    let mut env: Vec<(OsString, OsString)> =
        PASSED.iter().filter_map(|k| std::env::var_os(k).map(|v| (OsString::from(k), v))).collect();
    let bridged = match policy.network {
        Network::Proxy(port) => Some(port),
        _ => None,
    };
    let bridge_program = match bridged {
        Some(_) => {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let _ = place.give(&exe, false);
            Some(exe)
        }
        None => None,
    };

    let room = sandbox.room(if bridged.is_some() { 2 } else { 1 }).map_err(|e| e.to_string())?;
    let mut bridge = None;
    if let (Some(port), Some(exe)) = (bridged, &bridge_program) {
        let pipe = way_out(&sandbox, port)?;
        let (process, inside) = bridge_in(&room, exe, &pipe, &env)?;
        bridge = Some(process);
        // FFmpeg asks the bridge for the address it was given, and only that port answers.
        let proxy: &OsStr = OsStr::new("http_proxy");
        env.push((proxy.to_owned(), format!("http://127.0.0.1:{inside}").into()));
    }

    let here = std::env::current_dir().ok().filter(|d| policy.write.contains(d));
    let launch = Launch {
        dir: here.or_else(|| program.parent().map(Path::to_path_buf)),
        program,
        args,
        env,
    };
    let io = Stdio {
        stdin: match stdin {
            Some(file) => Some(file.into()),
            None => own_handle(io::stdin().as_handle()),
        },
        stdout: own_handle(io::stdout()),
        stderr: own_handle(io::stderr()),
    };
    let process = room.spawn(&launch, io).map_err(|e| e.to_string())?;
    let code = process.wait(None).map_err(|e| e.to_string())?.ok_or("it didn't end")?;
    drop(bridge);
    drop(process);
    let _ = room.kill();
    place.give_back();
    Ok(code)
}
