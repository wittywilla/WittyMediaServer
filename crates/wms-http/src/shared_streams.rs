// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which shared videos are being converted. Strangers start these, so there are never more than a few at once: the
//! people of the house keep the rest of the machine.

use std::{
    path::PathBuf,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use crate::play::Engine;

/// The most shared videos converted at once.
const MOST: usize = 2;

/// A stream nobody has asked for in this long gives its place to another. Whoever comes back to it starts it again.
const QUIET: Duration = Duration::from_secs(60);

/// A shared video's stream.
#[derive(Debug)]
pub(crate) struct Stream {
    id: String,
    link: i64,
    used: Instant,
    /// The list that joins its files, when it has several.
    list: Option<PathBuf>,
}

/// The streams there are.
#[derive(Debug)]
pub(crate) struct SharedStreams {
    streams: Mutex<Vec<Stream>>,
    /// Pictures that need FFmpeg are made one at a time.
    pub(crate) picture_turn: tokio::sync::Semaphore,
}

impl Default for SharedStreams {
    fn default() -> Self {
        SharedStreams { streams: Mutex::default(), picture_turn: tokio::sync::Semaphore::new(1) }
    }
}

impl SharedStreams {
    /// Asks for a place for the stream `id` of a link, or keeps the one it has. The streams that gave way are to be
    /// stopped; None when there is no place.
    pub(crate) fn admit(&self, id: &str, link: i64, now: Instant) -> Option<Vec<Stream>> {
        let mut streams = self.streams.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(stream) = streams.iter_mut().find(|s| s.id == id) {
            stream.used = now;
            return Some(Vec::new());
        }
        let quiet = |s: &mut Stream| now.saturating_duration_since(s.used) >= QUIET;
        // There are never more than MOST, so when one goes there is a place.
        let gone: Vec<Stream> = streams.extract_if(.., quiet).collect();
        if streams.len() >= MOST {
            return None;
        }
        streams.push(Stream { id: id.to_owned(), link, used: now, list: None });
        Some(gone)
    }

    /// Keeps the list a stream is made from, to take away with it.
    pub(crate) fn keep_list(&self, id: &str, list: PathBuf) {
        let mut streams = self.streams.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(stream) = streams.iter_mut().find(|s| s.id == id) {
            stream.list = Some(list);
        }
    }

    /// Takes one stream out.
    pub(crate) fn take(&self, id: &str) -> Vec<Stream> {
        self.streams.lock().unwrap_or_else(PoisonError::into_inner).extract_if(.., |s| s.id == id).collect()
    }

    /// Takes out every stream of a link that has ended.
    pub(crate) fn take_link(&self, link: i64) -> Vec<Stream> {
        self.streams.lock().unwrap_or_else(PoisonError::into_inner).extract_if(.., |s| s.link == link).collect()
    }
}

/// Stops streams that were taken out.
pub(crate) async fn stop(engine: &Engine, streams: Vec<Stream>) {
    for stream in streams {
        engine.sessions.stop(&stream.id).await;
        if let Some(list) = stream.list {
            let _ = tokio::fs::remove_file(list).await;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn ids(streams: Option<Vec<Stream>>) -> Option<Vec<String>> {
        streams.map(|list| list.into_iter().map(|s| s.id).collect())
    }

    #[test]
    fn a_few_streams_at_once_and_quiet_ones_give_way() {
        let streams = SharedStreams::default();
        let start = Instant::now();
        let at = |sec| start + Duration::from_secs(sec);
        assert_eq!(ids(streams.admit("a", 1, at(0))), Some(vec![]));
        assert_eq!(ids(streams.admit("b", 1, at(1))), Some(vec![]));
        assert_eq!(ids(streams.admit("c", 2, at(2))), None, "every place is taken");
        assert_eq!(ids(streams.admit("a", 1, at(50))), Some(vec![]), "one that is there stays");
        assert_eq!(ids(streams.admit("c", 2, at(62))), Some(vec!["b".into()]), "b was quiet for a minute");
        assert_eq!(ids(streams.admit("b", 1, at(63))), None);
        assert_eq!(ids(Some(streams.take_link(1))), Some(vec!["a".into()]));
        assert_eq!(ids(streams.admit("b", 1, at(64))), Some(vec![]));
        assert_eq!(ids(Some(streams.take("c"))), Some(vec!["c".into()]));
    }
}
