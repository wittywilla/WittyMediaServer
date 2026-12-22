// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a live stream is made from.

use std::{future::Future, io, path::PathBuf, pin::Pin, sync::Arc, time::Duration};

use bytes::Bytes;
use futures_util::Stream;
use http_body_util::BodyExt;
use tokio::sync::watch;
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
    },
    /// A picture, as a file FFmpeg reads.
    Still(PathBuf),
    /// A dark frame and no sound.
    Nothing,
}

/// A piece of a playout.
#[derive(Debug, Clone)]
pub struct Piece {
    /// What it shows.
    pub what: What,
    /// How many seconds it lasts.
    pub length: f64,
}

/// The pieces of a playout. Each is asked for shortly before it is due, so a list of a whole day opens nothing early.
pub trait Pieces: Send + Sync + 'static {
    /// The piece `n`, from 0; None after the last. One that can't be played is the maker's to replace with
    /// [`What::Nothing`] of the same length.
    fn piece(&self, n: usize) -> Fut<'_, Option<Piece>>;
}

/// Where a live stream comes from.
#[derive(Clone)]
pub enum Origin {
    /// Pieces played by the clock.
    Playout(Arc<dyn Pieces>),
    /// An MPEG transport stream.
    Transport(Arc<dyn Open>),
    /// An HLS playlist, read through the gate.
    Playlist {
        /// Its address.
        url: Url,
        /// Whether it may lead to the home network.
        home: bool,
    },
}

/// A transport stream at a web address.
pub struct NetStream {
    client: NetClient,
    url: Url,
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
}

/// Looks at what an address answers with and says how to play it: an HLS playlist through the gate, or a transport
/// stream. `home` lets it lead to the home network; otherwise it stays on the internet.
///
/// # Errors
/// [`End::Unreachable`] when it doesn't answer, [`End::Refused`] when it is neither.
pub async fn open_address(url: Url, home: bool) -> Result<Origin, End> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(End::Refused);
    }
    let net = NetStream { client: NetClient::new(if home { Reach::Home } else { Reach::Internet }), url };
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
        Ok::<_, End>(head)
    };
    let head = tokio::time::timeout(FIRST_BYTES, read).await.map_err(|_| End::Unreachable)??;
    if looks_like_hls(&head) {
        return Ok(Origin::Playlist { url: net.url, home });
    }
    let packets = (0..188).any(|o| [0, 188, 376].iter().all(|n| head.get(o + n) == Some(&0x47)));
    if packets { Ok(Origin::Transport(Arc::new(net))) } else { Err(End::Refused) }
}

/// Puts a gate in front of an HLS playlist: the gate, FFmpeg's options to read through it, and what tells when it
/// refuses the stream.
pub(crate) async fn gated(
    address: &str,
    home: bool,
) -> Result<(HlsGate, Vec<String>, watch::Sender<Option<End>>), End> {
    let refused = watch::Sender::new(None);
    let tell = refused.clone();
    let options = GateOptions::new(home, move |why| {
        let encrypted = why == SCRAMBLED_REASON || why.contains("encrypted") || why.contains("DRM");
        tell.send_replace(Some(if encrypted { End::Encrypted } else { End::Refused }));
    });
    let input = ["-protocol_whitelist", "http,tcp", "-allowed_extensions", "ALL", "-i", address].map(String::from);
    let gate = HlsGate::start(address, &input, options).await.map_err(|_| End::Unreachable)?;
    let input = gate.args(&input);
    Ok((gate, input, refused))
}
