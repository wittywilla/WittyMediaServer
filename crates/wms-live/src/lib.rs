// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Live streams: what is on now, made into rolling HLS as it plays.
//!
//! The library's own HLS engine (`wms-play`) makes any segment of a film when a player asks for it. A channel is the
//! other way round: it runs by the clock, whoever watches, and keeps only the last minutes. One [`Live`] is one such
//! stream, from one [`Origin`]:
//!
//! * a **playout**: a list of pieces (a stretch of a file or a disc, a still) played one after another at the pace of
//!   the clock. A piece that fails, or ends early, is followed by a dark frame until the next one is due, so a channel
//!   never drifts from its schedule. End credits may be squeezed to one side, over a card that says what comes next;
//! * a **transport stream** read from a tuner: watched for encryption, kept on its streams through a break and started
//!   at a picture that can be decoded (`wms-mpegts`), then fed to FFmpeg;
//! * an **HLS playlist** on the network, read through the gate (`wms-hlsgate`).
//!
//! Each piece is one run of FFmpeg, and the runs are joined by `EXT-X-DISCONTINUITY`, each with an init segment of its
//! own, so pieces of different sizes follow each other. A picture that every player shows is copied, not converted: on
//! a small computer that is the difference between a channel and none. Nothing runs once nobody has asked for the
//! stream for a while.
//!
//! [`record`] writes a transport stream to a file as it came.
//!
//! Nothing encrypted is played: the stream ends with [`End::Encrypted`], and nothing here removes encryption.

mod command;
mod feed;
mod record;
mod rolling;
mod session;
mod source;
mod tracks;

pub use command::{Facts, Run, Shape, Shrink, Work, command_line};
pub use record::{RecordTo, record};
pub use session::{Config, Engine, Limits, Live, NotYet, Room, Slot, Start};
pub use source::{
    Beside, Bytestream, End, Fut, NetStream, Open, Origin, Over, Piece, Pieces, Squeeze, What, open_address,
};
