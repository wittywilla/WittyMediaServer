// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Looking into folders the server may not open, with an administrator's rights that the system itself asks for.
//!
//! The server never gets those rights. It starts its own program a second time, raised by the system's prompt, in a mode
//! ([`run_if_asked`]) that can do one thing: list a folder, as [`super::list`] does. There is nothing in it that writes,
//! renames, removes or reads a file. The two talk over this computer's own loopback address: the raised program connects
//! to the server and shows a token, which it reads from a file in a folder only the server's user (and an administrator)
//! can open. It ends when the server lets it go or stops, or when nothing was asked for [`IDLE`].

use std::{
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::Path,
    process::Child,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use super::{Listing, Mode, Refused};

/// What the program is started with to be the raised helper, before the file that says where the server is.
pub const FLAG: &str = "__folders-as-admin";
/// How long the helper lives with nothing asked of it.
const IDLE: Duration = Duration::from_secs(10 * 60);
/// How long the person has to answer the system's prompt.
const ANSWER: Duration = Duration::from_secs(3 * 60);
/// How long the helper has to call back once what started it is done, where it isn't waited for (Windows).
const STARTED: Duration = Duration::from_secs(20);
/// How long one listing is waited for: longer than [`super::list`] takes to give up by itself.
const LISTED: Duration = Duration::from_secs(40);
/// The most one answer may hold.
const MOST: u64 = 64 << 20;

/// What came of asking the system to start the helper.
#[derive(Debug)]
pub enum Raising {
    /// The prompt is shown. This process ends when it is refused.
    Asked(Child),
    /// There is no prompt to show here.
    Unavailable,
}

/// Why there are no administrator's rights to look with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NotRaised {
    /// The system can't ask here.
    Unavailable,
    /// The person said no, or didn't answer.
    Refused,
    /// The prompt is open already.
    Open,
}

/// Where the server is, for the helper.
#[derive(Serialize, Deserialize)]
struct Meeting {
    port: u16,
    /// What the helper says, so that the server knows it.
    token: String,
    /// What the server answers, so that the helper knows it: were the server gone, another program could have its port.
    answer: String,
}

/// The one question there is.
#[derive(Serialize, Deserialize)]
struct Ask {
    path: String,
    mode: Mode,
    hidden: bool,
}

/// The helper that runs, and the one sign-in it answers.
struct Held {
    session: i64,
    line: BufReader<TcpStream>,
}

/// The administrator's rights the server can ask the system for, to look into folders.
#[derive(Clone)]
pub struct FolderRights {
    raise: Arc<dyn Fn(&Path) -> Raising + Send + Sync>,
    held: Arc<Mutex<Option<Held>>>,
    open: Arc<Mutex<()>>,
}

impl std::fmt::Debug for FolderRights {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FolderRights").finish_non_exhaustive()
    }
}

impl FolderRights {
    /// Rights that `raise` asks the system for: it starts this program with [`FLAG`] and the file it is given.
    pub(crate) fn new(raise: impl Fn(&Path) -> Raising + Send + Sync + 'static) -> FolderRights {
        FolderRights { raise: Arc::new(raise), held: Arc::default(), open: Arc::default() }
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Option<Held>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether this sign-in has them now.
    pub(crate) fn on(&self, session: i64) -> bool {
        self.held().as_ref().is_some_and(|h| h.session == session && alive(h.line.get_ref()))
    }

    /// Lets them go, if this sign-in has them. The helper ends.
    pub(crate) fn end(&self, session: i64) {
        let mut held = self.held();
        if held.as_ref().is_some_and(|h| h.session == session) {
            *held = None;
            tracing::info!("looking into folders as an administrator has ended");
        }
    }

    /// Asks for them with the system's prompt, for this sign-in only, and waits for the answer.
    pub(crate) fn ask(&self, session: i64) -> Result<(), NotRaised> {
        let Ok(_open) = self.open.try_lock() else { return Err(NotRaised::Open) };
        let line = self.meet().unwrap_or_else(|error| {
            tracing::warn!(%error, "the helper that looks into folders couldn't be started");
            Err(NotRaised::Unavailable)
        })?;
        *self.held() = Some(Held { session, line });
        tracing::info!("an administrator looks into folders with the system's rights");
        Ok(())
    }

    /// Starts the helper and waits for it to call.
    fn meet(&self) -> std::io::Result<Result<BufReader<TcpStream>, NotRaised>> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let (token, answer) = (secret()?, secret()?);
        // A folder of its own that only this user can open; it goes when this returns, and the token with it.
        let mut private = tempfile::Builder::new();
        private.prefix("wittymediaserver-folders-");
        #[cfg(unix)]
        private.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));
        let folder = private.tempdir()?;
        let file = folder.path().join("server.json");
        let meeting = Meeting { port: listener.local_addr()?.port(), token: token.clone(), answer: answer.clone() };
        std::fs::write(&file, serde_json::to_vec(&meeting)?)?;

        let Raising::Asked(mut prompt) = (self.raise)(&file) else { return Ok(Err(NotRaised::Unavailable)) };
        let mut until = Instant::now() + ANSWER;
        let mut done = false;
        let met = loop {
            match listener.accept() {
                Ok((stream, _)) => {
                    if let Some(line) = known(stream, &token, &answer) {
                        break Ok(line);
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(e) => return Err(e),
            }
            if !done && let Some(status) = prompt.try_wait()? {
                if !status.success() {
                    break Err(NotRaised::Refused);
                }
                done = true;
                until = until.min(Instant::now() + STARTED);
            }
            if Instant::now() >= until {
                let _ = prompt.kill();
                break Err(NotRaised::Refused);
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        // It is waited for when it ends, so that no finished process is left behind.
        std::thread::spawn(move || prompt.wait());
        Ok(met)
    }

    /// [`super::list`] by the helper. `None` when this sign-in doesn't have the rights, or no longer.
    pub(crate) fn list(&self, session: i64, path: &str, mode: Mode, hidden: bool) -> Option<Result<Listing, Refused>> {
        let mut held = self.held();
        let line = &mut held.as_mut().filter(|h| h.session == session)?.line;
        let answer = say(line.get_mut(), &Ask { path: path.to_owned(), mode, hidden }).and_then(|()| hear(line));
        match answer {
            Ok(answer) => Some(answer),
            Err(error) => {
                // What it says after this would be the answer to another question.
                tracing::info!(%error, "the helper that looks into folders has gone");
                *held = None;
                None
            }
        }
    }
}

/// Whether the other side is still there.
fn alive(stream: &TcpStream) -> bool {
    if stream.set_nonblocking(true).is_err() {
        return false;
    }
    let there = matches!(stream.peek(&mut [0u8; 1]), Err(e) if e.kind() == ErrorKind::WouldBlock);
    stream.set_nonblocking(false).is_ok() && there
}

/// Text nobody can guess.
fn secret() -> std::io::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// The connection, when what called shows the token. It is told `answer`.
fn known(stream: TcpStream, token: &str, answer: &str) -> Option<BufReader<TcpStream>> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut line = BufReader::new(stream);
    let mut said = String::new();
    line.by_ref().take(token.len() as u64 + 1).read_line(&mut said).ok()?;
    if said.trim_end() != token {
        return None;
    }
    line.get_mut().write_all(format!("{answer}\n").as_bytes()).ok()?;
    line.get_ref().set_read_timeout(Some(LISTED)).ok()?;
    Some(line)
}

fn say<T: Serialize>(stream: &mut TcpStream, what: &T) -> std::io::Result<()> {
    let mut text = serde_json::to_vec(what)?;
    text.push(b'\n');
    stream.write_all(&text)
}

fn hear<T: for<'a> Deserialize<'a>>(line: &mut BufReader<TcpStream>) -> std::io::Result<T> {
    let mut text = Vec::new();
    line.by_ref().take(MOST).read_until(b'\n', &mut text)?;
    if text.last() != Some(&b'\n') {
        return Err(ErrorKind::UnexpectedEof.into());
    }
    Ok(serde_json::from_slice(&text)?)
}

/// Is the helper and ends, when this program was started as one. Called first in `main`, before anything is read or
/// opened: what runs with an administrator's rights does nothing but this.
pub fn run_if_asked() {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|first| first == FLAG) {
        let served = args.next().map(|file| serve(Path::new(&file), IDLE));
        std::process::exit(i32::from(!matches!(served, Some(Ok(())))));
    }
}

/// Lists folders for the server that `file` names until it lets go, or asks nothing for `idle`.
fn serve(file: &Path, idle: Duration) -> std::io::Result<()> {
    let meeting: Meeting = serde_json::from_slice(&std::fs::read(file)?)?;
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, meeting.port))?;
    stream.write_all(format!("{}\n", meeting.token).as_bytes())?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut line = BufReader::new(stream);
    let mut said = String::new();
    line.by_ref().take(meeting.answer.len() as u64 + 1).read_line(&mut said)?;
    if meeting.answer.is_empty() || said.trim_end() != meeting.answer {
        return Err(ErrorKind::PermissionDenied.into());
    }
    line.get_ref().set_read_timeout(Some(idle))?;
    while let Ok(ask) = hear::<Ask>(&mut line) {
        let answer = super::list(&ask.path, ask.mode, ask.hidden);
        say(line.get_mut(), &answer)?;
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A process that does nothing, in the place of the system's prompt. It says how the prompt was answered.
    fn prompt(yes: bool) -> Child {
        let (shell, flag) = if cfg!(windows) { ("cmd", "/c") } else { ("sh", "-c") };
        std::process::Command::new(shell).args([flag, if yes { "exit 0" } else { "exit 1" }]).spawn().unwrap()
    }

    /// Rights whose helper is a thread of the test, with the test's own rights: no system is asked for anything.
    fn granted(idle: Duration) -> FolderRights {
        FolderRights::new(move |file| {
            let file = file.to_owned();
            std::thread::spawn(move || serve(&file, idle));
            Raising::Asked(prompt(true))
        })
    }

    #[test]
    fn folders_are_listed_for_the_one_sign_in_that_asked_until_it_lets_go() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("a.txt"), "x").unwrap();
        let path = root.path().to_str().unwrap();
        let rights = granted(IDLE);
        assert!(!rights.on(7));
        assert!(rights.list(7, path, Mode::All, false).is_none(), "nothing was asked for yet");
        rights.ask(7).unwrap();
        assert!(rights.on(7) && !rights.on(8));
        let listing = rights.list(7, path, Mode::All, false).unwrap().unwrap();
        assert_eq!((listing.entries[0].name.as_str(), listing.entries[0].size), ("a.txt", Some(1)));
        let gone = rights.list(7, root.path().join("gone").to_str().unwrap(), Mode::All, false).unwrap();
        assert_eq!(gone.unwrap_err(), Refused::Missing);
        assert!(rights.list(8, path, Mode::All, false).is_none(), "another sign-in has nothing of it");
        rights.end(8);
        assert!(rights.on(7));
        rights.end(7);
        assert!(!rights.on(7) && rights.list(7, path, Mode::All, false).is_none());
    }

    #[test]
    fn a_no_and_no_prompt_give_nothing() {
        let no = FolderRights::new(|_| Raising::Asked(prompt(false)));
        assert_eq!(no.ask(1), Err(NotRaised::Refused));
        let none = FolderRights::new(|_| Raising::Unavailable);
        assert_eq!(none.ask(1), Err(NotRaised::Unavailable));
        assert!(!no.on(1) && !none.on(1));
    }

    #[test]
    fn the_helper_does_nothing_for_a_program_that_isnt_the_server() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("server.json");
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let meeting = Meeting { port, token: secret().unwrap(), answer: secret().unwrap() };
        std::fs::write(&file, serde_json::to_vec(&meeting).unwrap()).unwrap();
        let helper = std::thread::spawn(move || serve(&file, IDLE));
        let mut line = BufReader::new(listener.accept().unwrap().0);
        // It has the helper's token now, and gives that back with a question.
        let mut token = String::new();
        line.read_line(&mut token).unwrap();
        line.get_mut().write_all(token.as_bytes()).unwrap();
        let _ = say(line.get_mut(), &Ask { path: "/".into(), mode: Mode::All, hidden: true });
        assert_eq!(helper.join().unwrap().unwrap_err().kind(), ErrorKind::PermissionDenied);
        let mut rest = String::new();
        let _ = line.read_to_string(&mut rest);
        assert_eq!(rest, "", "nothing was listed for it");
    }

    #[test]
    fn what_doesnt_know_the_token_is_not_listened_to() {
        let rights = FolderRights::new(|file| {
            let meeting: Meeting = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, meeting.port)).unwrap();
            stream.write_all(b"let me in\n").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::metadata(file.parent().unwrap()).unwrap().permissions().mode();
                assert_eq!(mode & 0o077, 0, "nobody else can read where the token is");
            }
            Raising::Asked(prompt(false))
        });
        assert_eq!(rights.ask(1), Err(NotRaised::Refused));
    }

    #[test]
    fn a_helper_nobody_asks_anything_ends() {
        let rights = granted(Duration::from_millis(100));
        rights.ask(1).unwrap();
        let until = Instant::now() + Duration::from_secs(20);
        while rights.on(1) {
            assert!(Instant::now() < until, "it should have ended");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(rights.list(1, "/", Mode::All, false).is_none());
    }
}
