// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
    time::Duration,
};

use argon2::{
    Algorithm, Argon2, Block, Params, Version,
    password_hash::phc::{Output, ParamsString, PasswordHash, Salt},
};
use subtle::ConstantTimeEq;
use tokio::sync::oneshot;

use crate::Error;

/// Checked for a name that doesn't exist, so the answer takes as long. It has the parameters new hashes get, and it
/// doesn't matter what was hashed: with no account the answer is always no.
const NOBODY: &str = "$argon2id$v=19$m=19456,t=2,p=1$bm9ib2R5IGF0IGFsbA$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

/// The most a kept hash may ask for, in KiB of memory, passes and lanes. More is refused and never allocated.
const MOST_MEMORY_KIB: u32 = 64 << 10;
const MOST_PASSES: u32 = 10;
const MOST_LANES: u32 = 4;

/// Blocks (1 KiB each) set aside, though only those a hash needs are touched. Above 32 MiB, the most glibc ever
/// raises its threshold to, an allocation is always mapped on its own and goes back to the system when freed. A
/// 19 MiB one would be kept by the allocator after the first time.
const SET_ASIDE: usize = 33 << 10;

/// How many may wait in each line.
const ROOM: usize = 32;

/// How long the thread and its memory stay with nothing to do.
const IDLE: Duration = Duration::from_secs(10);

/// Who is waiting for a hash. Each has its own line, served in this order, so that sign-ins from elsewhere can't
/// hold up people who are signed in, or at home.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Turn {
    /// Changing or confirming a password or PIN, already signed in.
    SignedIn,
    /// Signing in on the home network or at the server.
    Home,
    /// Signing in from anywhere else.
    Away,
}

impl Turn {
    /// Where someone not signed in yet waits.
    pub(crate) fn from_home(home: bool) -> Turn {
        if home { Turn::Home } else { Turn::Away }
    }
}

/// Hashes and checks passwords with Argon2id, 19 MiB and two passes.
///
/// One thread does all of it, in one piece of memory, so a flood of sign-ins can't use up a small machine's memory.
/// It starts when first needed, and ends when idle, which gives the memory back.
#[derive(Debug)]
pub(crate) struct Passwords {
    queue: Arc<Queue>,
}

#[derive(Debug)]
struct Queue {
    state: Mutex<State>,
    more: Condvar,
    idle: Duration,
}

#[derive(Default)]
struct State {
    lines: [VecDeque<Box<dyn Job>>; 3],
    /// The thread, while there is one.
    worker: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State").field("waiting", &self.lines.each_ref().map(VecDeque::len)).finish_non_exhaustive()
    }
}

trait Job: Send {
    /// Whether whoever asked has stopped waiting.
    fn abandoned(&self) -> bool;
    fn run(self: Box<Self>, memory: &mut Memory);
}

struct Ask<W, T> {
    work: W,
    reply: oneshot::Sender<T>,
}

impl<W: FnOnce(&mut Memory) -> T + Send, T: Send> Job for Ask<W, T> {
    fn abandoned(&self) -> bool {
        self.reply.is_closed()
    }

    fn run(self: Box<Self>, memory: &mut Memory) {
        let Ask { work, reply } = *self;
        // Nobody to tell is fine: they stopped waiting meanwhile.
        let _ = reply.send(work(memory));
    }
}

/// The memory Argon2 works in, used again for each hash.
#[derive(Default)]
struct Memory(Vec<Block>);

impl Memory {
    fn blocks(&mut self, count: usize) -> Result<&mut [Block], Error> {
        if self.0.capacity() < count.max(SET_ASIDE) {
            self.0 = Vec::new();
            let room = self.0.try_reserve_exact(count.max(SET_ASIDE));
            room.map_err(|_| Error::Crypto("there isn't enough memory to check a password".into()))?;
        }
        if self.0.len() < count {
            self.0.resize(count, Block::new());
        }
        Ok(&mut self.0[..count])
    }

    fn argon(&mut self, argon: &Argon2<'_>, password: &str, salt: &[u8], out: &mut [u8]) -> Result<(), Error> {
        let blocks = self.blocks(argon.params().block_count())?;
        let done = argon.hash_password_into_with_memory(password.as_bytes(), salt, out, blocks);
        done.map_err(crypto)
    }
}

fn crypto(e: impl std::fmt::Display) -> Error {
    Error::Crypto(e.to_string())
}

/// A new hash of `password`, as a PHC string.
fn hash(memory: &mut Memory, password: &str) -> Result<String, Error> {
    let mut salt = [0; 16];
    getrandom::fill(&mut salt).map_err(crypto)?;
    let mut out = [0; Params::DEFAULT_OUTPUT_LEN];
    memory.argon(&Argon2::default(), password, &salt, &mut out)?;
    let hash = PasswordHash {
        algorithm: Algorithm::Argon2id.ident(),
        version: Some(Version::V0x13.into()),
        params: ParamsString::try_from(&Params::default()).map_err(crypto)?,
        salt: Some(Salt::new(&salt).map_err(crypto)?),
        hash: Some(Output::new(&out).map_err(crypto)?),
    };
    Ok(hash.to_string())
}

/// Whether `password` is what `stored` was made from, at the cost written in it.
fn verify(memory: &mut Memory, password: &str, stored: &str) -> Result<bool, Error> {
    let stored = PasswordHash::new(stored).map_err(crypto)?;
    let (Some(salt), Some(expected)) = (&stored.salt, &stored.hash) else {
        return Err(Error::Crypto("a kept password hash is incomplete".into()));
    };
    let algorithm = Algorithm::try_from(stored.algorithm.as_str()).map_err(crypto)?;
    let version = stored.version.map(Version::try_from).transpose().map_err(crypto)?.unwrap_or_default();
    let params = Params::try_from(&stored).map_err(crypto)?;
    if params.m_cost() > MOST_MEMORY_KIB || params.t_cost() > MOST_PASSES || params.p_cost() > MOST_LANES {
        return Err(Error::Crypto("a kept password hash asks for too much work".into()));
    }
    let mut out = [0; Output::MAX_LENGTH];
    let out = &mut out[..expected.len()];
    memory.argon(&Argon2::new(algorithm, version, params), password, salt, out)?;
    Ok(out.ct_eq(expected.as_bytes()).into())
}

impl Passwords {
    pub(crate) fn new() -> Self {
        Passwords::idling(IDLE)
    }

    fn idling(idle: Duration) -> Self {
        Passwords { queue: Arc::new(Queue { state: Mutex::default(), more: Condvar::new(), idle }) }
    }

    pub(crate) async fn hash(&self, turn: Turn, password: String) -> Result<String, Error> {
        self.ask(turn, move |memory| hash(memory, &password)).await?
    }

    /// The two keys a code that signs a device in becomes: one to look it up by, and one to prove knowing it. See
    /// `pairing.rs`.
    pub(crate) async fn code_keys(&self, code: String) -> Result<crate::pairing::Keys, Error> {
        // It makes its own 32 MiB, so what is kept for passwords goes first.
        let keys = move |memory: &mut Memory| {
            *memory = Memory::default();
            crate::pairing::code_keys(&code)
        };
        self.ask(Turn::SignedIn, keys).await?
    }

    /// Whether `password` is the one `stored` was made from. With none stored it takes as long, and is never right.
    pub(crate) async fn check(&self, turn: Turn, password: String, stored: Option<String>) -> Result<bool, Error> {
        let exists = stored.is_some();
        let right = self.ask(turn, move |memory| verify(memory, &password, stored.as_deref().unwrap_or(NOBODY)));
        Ok(right.await?? && exists)
    }

    /// Has the thread do `work` when its turn comes. Refused at once if the line is full.
    async fn ask<T: Send + 'static>(
        &self,
        turn: Turn,
        work: impl FnOnce(&mut Memory) -> T + Send + 'static,
    ) -> Result<T, Error> {
        let (reply, answer) = oneshot::channel();
        self.queue.push(turn, Box::new(Ask { work, reply }))?;
        answer.await.map_err(|_| Error::Crypto("hashing a password was cut off".into()))
    }
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn push(self: &Arc<Self>, turn: Turn, job: Box<dyn Job>) -> Result<(), Error> {
        let mut state = self.lock();
        let line = &mut state.lines[turn as usize];
        // Those who gave up leave their place to others.
        line.retain(|j| !j.abandoned());
        if line.len() >= ROOM {
            return Err(Error::Busy);
        }
        line.push_back(job);
        if state.worker.as_ref().is_none_or(JoinHandle::is_finished) {
            let queue = Arc::clone(self);
            let thread = std::thread::Builder::new().name("passwords".into()).spawn(move || queue.work());
            match thread {
                Ok(thread) => state.worker = Some(thread),
                Err(e) => {
                    state.lines = Default::default();
                    return Err(crypto(e));
                }
            }
        }
        self.more.notify_one();
        Ok(())
    }

    /// The thread's whole life: jobs in turn, until there have been none for a while.
    fn work(&self) {
        let mut memory = Memory::default();
        let mut state = self.lock();
        loop {
            if let Some(job) = state.lines.iter_mut().find_map(VecDeque::pop_front) {
                drop(state);
                if !job.abandoned() {
                    job.run(&mut memory);
                }
                // A kept hash that needed more than usual doesn't leave it all held.
                if memory.0.len() > Params::default().block_count() {
                    memory = Memory::default();
                }
                state = self.lock();
                continue;
            }
            let empty = |s: &mut State| s.lines.iter().all(VecDeque::is_empty);
            let waited = self.more.wait_timeout_while(state, self.idle, empty);
            let (woken, time) = waited.unwrap_or_else(PoisonError::into_inner);
            state = woken;
            if time.timed_out() && empty(&mut state) {
                state.worker = None;
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use argon2::password_hash::{PasswordHasher, PasswordVerifier};
    use std::sync::mpsc;

    use super::*;

    /// Keeps the thread busy until the sender is used or dropped, and comes back once it has started.
    async fn hold(passwords: &Passwords) -> mpsc::Sender<()> {
        let (go, wait) = mpsc::channel::<()>();
        let (started, running) = oneshot::channel();
        let (reply, held) = oneshot::channel();
        let work = move |_: &mut Memory| {
            // Kept while it runs, so it doesn't count as given up.
            let _held = held;
            let _ = started.send(());
            let _ = wait.recv();
        };
        passwords.queue.push(Turn::SignedIn, Box::new(Ask { work, reply })).expect("room");
        running.await.expect("started");
        go
    }

    fn waiting(passwords: &Passwords) -> usize {
        passwords.queue.lock().lines.iter().map(VecDeque::len).sum()
    }

    /// Puts a job in a line that notes its name when it runs.
    fn note(
        passwords: &Passwords,
        turn: Turn,
        name: &'static str,
        ran: &Arc<Mutex<Vec<&'static str>>>,
    ) -> Result<oneshot::Receiver<()>, Error> {
        let (reply, answer) = oneshot::channel();
        let ran = Arc::clone(ran);
        let work = move |_: &mut Memory| ran.lock().expect("lock").push(name);
        passwords.queue.push(turn, Box::new(Ask { work, reply }))?;
        Ok(answer)
    }

    #[tokio::test]
    async fn many_at_once_all_get_their_answer() {
        let passwords = Arc::new(Passwords::new());
        let stored = passwords.hash(Turn::SignedIn, "right".into()).await.expect("hash");
        let all: Vec<_> = (0..24)
            .map(|n| {
                let (passwords, stored) = (Arc::clone(&passwords), stored.clone());
                let password = if n % 2 == 0 { "right" } else { "wrong" };
                let turn = [Turn::SignedIn, Turn::Home, Turn::Away][n % 3];
                tokio::spawn(async move { (n, passwords.check(turn, password.into(), Some(stored)).await) })
            })
            .collect();
        for one in all {
            let (n, right) = one.await.expect("joined");
            assert_eq!(right.expect("checked"), n % 2 == 0);
        }
    }

    #[tokio::test]
    async fn a_full_line_refuses_and_other_lines_still_take_more() {
        let passwords = Passwords::new();
        let go = hold(&passwords).await;
        let ran = Arc::default();
        let held: Vec<_> = (0..ROOM).map(|_| note(&passwords, Turn::Away, "away", &ran).expect("room")).collect();
        assert!(matches!(note(&passwords, Turn::Away, "away", &ran), Err(Error::Busy)));
        let home = note(&passwords, Turn::Home, "home", &ran).expect("home has its own line");
        drop(go);
        home.await.expect("ran");
        for one in held {
            one.await.expect("ran");
        }
    }

    #[tokio::test]
    async fn signed_in_goes_first_then_home_then_away() {
        let passwords = Passwords::new();
        let go = hold(&passwords).await;
        let ran = Arc::new(Mutex::new(Vec::new()));
        let away = note(&passwords, Turn::Away, "away", &ran).expect("room");
        let home = note(&passwords, Turn::Home, "home", &ran).expect("room");
        let signed_in = note(&passwords, Turn::SignedIn, "signed in", &ran).expect("room");
        drop(go);
        for one in [away, home, signed_in] {
            one.await.expect("ran");
        }
        assert_eq!(*ran.lock().expect("lock"), ["signed in", "home", "away"]);
    }

    #[tokio::test]
    async fn giving_up_leaves_nothing_to_do() {
        let passwords = Passwords::new();
        let go = hold(&passwords).await;
        let ran = Arc::new(Mutex::new(Vec::new()));
        for _ in 0..ROOM {
            drop(note(&passwords, Turn::Away, "gave up", &ran).expect("room"));
        }
        let stayed = note(&passwords, Turn::Away, "stayed", &ran).expect("their places are free");
        assert_eq!(waiting(&passwords), 1);
        drop(go);
        stayed.await.expect("ran");
        assert_eq!(*ran.lock().expect("lock"), ["stayed"]);
    }

    #[tokio::test]
    async fn the_thread_ends_when_idle_and_starts_again() {
        let passwords = Passwords::idling(Duration::from_millis(20));
        assert!(passwords.queue.lock().worker.is_none(), "not started before it's needed");
        for _ in 0..2 {
            assert!(!passwords.check(Turn::Home, "x".into(), None).await.expect("checked"));
            let mut ended = false;
            for _ in 0..500 {
                ended = passwords.queue.lock().worker.is_none();
                if ended {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(ended);
        }
    }

    #[tokio::test]
    async fn hashes_are_the_same_kind_the_library_makes_and_reads() {
        let passwords = Passwords::new();
        let ours = passwords.hash(Turn::SignedIn, "secret".into()).await.expect("hash");
        assert!(ours.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"), "{ours}");
        let read = PasswordHash::new(&ours).expect("a PHC string");
        Argon2::default().verify_password(b"secret", &read).expect("the library agrees");
        let theirs = Argon2::default().hash_password(b"secret").expect("hash").to_string();
        assert!(passwords.check(Turn::Home, "secret".into(), Some(theirs.clone())).await.expect("checked"));
        assert!(!passwords.check(Turn::Home, "Secret".into(), Some(theirs)).await.expect("checked"));
        // A hash made with less keeps working at its own cost.
        let small = Params::new(8 << 10, 1, 1, None).expect("params");
        let small = Argon2::new(Algorithm::Argon2id, Version::V0x13, small);
        let small = small.hash_password(b"secret").expect("hash").to_string();
        assert!(passwords.check(Turn::Home, "secret".into(), Some(small)).await.expect("checked"));
    }

    #[tokio::test]
    async fn a_hash_that_asks_for_too_much_is_refused() {
        let passwords = Passwords::new();
        for cost in ["m=4194304,t=2,p=1", "m=19456,t=4000000,p=1", "m=19456,t=2,p=200"] {
            let stored = NOBODY.replace("m=19456,t=2,p=1", cost);
            let answer = passwords.check(Turn::Home, "x".into(), Some(stored)).await;
            assert!(matches!(answer, Err(Error::Crypto(_))), "{cost}: {answer:?}");
        }
    }

    #[test]
    fn the_stand_in_for_nobody_costs_what_a_real_one_does() {
        let nobody = PasswordHash::new(NOBODY).expect("a PHC string");
        let params = Params::try_from(&nobody).expect("params");
        let usual = Params::default();
        assert_eq!(
            (params.m_cost(), params.t_cost(), params.p_cost(), params.output_len()),
            (usual.m_cost(), usual.t_cost(), usual.p_cost(), Some(Params::DEFAULT_OUTPUT_LEN)),
        );
    }
}
