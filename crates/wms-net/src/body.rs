// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::io::{self, Read};

use crate::error::{Error, LimitReached};

/// A response body, read as a stream. Nothing is held in memory unless the caller keeps it.
pub struct Body {
    inner: Box<dyn Read + Send>,
    length: Option<u64>,
    limit: Option<u64>,
    read: u64,
}

impl Body {
    pub(crate) fn new(inner: impl Read + Send + 'static, length: Option<u64>) -> Body {
        Body { inner: Box::new(inner), length, limit: None, read: 0 }
    }

    /// The length the other side announced, when it did.
    pub fn content_length(&self) -> Option<u64> {
        self.length
    }

    /// Refuses to hand out more than `bytes`: reading past it fails with an error [`Error::TooLarge`] is made from.
    #[must_use]
    pub fn limit(mut self, bytes: u64) -> Body {
        self.limit = Some(bytes);
        self
    }

    /// Reads everything, refusing anything larger than `limit` bytes.
    pub fn read_all(mut self, limit: u64) -> Result<Vec<u8>, Error> {
        self.limit = Some(limit);
        let mut out = Vec::new();
        self.read_to_end(&mut out)?;
        Ok(out)
    }
}

impl Read for Body {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let Some(limit) = self.limit else { return self.inner.read(buf) };
        let room = limit - self.read;
        if room == 0 {
            // At the limit: more data is an error, the end is fine.
            let mut probe = [0u8; 1];
            return match self.inner.read(&mut probe)? {
                0 => Ok(0),
                _ => Err(io::Error::other(LimitReached)),
            };
        }
        let want = usize::try_from(room).unwrap_or(usize::MAX).min(buf.len());
        let n = self.inner.read(&mut buf[..want])?;
        self.read += n as u64;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_past_the_limit_but_not_at_it() {
        let ok = Body::new(io::Cursor::new(vec![1u8; 10]), Some(10)).read_all(10);
        assert_eq!(ok.map(|v| v.len()).ok(), Some(10));
        let err = Body::new(io::Cursor::new(vec![1u8; 11]), None).read_all(10);
        assert!(matches!(err, Err(Error::TooLarge)));
    }
}
