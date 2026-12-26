// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a live stream is made from.

use std::{
    future::Future,
    io,
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use bytes::Bytes;
use futures_util::Stream;
use http_body_util::BodyExt;
use tokio::sync::{Notify, watch};
use url::Url;
use wms_hlsgate::{
    Body, GateOptions, HlsGate, NetClient, Reach, SCRAMBLED_REASON, Upstream, UpstreamRequest, looks_like_hls,
};
use wms_play::hls::Input;

/// A boxed future.
pub type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Bytes as they arrive.
pub type Bytestream = Pin<Box<dyn Stream<Item = io::Result<Bytes>> + Send>>;

/// Why a live stream or a recording ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// Its playout or its source came to its end.
    Done,
    /// It was stopped, or nobody watched it any more.
    Stopped,
    /// What came is encrypted.
    Encrypted,
    /// The source can't be reached, or stopped answering.
    Unreachable,
    /// The folder is full or can't be written.
    Disk,
    /// What came isn't a stream that is played here.
    Refused,
}

impl End {
    /// The word a module is told.
    pub fn word(self) -> &'static str {
        match self {
            End::Done => "done",
            End::Stopped => "stopped",
            End::Encrypted => "encrypted",
            End::Unreachable => "unreachable",
            End::Disk => "disk",
            End::Refused => "refused",
        }
    }
}

/// Opens a transport stream, and opens it again when it dropped.
pub trait Open: Send + Sync + 'static {
    /// The stream from now on. [`End::Unreachable`] is tried again a few times; any other reason ends the stream.
    fn open(&self) -> Fut<'_, Result<Bytestream, End>>;

    /// The stream last opened came to an end of its own, as a file does: there is nothing to open again.
    fn ended_whole(&self) -> bool {
        false
    }
}

/// What a piece of a playout shows.
#[derive(Debug, Clone)]
pub enum What {
    /// A stretch of a file or a disc the encryption guard has passed.
    File {
        /// The input.
        input: Input,
        /// Seconds into it the piece starts.
        start: f64,
        /// It is interlaced, whatever its header says.
        deinterlace: bool,
        /// The picture's shape, such as 16 to 9, whatever its header says.
        aspect: Option<(u32, u32)>,
        /// What is drawn and mixed over it.
        over: Box<Over>,
    },
    /// A picture, as a file FFmpeg reads.
    Still(PathBuf),
    /// A dark frame and no sound.
    Nothing,
}

/// What is drawn and mixed over a stretch.
#[derive(Debug, Clone, Default)]
pub struct Over {
    /// The input's first subtitle stream is drawn into the picture.
    pub subtitle: bool,
    /// A second sound and picture, timed from the start of the piece.
    pub second: wms_play::hls::Second,
    /// Subtitle files beside the input.
    pub beside: Vec<Beside>,
}

/// A file of subtitles beside what a piece plays.
#[derive(Debug, Clone, Default)]
pub struct Beside {
    /// The language it names, or nothing.
    pub language: String,
    /// Its words as WebVTT, on the input's own clock.
    pub vtt: String,
}

/// A piece of a playout.
#[derive(Debug, Clone)]
pub struct Piece {
    /// What it shows.
    pub what: What,
    /// How many seconds it lasts.
    pub length: f64,
    /// What says, over some of it, what comes next. Of a [`What::File`] alone.
    pub squeeze: Option<Squeeze>,
}

/// What says what comes next, and when. Over end credits the picture makes room for a card; where nothing says where
/// the credits are, a small strip lies over the picture instead, which stays as it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Squeeze {
    /// A picture of 16:9, drawn beforehand: the card, whose left two thirds go under the film; or the strip, clear
    /// but for its words.
    pub card: PathBuf,
    /// From when, seconds into the piece.
    pub from: f64,
    /// Until when, seconds into the piece: never longer than the credits.
    pub to: f64,
    /// It is the strip: the picture doesn't shrink.
    pub strip: bool,
}

/// The pieces of a playout. Each is asked for shortly before it is due, so a list of a whole day opens nothing early.
pub trait Pieces: Send + Sync + 'static {
    /// The piece `n`, from 0; None after the last. One that can't be played is the maker's to replace with
    /// [`What::Nothing`] of the same length.
    fn piece(&self, n: usize) -> Fut<'_, Option<Piece>>;

    /// How many seconds the place of piece `n` lasts, known without looking anything up; None after the last. It holds
    /// the schedule while [`Pieces::piece`] doesn't answer.
    fn length(&self, n: usize) -> Option<f64>;
}

/// Where a live stream comes from.
#[derive(Clone)]
pub enum Origin {
    /// Pieces played by the clock.
    Playout(Arc<dyn Pieces>),
    /// An MPEG transport stream.
    Transport(Arc<dyn Open>),
    /// An HLS playlist, read through the gate; or a DASH manifest at home, which FFmpeg reads by itself.
    Playlist {
        /// Its address.
        url: Url,
        /// Whether it may lead to the home network.
        home: bool,
        /// It is a DASH manifest.
        dash: bool,
    },
}

/// A transport stream at a web address.
pub struct NetStream {
    client: NetClient,
    url: Url,
    /// The last answer said how long it was: its end is the end.
    sized: AtomicBool,
}

/// How long the first bytes of a stream may take.
const FIRST_BYTES: Duration = Duration::from_secs(20);

impl NetStream {
    async fn get(&self) -> Result<Body, End> {
        let ask = UpstreamRequest { url: self.url.clone(), headers: http::HeaderMap::new() };
        let r = self.client.get(ask).await.map_err(|error| {
            tracing::info!(%error, "a network stream couldn't be opened");
            End::Unreachable
        })?;
        self.sized.store(r.headers.contains_key(http::header::CONTENT_LENGTH), Ordering::Relaxed);
        if r.status.is_success() { Ok(r.body) } else { Err(End::Unreachable) }
    }
}

fn stream_of(body: Body) -> Bytestream {
    Box::pin(futures_util::stream::unfold(body, |mut b| async move {
        loop {
            match b.frame().await? {
                Ok(f) => {
                    if let Ok(d) = f.into_data() {
                        return Some((Ok(d), b));
                    }
                }
                Err(e) => return Some((Err(e), b)),
            }
        }
    }))
}

impl Open for NetStream {
    fn open(&self) -> Fut<'_, Result<Bytestream, End>> {
        Box::pin(async { Ok(stream_of(self.get().await?)) })
    }

    // A body shorter than it said comes as an error, so a clean end of one with a length is all of it.
    fn ended_whole(&self) -> bool {
        self.sized.load(Ordering::Relaxed)
    }
}

/// The largest DASH manifest that is read, bytes.
const MOST_MANIFEST: usize = 4 << 20;

/// Whether an answer begins as a DASH manifest does.
fn looks_like_dash(head: &[u8]) -> bool {
    String::from_utf8_lossy(head).contains("<MPD")
}

/// Looks at what an address answers with and says how to play it: an HLS playlist through the gate, a transport stream,
/// or a DASH manifest. `home` lets it lead to the home network; otherwise it stays on the internet, where a DASH
/// manifest isn't taken: it names addresses of its own, and FFmpeg goes to them past the gate (BIM-143).
///
/// # Errors
/// [`End::Unreachable`] when it doesn't answer, [`End::Encrypted`] when it is a protected manifest, [`End::Refused`]
/// when it is none of these.
pub async fn open_address(url: Url, home: bool) -> Result<Origin, End> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(End::Refused);
    }
    let net = NetStream {
        client: NetClient::new(if home { Reach::Home } else { Reach::Internet }),
        url,
        sized: AtomicBool::new(false),
    };
    let read = async {
        let mut body = net.get().await?;
        let mut head = Vec::new();
        // Enough for three transport packets, or for a playlist to say what it is.
        while head.len() < 600 {
            match body.frame().await {
                Some(Ok(f)) => head.extend(f.into_data().unwrap_or_default()),
                Some(Err(_)) | None => break,
            }
        }
        // All of a manifest, which says further on whether it is protected.
        let dash = home && looks_like_dash(&head);
        while dash && head.len() < MOST_MANIFEST {
            match body.frame().await {
                Some(Ok(f)) => head.extend(f.into_data().unwrap_or_default()),
                Some(Err(_)) | None => break,
            }
        }
        Ok::<_, End>(head)
    };
    let head = tokio::time::timeout(FIRST_BYTES, read).await.map_err(|_| End::Unreachable)??;
    if looks_like_hls(&head) {
        return Ok(Origin::Playlist { url: net.url, home, dash: false });
    }
    if looks_like_dash(&head) {
        return match (home, String::from_utf8_lossy(&head).contains("ContentProtection")) {
            (false, _) => Err(End::Refused),
            (true, true) => Err(End::Encrypted),
            (true, false) => Ok(Origin::Playlist { url: net.url, home, dash: true }),
        };
    }
    let packets = (0..188).any(|o| [0, 188, 376].iter().all(|n| head.get(o + n) == Some(&0x47)));
    if packets { Ok(Origin::Transport(Arc::new(net))) } else { Err(End::Refused) }
}

/// Puts a gate in front of an HLS playlist: the gate, FFmpeg's options to read through it, and what tells when it
/// refuses the stream. A DASH manifest goes without a gate, over the web only.
pub(crate) async fn gated(
    address: &str,
    home: bool,
    dash: bool,
) -> Result<(Option<HlsGate>, Vec<String>, watch::Sender<Option<End>>, Arc<Notify>), End> {
    let refused = watch::Sender::new(None);
    // Told when the picture's codec changes.
    let switched = Arc::new(Notify::new());
    if dash {
        let input = ["-protocol_whitelist", "http,https,tcp,tls,crypto", "-f", "dash", "-i", address];
        return Ok((None, input.map(String::from).to_vec(), refused, switched));
    }
    let tell = refused.clone();
    let options = GateOptions::new(home, move |why| {
        let encrypted = why == SCRAMBLED_REASON || why.contains("encrypted") || why.contains("DRM");
        tell.send_replace(Some(if encrypted { End::Encrypted } else { End::Refused }));
    });
    let changed = switched.clone();
    let options = options.changed(move || changed.notify_one());
    let input = ["-protocol_whitelist", "http,tcp", "-allowed_extensions", "ALL", "-i", address].map(String::from);
    let gate = HlsGate::start(address, &input, options).await.map_err(|_| End::Unreachable)?;
    let input = gate.args(&input);
    Ok((Some(gate), input, refused, switched))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manifest_is_told_by_how_it_begins() {
        assert!(looks_like_dash(b"<?xml version=\"1.0\"?>\n<MPD type=\"dynamic\">"));
        assert!(!looks_like_dash(b"#EXTM3U\n") && !looks_like_dash(b"<html>"));
    }
}
