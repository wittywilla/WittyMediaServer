// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A few turns at heavy work: resizing a picture, running FFmpeg. How many comes from the machine class the caller
/// read (one on a tiny machine), and a request waits for a turn, so a page of new posters cannot decode a dozen
/// pictures at once. Cloning shares the same turns.
#[derive(Clone, Debug)]
pub struct Slots(Arc<(Mutex<usize>, Condvar)>);

/// A turn, given back when dropped.
#[derive(Debug)]
pub struct Turn(Arc<(Mutex<usize>, Condvar)>);

impl Slots {
    /// Makes `n` turns (at least one).
    pub fn new(n: usize) -> Self {
        Self(Arc::new((Mutex::new(n.max(1)), Condvar::new())))
    }

    /// Waits for a turn. Call from a thread that may block (`spawn_blocking`), never from an async task.
    pub fn take(&self) -> Turn {
        let (m, cv) = &*self.0;
        let mut free = lock(m);
        while *free == 0 {
            free = cv.wait(free).unwrap_or_else(PoisonError::into_inner);
        }
        *free -= 1;
        Turn(self.0.clone())
    }

    /// A turn if one is free right now.
    pub fn try_take(&self) -> Option<Turn> {
        let mut free = lock(&self.0.0);
        if *free == 0 {
            return None;
        }
        *free -= 1;
        Some(Turn(self.0.clone()))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        *lock(&self.0.0) += 1;
        self.0.1.notify_one();
    }
}

type Outcome = Option<Result<(), String>>;
type Cell = Arc<(Mutex<Outcome>, Condvar)>;

/// Work done once however many ask for it at the same time: the first caller does it, the rest wait for its answer.
#[derive(Debug, Default)]
pub(crate) struct Flights(Mutex<HashMap<String, Cell>>);

impl Flights {
    /// Runs `work` unless the same `key` is already being worked on, in which case this waits for that and returns
    /// its answer. `true` in the first place says this call did the work.
    pub fn once(&self, key: &str, work: impl FnOnce() -> Result<(), String>) -> (bool, Result<(), String>) {
        let (cell, leader) = {
            let mut map = lock(&self.0);
            match map.get(key) {
                Some(c) => (c.clone(), false),
                None => {
                    let c = Arc::new((Mutex::new(None), Condvar::new()));
                    map.insert(key.to_string(), c.clone());
                    (c, true)
                }
            }
        };
        if leader {
            // A panic in the work must still release everyone who waits.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
                .unwrap_or_else(|_| Err("could not read this file".to_string()));
            lock(&self.0).remove(key);
            *lock(&cell.0) = Some(result.clone());
            cell.1.notify_all();
            (true, result)
        } else {
            let mut done = lock(&cell.0);
            while done.is_none() {
                done = cell.1.wait(done).unwrap_or_else(PoisonError::into_inner);
            }
            (false, done.clone().unwrap_or(Ok(())))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[test]
    fn turns_are_limited_and_given_back() {
        let s = Slots::new(2);
        let a = s.take();
        let _b = s.take();
        assert!(s.try_take().is_none());
        drop(a);
        assert!(s.try_take().is_some());
    }

    #[test]
    fn a_zero_machine_still_has_one_turn() {
        assert!(Slots::new(0).try_take().is_some());
    }

    #[test]
    fn work_is_done_once_however_many_ask() {
        let flights = Arc::new(Flights::default());
        let runs = Arc::new(AtomicUsize::new(0));
        let handles: Vec<_> = (0..6)
            .map(|_| {
                let (f, r) = (flights.clone(), runs.clone());
                std::thread::spawn(move || {
                    f.once("k", || {
                        r.fetch_add(1, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(150));
                        Ok(())
                    })
                })
            })
            .collect();
        for h in handles {
            assert!(h.join().unwrap().1.is_ok());
        }
        // Threads that started after the work ended may run it again, but never all six.
        assert!(runs.load(Ordering::SeqCst) < 6);
    }

    #[test]
    fn a_panic_releases_the_waiters() {
        let f = Flights::default();
        let (_, r) = f.once("k", || panic!("bad file"));
        assert!(r.is_err());
        assert!(f.once("k", || Ok(())).1.is_ok());
    }
}
