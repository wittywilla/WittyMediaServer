// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Recording a live stream to a file: what came, as it came. Nothing is converted, so it costs next to nothing.

use std::{path::PathBuf, process::Stdio};

use tokio::{
    fs::OpenOptions,
    io::{AsyncReadExt, AsyncWriteExt, BufWriter},
    sync::watch,
};
use wms_media::{Child, Tools};

use crate::{
    feed::Feed,
    session::told,
    source::{End, Origin, gated},
};

/// The file a recording goes to.
#[derive(Debug, Clone)]
pub struct RecordTo {
    /// Where.
    pub path: PathBuf,
    /// Go on at the end of the file that is there, rather than making a new one.
    pub append: bool,
}

/// Records until the stream ends or `stop` says so, and says why it ended. A stream that drops ends the recording: who
/// asked for it knows whether to go on in the same file.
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
    let mut out = BufWriter::with_capacity(256 << 10, file);
    let work = async {
        match origin {
            Origin::Transport(o) => transport(Feed::new(o), &mut out).await,
            Origin::Playlist { url, home, dash } => playlist(tools, url.as_str(), (home, dash), &mut out).await,
            Origin::Playout(_) => End::Refused,
        }
    };
    let why = tokio::select! {
        biased;
        () = told(&mut stop) => End::Stopped,
        why = work => why,
    };
    match out.flush().await {
        Ok(()) => why,
        Err(_) => End::Disk,
    }
}

type Out = BufWriter<tokio::fs::File>;

async fn transport(mut feed: Feed, out: &mut Out) -> End {
    loop {
        match feed.raw().await {
            Ok(Some(b)) => {
                if out.write_all(&b).await.is_err() {
                    return End::Disk;
                }
            }
            Ok(None) => return End::Done,
            Err(why) => return why,
        }
    }
}

async fn playlist(tools: &Tools, address: &str, (home, dash): (bool, bool), out: &mut Out) -> End {
    let Ok((_gate, input, refused)) = gated(address, home, dash).await else { return End::Unreachable };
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
        if out.write_all(&buf[..n]).await.is_err() {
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
