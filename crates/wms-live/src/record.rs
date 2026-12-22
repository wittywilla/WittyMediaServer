// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Recording a live stream to a file: what came, as it came. Nothing is converted, so it costs next to nothing. A source
//! that drops is opened again and goes on in the same file, with the break marked in the stream.

use std::{collections::HashSet, path::PathBuf, process::Stdio, sync::Arc, time::Duration};

use tokio::{
    fs::OpenOptions,
    io::{AsyncReadExt, AsyncWriteExt, BufWriter},
    sync::watch,
    time::Instant,
};
use wms_media::{Child, Tools};
use wms_mpegts::PACKET_SIZE;

use crate::{
    feed::Feed,
    session::{TRIES, pause, told},
    source::{End, Open, Origin, gated},
};

/// A source that sent for this long ran well: the next drop is the first of a new row.
const RAN_WELL: Duration = Duration::from_secs(2);

/// The file a recording goes to.
#[derive(Debug, Clone)]
pub struct RecordTo {
    /// Where.
    pub path: PathBuf,
    /// Go on at the end of the file that is there, rather than making a new one.
    pub append: bool,
}

/// Records until the stream ends for good or `stop` says so, and says why it ended. A source that drops is opened again;
/// five failures in a row end the recording.
pub async fn record(tools: &Tools, origin: Origin, to: &RecordTo, mut stop: watch::Receiver<bool>) -> End {
    let mut how = OpenOptions::new();
    if to.append {
        how.append(true)
    } else {
        how.write(true).create_new(true)
    };
    let file = match how.open(&to.path).await {
        Ok(f) => f,
        Err(error) => {
            tracing::warn!(%error, "a recording's file can't be written");
            return End::Disk;
        }
    };
    let there = file.metadata().await.is_ok_and(|m| m.len() > 0);
    let mut out = Out { to: BufWriter::with_capacity(256 << 10, file), rest: Vec::new(), marked: None, written: 0 };
    // What was there already ends before what comes now.
    if there {
        out.broke();
    }
    let work = async {
        match origin {
            Origin::Transport(o) => transport(o, &mut out).await,
            Origin::Playlist { url, home, dash } => playlist(tools, url.as_str(), (home, dash), &mut out).await,
            Origin::Playout(_) => End::Refused,
        }
    };
    let why = tokio::select! {
        biased;
        () = told(&mut stop) => End::Stopped,
        why = work => why,
    };
    match out.finish().await {
        Ok(()) => why,
        Err(_) => End::Disk,
    }
}

/// The file, written a transport packet at a time, so a break can be marked in it.
struct Out {
    to: BufWriter<tokio::fs::File>,
    /// The start of a packet that isn't all here yet.
    rest: Vec<u8>,
    /// After a break: the streams that have been told of it.
    marked: Option<HashSet<u16>>,
    /// Bytes written by this recording.
    written: usize,
}

impl Out {
    /// What comes next doesn't follow what came before.
    fn broke(&mut self) {
        self.rest.clear();
        self.marked = Some(HashSet::new());
    }

    async fn write(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.rest.extend_from_slice(bytes);
        let mut out = Vec::with_capacity(self.rest.len() + PACKET_SIZE);
        let mut at = 0;
        while self.rest.len() - at >= PACKET_SIZE {
            let p = &self.rest[at..at + PACKET_SIZE];
            if p[0] != 0x47 {
                out.push(p[0]);
                at += 1;
                continue;
            }
            let pid = u16::from_be_bytes([p[1] & 0x1f, p[2]]);
            // The null stream carries nothing to break.
            if pid != 0x1fff && self.marked.as_mut().is_some_and(|m| m.insert(pid)) {
                out.extend(discontinuity(pid, p[3] & 0x0f));
            }
            out.extend_from_slice(p);
            at += PACKET_SIZE;
        }
        self.rest.drain(..at);
        self.written += out.len();
        self.to.write_all(&out).await
    }

    async fn finish(&mut self) -> std::io::Result<()> {
        let rest = std::mem::take(&mut self.rest);
        self.to.write_all(&rest).await?;
        self.to.flush().await
    }
}

/// A packet with no payload that says a stream's clock and counter don't go on from before (ISO 13818-1, 2.4.3.5).
fn discontinuity(pid: u16, counter: u8) -> [u8; PACKET_SIZE] {
    let mut p = [0xff; PACKET_SIZE];
    let [high, low] = pid.to_be_bytes();
    // Adaptation field alone, 183 bytes of it, with the discontinuity indicator.
    p[..6].copy_from_slice(&[0x47, high, low, 0x20 | counter, 183, 0x80]);
    p
}

async fn transport(from: Arc<dyn Open>, out: &mut Out) -> End {
    let mut feed = Feed::new(from.clone());
    let mut tries = 0;
    loop {
        let (mut first, mut last) = (None, Instant::now());
        let ended = loop {
            match feed.raw().await {
                Ok(Some(b)) => {
                    last = Instant::now();
                    first.get_or_insert(last);
                    if out.write(&b).await.is_err() {
                        return End::Disk;
                    }
                }
                Ok(None) => break End::Done,
                Err(End::Unreachable) => break End::Unreachable,
                Err(why) => return why,
            }
        };
        if ended == End::Done && from.ended_whole() {
            return End::Done;
        }
        if first.is_some_and(|f| last - f >= RAN_WELL) {
            tries = 0;
        }
        tries += 1;
        if tries >= TRIES {
            return End::Unreachable;
        }
        tokio::time::sleep(pause(tries)).await;
        if out.written > 0 {
            out.broke();
        }
    }
}

async fn playlist(tools: &Tools, address: &str, (home, dash): (bool, bool), out: &mut Out) -> End {
    let mut tries = 0;
    loop {
        let (began, before) = (Instant::now(), out.written);
        match playlist_once(tools, address, (home, dash), out).await {
            End::Unreachable => {}
            why => return why,
        }
        // Only what this try sent counts: one that hung and gave nothing ran badly.
        if out.written > before && began.elapsed() >= RAN_WELL {
            tries = 0;
        }
        tries += 1;
        if tries >= TRIES {
            return End::Unreachable;
        }
        tokio::time::sleep(pause(tries)).await;
        if out.written > 0 {
            out.broke();
        }
    }
}

async fn playlist_once(tools: &Tools, address: &str, (home, dash): (bool, bool), out: &mut Out) -> End {
    let Ok((_gate, input, refused, _)) = gated(address, home, dash).await else { return End::Unreachable };
    let mut args = wms_media::proc::args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
    args.extend(input.iter().map(Into::into));
    args.extend(wms_media::proc::args(["-map", "0:v?", "-map", "0:a?", "-c", "copy", "-f", "mpegts", "pipe:1"]));
    let Ok(mut child) = Child::spawn(&tools.ffmpeg, &args, false, Stdio::piped(), Stdio::null()) else {
        return End::Refused;
    };
    let Some(mut from) = child.inner_mut().stdout.take() else { return End::Refused };
    let mut buf = vec![0; 64 << 10];
    let mut any = false;
    while let Ok(n @ 1..) = from.read(&mut buf).await {
        any = true;
        if out.write(&buf[..n]).await.is_err() {
            return End::Disk;
        }
    }
    let why = *refused.borrow();
    match (why, child.wait().await) {
        (Some(why), _) => why,
        (None, Ok(s)) if s.success() && any => End::Done,
        _ => End::Unreachable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_break_is_a_packet_with_the_indicator_and_no_payload() {
        let p = discontinuity(0x1234, 7);
        assert_eq!(p[..6], [0x47, 0x12, 0x34, 0x27, 183, 0x80]);
        assert!(p[6..].iter().all(|b| *b == 0xff));
    }
}
