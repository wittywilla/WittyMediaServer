// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The framing every conversation of this software uses: a 4-byte big-endian length and that many bytes of JSON, one
//! request and one answer to a stream. The length is checked before anything is read, so a stranger cannot make the
//! helper hold more than the limit.

use std::io;

use futures::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use serde::{Serialize, de::DeserializeOwned};

/// The most an invite's, a code's or an offer's message may hold.
pub const SMALL: usize = 4 << 10;

/// The most a registration may hold: it lists every device, about 54 kB at 1024 of them.
pub const REGISTER: usize = 64 << 10;

fn bad(words: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, words.to_owned())
}

/// Writes one message, refusing one longer than `limit`.
pub async fn write_message<W, T>(to: &mut W, value: &T, limit: usize) -> io::Result<()>
where
    W: AsyncWrite + Unpin,
    T: Serialize,
{
    let body = serde_json::to_vec(value).map_err(io::Error::other)?;
    if body.len() > limit {
        return Err(bad("message too long"));
    }
    let mut buffer = Vec::with_capacity(4 + body.len());
    buffer.extend_from_slice(&(body.len() as u32).to_be_bytes());
    buffer.extend_from_slice(&body);
    to.write_all(&buffer).await?;
    to.flush().await
}

/// Reads one message, refusing one longer than `limit` before reading any of it.
pub async fn read_message<R, T>(from: &mut R, limit: usize) -> io::Result<T>
where
    R: AsyncRead + Unpin,
    T: DeserializeOwned,
{
    let mut head = [0_u8; 4];
    from.read_exact(&mut head).await?;
    let length = u32::from_be_bytes(head) as usize;
    if length == 0 || length > limit {
        return Err(bad("message too long"));
    }
    let mut body = vec![0_u8; length];
    from.read_exact(&mut body).await?;
    serde_json::from_slice(&body).map_err(|e| bad(&e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::io::Cursor;

    #[tokio::test]
    async fn a_message_makes_the_round() {
        let mut wire = Vec::new();
        write_message(&mut wire, &serde_json::json!({"a": 1}), SMALL).await.expect("writes");
        assert_eq!(&wire[..4], &[0, 0, 0, 7]);
        let back: serde_json::Value = read_message(&mut Cursor::new(wire), SMALL).await.expect("reads");
        assert_eq!(back["a"], 1);
    }

    #[tokio::test]
    async fn a_long_message_is_refused_before_it_is_read() {
        let mut wire = 1000_u32.to_be_bytes().to_vec();
        wire.extend_from_slice(b"{}");
        let got: io::Result<serde_json::Value> = read_message(&mut Cursor::new(wire), 10).await;
        assert!(got.is_err());
        let mut sink = Vec::new();
        assert!(write_message(&mut sink, &"x".repeat(50), 10).await.is_err());
        assert!(sink.is_empty());
        let none: io::Result<serde_json::Value> = read_message(&mut Cursor::new(vec![0, 0, 0, 0]), 10).await;
        assert!(none.is_err());
    }
}
