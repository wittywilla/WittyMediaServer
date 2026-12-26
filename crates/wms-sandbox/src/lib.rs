// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The box the programs of modules run in.
//!
//! A module's program is started through the server's own: [`run_if_asked`], called first in `main`, limits itself and
//! then becomes the module's program, so the limits hold for everything the module runs and nothing in the module can
//! skip them. What a program may do is a [`Policy`], made from the permissions it was granted.
//!
//! - **Linux:** Landlock for files, ports, and other programs' sockets and signals; seccomp for the network as a whole
//!   and for the calls that reach into the system.
//! - **macOS:** the system's own sandbox (Seatbelt), with a profile made for each program.
//! - **FreeBSD:** only limits: no core files, and no programs of its own unless it may start some.
//! - **Windows:** nothing from here but the policy. The module's supervisor (`witty-hostkit`) puts its own box round each
//!   program from outside, an AppContainer, and `wms-modules` tells it what the policy allows.
//!
//! [`Launcher::check`] tries the box out and says which parts of it this system has. A program is started only with all
//! of them, but for those its policy names as waived. Before that, the files it was installed with are checked
//! ([`Files`]).

use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

mod files;
#[cfg(target_os = "linux")]
mod linux;
mod macos;

pub use files::{DIGESTS, Files, NativeFiles, SIGNATURE, Unfit, digest};

/// The first argument that asks for a program in the box.
pub const FLAG: &str = "__module-sandbox";
/// The first argument that asks which parts of the box this system has.
pub const CHECK: &str = "__module-sandbox-check";
/// How the box ends when the files of the module aren't those that were signed.
pub const DAMAGED: i32 = 125;
/// The first argument that asks whether the socket of another program can be reached, which the check asks in a box.
#[cfg(target_os = "macos")]
const REACH: &str = "__module-sandbox-reach";

/// The network a program may use.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Network {
    /// None: only the sockets it shares with the server.
    #[default]
    None,
    /// Only this port of this computer, where the server's way out for the module answers.
    Proxy(u16),
    /// TCP only to the server's way out, when there is one, and packets to any address. It takes TCP connections and
    /// packets only on these ports.
    Listen {
        /// The port of this computer where the way out answers.
        proxy: Option<u16>,
        /// The first and last port of each range.
        tcp: Vec<(u16, u16)>,
        /// The first and last port of each range. Without any, there are no packets at all.
        udp: Vec<(u16, u16)>,
    },
    /// Any address. It takes TCP connections only on `tcp`; when `udp` lists ports, it takes packets only on those. A
    /// port the system picks is always allowed.
    Open {
        /// The first and last port of each range.
        tcp: Vec<(u16, u16)>,
        /// The first and last port of each range.
        udp: Vec<(u16, u16)>,
    },
}

/// What a program may do. The default is nothing: it reads what every program needs of the system, and no more.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Policy {
    /// The folders and files it may read, such as its package.
    pub read: Vec<PathBuf>,
    /// The folders it may read, write and remove in.
    pub write: Vec<PathBuf>,
    /// The programs it may start, or folders of them, by their full paths. Its own is always one.
    pub run: Vec<PathBuf>,
    /// It may start the programs installed on the system.
    pub tools: bool,
    /// The sockets of others it may reach, such as the server's, or folders of them.
    pub sockets: Vec<PathBuf>,
    /// The kinds of devices it may open, as `witty.json` names them: `tuner`, `gpu`, `optical`, `audio`, `usb:…`.
    pub devices: Vec<String>,
    /// The network it may use.
    pub network: Network,
    /// The folder of the libraries it brings, where Linux looks for them first. Only the program itself gets it: what
    /// puts it in the box never loads them.
    pub libraries: Option<PathBuf>,
    /// The parts of the box an administrator lets it do without here, by [`Layers::NAMES`]. Without any other part that
    /// is missing it isn't started.
    pub waived: Vec<String>,
    /// The files that have to be as they were signed.
    pub files: Option<Files>,
    /// The most memory of its own it may take, in bytes; 0 for no limit. Held on Linux and FreeBSD.
    pub memory: u64,
}

impl Policy {
    /// Whether it may start programs besides its own.
    pub fn programs(&self) -> bool {
        self.tools || !self.run.is_empty()
    }
}

/// Which parts of the box this system has.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layers {
    /// It reads and changes only the files it may.
    pub files: bool,
    /// It has no network unless it may.
    pub network: bool,
    /// It reaches only the ports it may.
    pub ports: bool,
    /// It starts only the programs it may.
    pub programs: bool,
    /// It can't stop, read or debug other programs.
    pub others: bool,
    /// It can't use the sockets of other programs.
    pub sockets: bool,
    /// It takes packets only on the ports it may.
    pub packets: bool,
}

impl Layers {
    /// Every part.
    pub const ALL: Layers =
        Layers { files: true, network: true, ports: true, programs: true, others: true, sockets: true, packets: true };

    /// The name of each part, in the order [`Layers::parts`] gives them.
    pub const NAMES: [&str; 7] = ["files", "network", "ports", "programs", "others", "sockets", "packets"];

    /// Each part: its name, whether it is there, and what a module could do without it.
    pub fn parts(&self) -> [(&'static str, bool, &'static str); 7] {
        let has = [self.files, self.network, self.ports, self.programs, self.others, self.sockets, self.packets];
        let could = [
            "read and change the files this server's account can",
            "use the network without asking",
            "reach addresses it didn't list",
            "start other programs",
            "stop other programs of this account",
            "talk to other programs of this computer through their sockets",
            "take packets from the network on ports it didn't list",
        ];
        std::array::from_fn(|i| (Self::NAMES[i], has[i], could[i]))
    }

    /// What a module could still do here, in plain words. Empty when the box is whole.
    pub fn missing(&self) -> Vec<&'static str> {
        self.parts().into_iter().filter(|(_, has, _)| !has).map(|(.., could)| could).collect()
    }

    /// The parts that are missing and that nobody waived, by name. A waiver counts only for the parts it names.
    pub fn lacking(&self, waived: &[String]) -> Vec<&'static str> {
        let open = |(name, has, _): &(&str, bool, &str)| !has && !waived.iter().any(|w| w == name);
        self.parts().into_iter().filter(open).map(|(name, ..)| name).collect()
    }
}

/// The program that puts others in the box: the server's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launcher(PathBuf);

/// The running program, for this process to start once more. On Linux its file can be replaced while it runs, as an update
/// does: the program is then reached through the process itself, so that what is started is what is running.
pub fn own_program() -> std::io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    #[cfg(target_os = "linux")]
    if !exe.exists() {
        return Ok(PathBuf::from("/proc/self/exe"));
    }
    Ok(exe)
}

impl Launcher {
    /// This program, which must call [`run_if_asked`] first thing in `main`.
    pub fn here() -> std::io::Result<Self> {
        Ok(Self(own_program()?))
    }

    /// Another program that calls [`run_if_asked`] first thing.
    pub fn new(program: PathBuf) -> Self {
        Self(program)
    }

    /// The program itself.
    pub fn program(&self) -> &Path {
        &self.0
    }

    /// The command that starts `command` (a program, by its full path, and its arguments) in the box.
    pub fn wrap(&self, policy: &Policy, command: Vec<String>) -> Vec<String> {
        let policy = serde_json::to_string(policy).expect("a policy is plain data");
        let mut v = vec![self.0.to_string_lossy().into_owned(), FLAG.to_owned(), policy];
        v.extend(command);
        v
    }

    /// Tries the box on a program of its own, and says which parts this system has.
    pub async fn check(&self) -> Layers {
        let mut c = tokio::process::Command::new(&self.0);
        c.arg(CHECK).stdin(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
        let answer = tokio::time::timeout(Duration::from_secs(10), c.output()).await;
        answer.ok().and_then(Result::ok).and_then(|o| serde_json::from_slice(&o.stdout).ok()).unwrap_or_default()
    }
}

/// Why a program couldn't be put in the box.
#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("this is how the server starts a module's program: there is nothing to do by hand")]
    Usage,
    #[error("the limits can't be read: {0}")]
    Policy(#[from] serde_json::Error),
    #[cfg(not(target_os = "macos"))]
    #[error("this system lacks a part of it: {0}")]
    Lacks(String),
    #[error("its files aren't as they were signed: {0}")]
    Files(#[from] Unfit),
    #[cfg(target_os = "linux")]
    #[error("the files and ports it may use can't be limited: {0}")]
    Landlock(#[from] landlock::RulesetError),
    #[cfg(target_os = "linux")]
    #[error("the system calls it may make can't be limited: {0}")]
    Seccomp(#[from] seccompiler::Error),
    #[cfg(target_os = "linux")]
    #[error("the system calls it may make can't be limited: {0}")]
    Filter(#[from] seccompiler::BackendError),
    #[cfg(unix)]
    #[error("{0}")]
    System(#[from] rustix::io::Errno),
    #[error("{0} can't be started: {1}")]
    Start(String, std::io::Error),
}

/// Becomes `program` inside the box of `policy`, and gives back why when it couldn't. For a process that was started
/// to do only this, such as the server's own on its way to FFmpeg: it is limited for good.
pub fn become_boxed(policy: &str, program: &std::ffi::OsStr, args: Vec<OsString>) -> String {
    let mut all = vec![OsString::from(policy), program.to_owned()];
    all.extend(args);
    become_it(all).err().unwrap_or(Error::Usage).to_string()
}

/// The command line that starts `program` in the system's sandbox on a Mac, where no second step is needed. The first
/// word is the program to start, which puts `program` in the box of `policy` and then becomes it.
pub fn seatbelt(policy: &Policy, program: &Path) -> Vec<OsString> {
    let profile = macos::profile(policy, program, macos::real);
    vec![macos::SANDBOX.into(), "-p".into(), profile.into(), program.into()]
}

/// Call this first thing in `main`, before any thread starts. When this process was started to put a program in the
/// box, it becomes that program and never comes back.
pub fn run_if_asked() {
    let mut args = std::env::args_os().skip(1);
    match args.next() {
        Some(a) if a == FLAG => {
            let e = become_it(args.collect()).err().unwrap_or(Error::Usage);
            eprintln!("The module's program couldn't be put in its box: {e}");
            std::process::exit(if matches!(e, Error::Files(Unfit::Damaged(_))) { DAMAGED } else { 126 });
        }
        #[cfg(target_os = "macos")]
        Some(a) if a == REACH => {
            let at = args.next().unwrap_or_default();
            std::process::exit(if refused(Path::new(&at)) { macos::REFUSED } else { macos::REACHED });
        }
        Some(a) if a == CHECK => {
            println!("{}", serde_json::to_string(&layers()).expect("they are plain data"));
            std::process::exit(0);
        }
        _ => {}
    }
}

fn become_it(args: Vec<OsString>) -> Result<(), Error> {
    let mut args = args.into_iter();
    let (Some(policy), Some(program)) = (args.next(), args.next()) else { return Err(Error::Usage) };
    let policy: Policy = serde_json::from_str(&policy.to_string_lossy())?;
    let args: Vec<OsString> = args.collect();
    if let Some(files) = &policy.files {
        files.check()?;
    }
    #[cfg(unix)]
    {
        use rustix::process::{Resource, Rlimit, setrlimit};
        // What a program that crashed held in memory isn't written down.
        setrlimit(Resource::Core, Rlimit { current: Some(0), maximum: Some(0) })?;
        if policy.memory > 0 {
            setrlimit(Resource::Data, Rlimit { current: Some(policy.memory), maximum: Some(policy.memory) })?;
        }
        #[cfg(target_os = "freebsd")]
        if !policy.programs() {
            // Threads aren't counted there.
            setrlimit(Resource::Nproc, Rlimit { current: Some(0), maximum: Some(0) })?;
        }
    }
    start(&policy, Path::new(&program), &args)
}

#[cfg(unix)]
fn exec(program: &Path, args: impl IntoIterator<Item = OsString>, libraries: Option<&Path>) -> Error {
    use std::os::unix::process::CommandExt;
    let mut c = std::process::Command::new(program);
    c.args(args);
    if let Some(folder) = libraries.filter(|_| cfg!(target_os = "linux")) {
        c.env("LD_LIBRARY_PATH", folder);
    }
    let e = c.exec();
    Error::Start(program.to_string_lossy().into_owned(), e)
}

/// Fails when a part of the box is missing that wasn't waived.
#[cfg(not(target_os = "macos"))]
fn whole(has: Layers, policy: &Policy) -> Result<(), Error> {
    let lacking = has.lacking(&policy.waived);
    if lacking.is_empty() { Ok(()) } else { Err(Error::Lacks(lacking.join(", "))) }
}

#[cfg(target_os = "linux")]
fn start(policy: &Policy, program: &Path, args: &[OsString]) -> Result<(), Error> {
    whole(linux::limit(policy, program)?, policy)?;
    Err(exec(program, args.iter().cloned(), policy.libraries.as_deref()))
}

/// The system's sandbox starts nothing when it can't hold it to the whole profile.
#[cfg(target_os = "macos")]
fn start(policy: &Policy, program: &Path, args: &[OsString]) -> Result<(), Error> {
    let profile = macos::profile(policy, program, macos::real);
    let mut all: Vec<OsString> = vec!["-p".into(), profile.into(), program.into()];
    all.extend(args.iter().cloned());
    Err(exec(Path::new(macos::SANDBOX), all, None))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn start(policy: &Policy, program: &Path, args: &[OsString]) -> Result<(), Error> {
    whole(layers(), policy)?;
    #[cfg(unix)]
    return Err(exec(program, args.iter().cloned(), None));
    #[cfg(not(unix))]
    {
        // It has this process's input and output, and ends with it: both are in the supervisor's job.
        let ended = std::process::Command::new(program).args(args).status();
        let ended = ended.map_err(|e| Error::Start(program.to_string_lossy().into_owned(), e))?;
        std::process::exit(ended.code().unwrap_or(1))
    }
}

/// Whether this process is kept from a socket that is there.
#[cfg(unix)]
fn refused(at: &Path) -> bool {
    std::os::unix::net::UnixStream::connect(at).is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied)
}

/// A socket like another program's, to try whether the box keeps from it. Its folder goes with it.
#[cfg(any(target_os = "linux", target_os = "macos"))]
struct Other {
    folder: PathBuf,
    at: PathBuf,
    _listening: std::os::unix::net::UnixListener,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Other {
    fn new() -> std::io::Result<Self> {
        use std::os::unix::fs::DirBuilderExt;
        let when = std::time::UNIX_EPOCH.elapsed().map_or(0, |t| t.subsec_nanos());
        // The address of a socket must be short, and the system's folder for temporary files may not be.
        let folder = PathBuf::from(format!("/tmp/wms-box-{}-{when}", std::process::id()));
        std::fs::DirBuilder::new().mode(0o700).create(&folder)?;
        let at = folder.join("other");
        let listening = std::os::unix::net::UnixListener::bind(&at).inspect_err(|_| {
            let _ = std::fs::remove_dir(&folder);
        })?;
        Ok(Self { folder, at, _listening: listening })
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Drop for Other {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// Which parts there are. It limits this process to find out.
fn layers() -> Layers {
    #[cfg(target_os = "linux")]
    return linux::layers();
    #[cfg(target_os = "macos")]
    return macos::layers();
    #[cfg(target_os = "freebsd")]
    return Layers { programs: true, ..Layers::default() };
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "freebsd")))]
    Layers::default()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_command_carries_its_policy() {
        let l = Launcher("/opt/witty/wittymediaserver".into());
        let p = Policy { network: Network::Proxy(4000), write: vec!["/data/a b".into()], ..Policy::default() };
        let c = l.wrap(&p, vec!["/m/bin/main".into(), "-x".into()]);
        assert_eq!((c[0].as_str(), c[1].as_str()), ("/opt/witty/wittymediaserver", FLAG));
        assert_eq!(serde_json::from_str::<Policy>(&c[2]).unwrap(), p);
        assert_eq!(c[3..], ["/m/bin/main", "-x"]);
    }

    #[test]
    fn what_is_missing_is_said() {
        assert!(Layers::ALL.missing().is_empty());
        assert_eq!(Layers { sockets: false, ..Layers::ALL }.missing().len(), 1);
        assert_eq!(Layers::default().missing().len(), Layers::NAMES.len());
    }

    #[test]
    fn a_waiver_counts_only_for_what_it_names() {
        let has = Layers { sockets: false, packets: false, ..Layers::ALL };
        let waived = |names: &[&str]| has.lacking(&names.iter().map(ToString::to_string).collect::<Vec<_>>());
        assert_eq!(waived(&[]), ["sockets", "packets"]);
        assert_eq!(waived(&["sockets"]), ["packets"]);
        assert_eq!(waived(&["files", "all", "*", ""]), ["sockets", "packets"]);
        assert!(waived(&["packets", "sockets"]).is_empty());
        assert!(Layers::ALL.lacking(&[]).is_empty());
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_program_isnt_started_without_a_part_nobody_waived() {
        let has = Layers { sockets: false, ..Layers::ALL };
        let policy =
            |waived: &[&str]| Policy { waived: waived.iter().map(ToString::to_string).collect(), ..Policy::default() };
        assert!(whole(has, &policy(&["ports"])).is_err_and(|e| e.to_string().contains("sockets")));
        assert!(whole(has, &policy(&["sockets"])).is_ok() && whole(Layers::ALL, &policy(&[])).is_ok());
    }
}
