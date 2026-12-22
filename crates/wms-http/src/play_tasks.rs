// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A playback's conversion in the list of tasks: what plays, whose it is, how far it is converted and how fast, for
//! administrators and, where the owner lets people see tasks, the viewer it belongs to. It is there while the playback is, and leaves no history. Everything it
//! says comes from what the conversion itself tells, so a stream that rests costs nothing.

use std::{future::poll_fn, pin::pin, task::Poll, time::Duration};

use tokio::{sync::watch, time::Instant};
use wms_core::{Progress, TaskSpec, Unfinished};
use wms_play::hls::{News, Spec};

use crate::{App, play::Entry};

/// What a conversion makes, in a word fit to begin a sentence.
pub(crate) fn makes(spec: &Spec) -> &'static str {
    let picture = !spec.copy_video && !spec.no_video;
    let sound = spec.audio.as_ref().is_some_and(|a| !a.copy);
    match (picture, sound) {
        (true, true) => "Picture and sound",
        (true, false) => "Picture",
        (false, true) => "Sound",
        (false, false) => "Container",
    }
}

/// One step of a ladder, or the only stream of a playback.
struct Stream {
    news: watch::Receiver<News>,
    /// How many pieces the whole title is.
    pieces: u32,
}

/// The next stream that has something to say, and whether it is still there. Never, when there are none.
async fn heard(streams: &mut [Stream]) -> (usize, bool) {
    let mut waits: Vec<_> = streams.iter_mut().map(|s| Box::pin(s.news.changed())).collect();
    poll_fn(|cx| {
        for (n, wait) in waits.iter_mut().enumerate() {
            if let Poll::Ready(told) = wait.as_mut().poll(cx) {
                return Poll::Ready((n, told.is_ok()));
            }
        }
        Poll::Pending
    })
    .await
}

fn tell(progress: &Progress, makes: &str, news: &News, pieces: u32) {
    let detail = if news.encoder.is_empty() {
        "Waiting for the player to ask for it".to_owned()
    } else if news.running && news.speed > 0.0 {
        format!("{makes} converted with {}, at {:.1} times the speed it plays", news.encoder, news.speed)
    } else if news.running {
        format!("{makes} converted with {}", news.encoder)
    } else if news.ready >= pieces {
        "Converted to the end".to_owned()
    } else {
        "Resting until the player gets nearer".to_owned()
    };
    progress.report_work(i64::from(news.ready), Some(i64::from(pieces)), "pieces", &detail);
}

impl App {
    /// Puts a playback that is converted in the list of tasks, until it ends. `plays` is what plays, and `makes` what is
    /// made of it. Playing never waits for it, and goes on when the task can't be kept.
    pub(crate) fn list_conversion(&self, id: &str, entry: &Entry, plays: &str, makes: &'static str) {
        let mut streams: Vec<Stream> = Vec::new();
        if let Some(engine) = self.engine.get() {
            let sessions = entry.sessions.iter().filter_map(|id| engine.sessions.get(id));
            streams.extend(sessions.map(|s| Stream { news: s.news(), pieces: s.segment_count() }));
        }
        let told_by_streams = !streams.is_empty();
        let mut ended = entry.cut.subscribe();
        let playing = entry.playing.clone();
        let (playbacks, id) = (self.playbacks.clone(), id.to_owned());
        let spec = TaskSpec {
            key: Some(id.clone()),
            admin_only: false,
            private: true,
            by: Some(entry.account),
            ..TaskSpec::new("transcode", format!("Converting {plays}"))
        };
        let work = move |progress: Progress| async move {
            match streams.first() {
                Some(first) => {
                    let news = first.news.borrow().clone();
                    tell(&progress, makes, &news, first.pieces);
                }
                None => progress.report(None, format!("{makes} converted as it plays")),
            }
            let mut time_up = pin!(async {
                match &playing {
                    Some(playing) => playing.ended().await,
                    None => std::future::pending().await,
                }
            });
            // A playback nobody asks for ends by itself: looked at when that falls due, and at no other time.
            let mut look = Instant::now();
            loop {
                tokio::select! {
                    () = progress.stopped() => {
                        if let Some(entry) = playbacks.remove(&id) {
                            entry.stop().await;
                        }
                        return Err(Unfinished::Cancelled);
                    }
                    // It is told only by going away.
                    _ = ended.changed() => return Ok(String::new()),
                    () = &mut time_up => return Ok(String::new()),
                    () = tokio::time::sleep_until(look) => match playbacks.left(&id) {
                        Some(left) => look = Instant::now() + left.max(Duration::from_millis(50)),
                        None => return Ok(String::new()),
                    },
                    (n, there) = heard(&mut streams), if told_by_streams => {
                        let news = streams[n].news.borrow_and_update().clone();
                        if !there || news.over {
                            streams.remove(n);
                            if streams.is_empty() {
                                return Ok(String::new());
                            }
                        } else if news.running || !streams.iter().any(|s| s.news.borrow().running) {
                            // A step of a ladder that comes to rest is not what the player is on.
                            tell(&progress, makes, &news, streams[n].pieces);
                        }
                    }
                }
            }
        };
        let core = self.core.clone();
        tokio::spawn(async move {
            if let Err(error) = core.start_task(spec, work).await {
                tracing::warn!(%error, "a conversion isn't in the list of tasks");
            }
        });
    }
}
