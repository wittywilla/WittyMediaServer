// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The jobs waiting: one runs at a time, sixteen wait, and a quick version goes ahead of the long
//! separations. The runner ends when there is nothing left.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};

/// The most jobs waiting behind the one running.
pub(crate) const MAX_WAITING: usize = 16;

type Job = Pin<Box<dyn Future<Output = ()> + Send>>;

struct Entry {
    key: String,
    quick: bool,
    job: Job,
}

#[derive(Default)]
struct Inner {
    waiting: VecDeque<Entry>,
    running: Option<String>,
    runner: bool,
}

/// What became of a job offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pushed {
    Queued,
    Already,
    Full,
}

#[derive(Default)]
pub(crate) struct Queue {
    inner: Mutex<Inner>,
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether a job of this key is running or waiting.
    pub fn holds(&self, key: &str) -> bool {
        let q = self.lock();
        q.running.as_deref() == Some(key) || q.waiting.iter().any(|e| e.key == key)
    }

    /// Whether anything is running or waiting.
    pub fn busy(&self) -> bool {
        let q = self.lock();
        q.running.is_some() || !q.waiting.is_empty()
    }

    /// Drops what is waiting.
    pub fn clear(&self) {
        let waiting = std::mem::take(&mut self.lock().waiting);
        drop(waiting);
    }

    pub fn push(self: &Arc<Self>, key: String, quick: bool, job: impl Future<Output = ()> + Send + 'static) -> Pushed {
        let mut q = self.lock();
        if q.running.as_deref() == Some(key.as_str()) || q.waiting.iter().any(|e| e.key == key) {
            return Pushed::Already;
        }
        if q.waiting.len() >= MAX_WAITING {
            return Pushed::Full;
        }
        let at = match quick {
            true => q.waiting.iter().position(|e| !e.quick).unwrap_or(q.waiting.len()),
            false => q.waiting.len(),
        };
        q.waiting.insert(at, Entry { key, quick, job: Box::pin(job) });
        if !q.runner {
            q.runner = true;
            tokio::spawn(self.clone().drain());
        }
        Pushed::Queued
    }

    async fn drain(self: Arc<Self>) {
        loop {
            let job = {
                let mut q = self.lock();
                match q.waiting.pop_front() {
                    Some(e) => {
                        q.running = Some(e.key);
                        e.job
                    }
                    None => {
                        q.running = None;
                        q.runner = false;
                        return;
                    }
                }
            };
            // Its own task, so a panic in one job doesn't stop the queue.
            let _ = tokio::spawn(job).await;
            self.lock().running = None;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::time::Duration;

    use tokio::sync::{mpsc, oneshot};

    use super::*;

    #[tokio::test]
    async fn one_at_a_time_sixteen_waiting_and_quick_ones_first() {
        let q = Arc::new(Queue::default());
        let (tx, mut ran) = mpsc::unbounded_channel();
        let (open, gate) = oneshot::channel::<()>();
        let t = tx.clone();
        assert_eq!(
            q.push("first".into(), false, async move {
                let _ = gate.await;
                let _ = t.send("first".to_owned());
            }),
            Pushed::Queued
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
        for i in 0..MAX_WAITING {
            let (t, key) = (tx.clone(), format!("real{i}"));
            let quick = i == MAX_WAITING - 1;
            assert_eq!(
                q.push(key.clone(), quick, async move {
                    let _ = t.send(key);
                }),
                Pushed::Queued
            );
        }
        assert_eq!(q.push("first".into(), false, async {}), Pushed::Already);
        assert_eq!(q.push("real3".into(), false, async {}), Pushed::Already);
        assert_eq!(q.push("more".into(), true, async {}), Pushed::Full);
        assert!(ran.try_recv().is_err() && q.busy() && q.holds("real0"));
        open.send(()).unwrap();
        let mut got = Vec::new();
        for _ in 0..=MAX_WAITING {
            got.push(ran.recv().await.unwrap());
        }
        assert_eq!(got[..3], ["first", "real15", "real0"]);
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!q.busy());
        // A job that panics doesn't stop the ones after it.
        q.push("bad".into(), false, async { panic!("on purpose") });
        let t = tx.clone();
        q.push("after".into(), false, async move {
            let _ = t.send("after".into());
        });
        assert_eq!(ran.recv().await.unwrap(), "after");
    }
}
