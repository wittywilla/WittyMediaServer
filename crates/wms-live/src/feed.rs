// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A transport stream as FFmpeg is fed it: watched for encryption, kept on its streams through a break, started at a
//! picture that can be decoded.

use std::{sync::Arc, time::Duration};

use futures_util::StreamExt;
use wms_media::{H264Picture, h264_picture};
use wms_mpegts::{Guard, KeyframeStart, PACKET_SIZE, PacketProcessor, Steady, parse_packet, pes_payload};

use crate::source::{Bytestream, End, Open};

/// How long a stream may take to open, and to go quiet.
const QUIET: Duration = Duration::from_secs(20);
/// How much is read while looking for the first picture.
const MOST_HEAD: usize = 24 << 20;
/// H.264's stream type in a programme's table.
const H264: u8 = 0x1b;
/// HEVC's: the one that may be HDR.
const HEVC: u8 = 0x24;
/// How much of an HEVC stream is read before it is looked at: its headers may go over several packets.
const HEADERS: usize = 256 << 10;

pub(crate) struct Feed {
    from: Arc<dyn Open>,
    body: Option<Bytestream>,
    guard: Guard,
    steady: Steady,
}

/// The start of a run: what has been read already, and what the picture is.
pub(crate) struct Head {
    pub bytes: Vec<u8>,
    pub picture: Option<H264Picture>,
    /// The picture is HEVC, which has to be probed to know whether it is HDR.
    pub hevc: bool,
}

impl Feed {
    pub(crate) fn new(from: Arc<dyn Open>) -> Feed {
        Feed { from, body: None, guard: Guard::new(), steady: Steady::new() }
    }

    /// The next bytes as they came, opening the stream when it isn't. None at its end, and then it opens again.
    /// Dropping the future loses nothing.
    pub(crate) async fn raw(&mut self) -> Result<Option<bytes::Bytes>, End> {
        if self.body.is_none() {
            let opened = tokio::time::timeout(QUIET, self.from.open()).await.map_err(|_| End::Unreachable)?;
            self.body = Some(opened?);
            self.guard = Guard::new();
        }
        let Some(body) = &mut self.body else { return Ok(None) };
        let next = tokio::time::timeout(QUIET, body.next()).await;
        let got = match next {
            Ok(Some(Ok(b))) => b,
            Ok(None) => {
                self.body = None;
                return Ok(None);
            }
            Ok(Some(Err(_))) | Err(_) => {
                self.body = None;
                return Err(End::Unreachable);
            }
        };
        self.guard.inspect(&got);
        if self.guard.fatal().is_some() {
            self.body = None;
            return Err(End::Encrypted);
        }
        Ok(Some(got))
    }

    /// The next bytes for FFmpeg.
    pub(crate) async fn next(&mut self) -> Result<Option<Vec<u8>>, End> {
        let Some(b) = self.raw().await? else { return Ok(None) };
        let mut out = Vec::with_capacity(b.len() + PACKET_SIZE);
        self.steady.push(&b, &mut out);
        Ok(Some(out))
    }

    /// Reads up to the first picture a run can start with.
    pub(crate) async fn head(&mut self) -> Result<Head, End> {
        if self.body.is_none() {
            self.steady = Steady::new(); // another opening may carry other streams
        }
        let mut start = KeyframeStart::new();
        let mut bytes = Vec::new();
        let mut read = 0;
        while !start.is_done() && read < MOST_HEAD {
            let Some(b) = self.next().await? else {
                return if bytes.is_empty() {
                    Err(End::Unreachable)
                } else {
                    Ok(Head { bytes, picture: None, hevc: false })
                };
            };
            read += b.len();
            start.push(&b, &mut bytes);
        }
        let h264 = start.picture_type() == Some(H264);
        let picture = h264.then(|| first_picture(&bytes)).flatten();
        let hevc = start.picture_type() == Some(HEVC);
        while hevc && bytes.len() < HEADERS {
            let Some(b) = self.next().await? else { break };
            start.push(&b, &mut bytes);
        }
        Ok(Head { bytes, picture, hevc })
    }
}

/// What the first H.264 picture in some packets is.
fn first_picture(packets: &[u8]) -> Option<H264Picture> {
    packets.chunks_exact(PACKET_SIZE).find_map(|p| {
        let h = parse_packet(p).filter(|h| h.start && h.has_payload)?;
        // A picture's packet: stream ids 0xE0 to 0xEF.
        let id = h.payload.get(3).filter(|_| h.payload.starts_with(&[0, 0, 1]))?;
        (id & 0xF0 == 0xE0).then(|| h264_picture(pes_payload(h.payload)?)).flatten()
    })
}
