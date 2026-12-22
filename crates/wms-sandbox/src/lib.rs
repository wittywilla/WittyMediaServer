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
//! - **Windows:** nothing here. The module's supervisor (`witty-hostkit`) keeps its programs in a job.
//!
//! [`Launcher::check`] tries the box out and says which parts of it this system has.

use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "macos", test))]
mod macos;

/// The first argument that asks for a program in the box.
pub const FLAG: &str = "__module-sandbox";
/// The first argument that asks which parts of the box this system has.
pub const CHECK: &str = "__module-sandbox-check";

/// The network a program may use.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Network {
    /// None: only the sockets it shares with the server.
    #[default]
    None,
    /// Only this port of this computer, where the server's way out for the module answers.
    Proxy(u16),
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
    /// The sockets of others it may reach, such as the server's.
    pub sockets: Vec<PathBuf>,
    /// The kinds of devices it may open, as `witty.json` names them: `tuner`, `gpu`, `optical`, `audio`, `usb:…`.
    pub devices: Vec<String>,
    /// The network it may use.
    pub network: Network,
    /// The folder of the libraries it brings, where Linux looks for them first. Only the program itself gets it: what
    /// puts it in the box never loads them.
    pub libraries: Option<PathBuf>,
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
}

impl Layers {
    /// Every part.
    pub const ALL: Layers =
        Layers { files: true, network: true, ports: true, programs: true, others: true, sockets: true };

    /// What a module could still do here, in plain words. Empty when the box is whole.
    pub fn missing(&self) -> Vec<&'static str> {
        [
            (self.files, "read and change the files this server's account can"),
            (self.network, "use the network without asking"),
            (self.ports, "reach addresses it didn't list"),
            (self.programs, "start other programs"),
            (self.others, "stop other programs of this account"),
            (self.sockets, "talk to other programs of this computer through their sockets"),
        ]
        .into_iter()
        .filter_map(|(has, words)| (!has).then_some(words))
        .collect()
    }
}

/// The program that puts others in the box: the server's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launcher(PathBuf);

impl Launcher {
    /// This program, which must call [`run_if_asked`] first thing in `main`. `None` where there is no box to start
    /// programs in.
    pub fn here() -> std::io::Result<Option<Self>> {
        if cfg!(not(unix)) {
            return Ok(None);
        }
        Ok(Some(Self(std::env::current_exe()?)))
    }

    /// Another program that calls [`run_if_asked`] first thing.
    pub fn new(program: PathBuf) -> Self {
        Self(program)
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

/// Call this first thing in `main`, before any thread starts. When this process was started to put a program in the
/// box, it becomes that program and never comes back.
pub fn run_if_asked() {
    let mut args = std::env::args_os().skip(1);
    match args.next() {
        Some(a) if a == FLAG => {
            let e = become_it(args.collect()).err().unwrap_or(Error::Usage);
            eprintln!("The module's program couldn't be put in its box: {e}");
            std::process::exit(126);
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
    #[cfg(unix)]
    {
        use rustix::process::{Resource, Rlimit, setrlimit};
        // What a program that crashed held in memory isn't written down.
        setrlimit(Resource::Core, Rlimit { current: Some(0), maximum: Some(0) })?;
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

#[cfg(target_os = "linux")]
fn start(policy: &Policy, program: &Path, args: &[OsString]) -> Result<(), Error> {
    linux::limit(policy, program)?;
    Err(exec(program, args.iter().cloned(), policy.libraries.as_deref()))
}

#[cfg(target_os = "macos")]
fn start(policy: &Policy, program: &Path, args: &[OsString]) -> Result<(), Error> {
    let profile = macos::profile(policy, program, macos::real);
    let mut all: Vec<OsString> = vec!["-p".into(), profile.into(), program.into()];
    all.extend(args.iter().cloned());
    Err(exec(Path::new(macos::SANDBOX), all, None))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn start(_: &Policy, program: &Path, args: &[OsString]) -> Result<(), Error> {
    #[cfg(unix)]
    return Err(exec(program, args.iter().cloned(), None));
    #[cfg(not(unix))]
    {
        let _ = (program, args);
        Err(Error::Usage)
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
        assert_eq!(Layers::default().missing().len(), 6);
    }
}
