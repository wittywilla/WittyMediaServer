// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! MPEG transport stream handling for live TV: what a tuner's stream says,
//! and the shaping it needs before a converter sees it.
//!
//! * [`Guard`] watches a stream, counts scrambled packets and stops an encrypted
//!   stream ([`Scrambled`]) without ever decrypting anything. It reads the
//!   programme guide (DVB EIT, ATSC PSIP) that goes by.
//! * [`KeyframeStart`] starts a stream at its first picture that can be decoded
//!   on its own, with the sound held back to that picture.
//! * [`Steady`] keeps a programme's streams on their PIDs through a commercial
//!   break that comes on other PIDs or another service, splicing without a visible
//!   jump.
//!
//! Everything works on `&[u8]` packets and does no I/O. The `*Reader` types
//! adapt a [`std::io::Read`] source; once their buffers exist they do not allocate
//! per packet.

#![cfg_attr(test, allow(clippy::unwrap_used))]

mod demux;
mod guard;
mod keyframe;
mod packet;
mod reader;
mod steady;
mod sync;
mod tables;

#[cfg(test)]
mod testutil;

pub use demux::{Demux, MAX_SECTION};
pub use guard::{Guard, GuardReader, GuardStatus, SCRAMBLE_LIMIT, SCRAMBLE_WINDOW, Scrambled, is_scrambled};
pub use keyframe::{JOIN_GIVE_UP, JOIN_SLACK, KEYFRAME_GIVE_UP, KeyframeReader, KeyframeStart, PTS_FAR};
pub use packet::{
    ES, Header, PACKET_SIZE, PID_EIT, PID_NULL, PID_PAT, PID_PSIP, PID_SDT, PMT, Program, Service, crc32,
    decodable_start, parse_packet, pes_header, pes_payload, pes_pts, pts_diff, random_access, video_type,
};
pub use reader::{PacketProcessor, ProcessReader};
pub use steady::{Steady, SteadyReader};
pub use tables::{Event, VirtualChannel, dvb_text, multiple_string, parse_atsc_eit, parse_eit, parse_mgt};
