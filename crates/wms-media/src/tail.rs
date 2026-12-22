// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A bounded record of what a process said: the start (FFmpeg names itself there) and the end (its last words).

/// Keeps the first `head` bytes and the last `end` bytes written to it, and counts the rest.
#[derive(Debug, Default)]
pub struct Tail {
    head_cap: usize,
    end_cap: usize,
    head: Vec<u8>,
    end: Vec<u8>,
    total: u64,
}

impl Tail {
    /// A record that keeps this much of the start and of the end.
    pub fn new(head: usize, end: usize) -> Tail {
        Tail { head_cap: head, end_cap: end, ..Tail::default() }
    }

    /// Takes in more output.
    pub fn write(&mut self, mut b: &[u8]) {
        self.total += b.len() as u64;
        let room = self.head_cap.saturating_sub(self.head.len()).min(b.len());
        self.head.extend_from_slice(&b[..room]);
        b = &b[room..];
        if self.end_cap == 0 {
            return;
        }
        if b.len() >= self.end_cap {
            self.end.clear();
            self.end.extend_from_slice(&b[b.len() - self.end_cap..]);
            return;
        }
        self.end.extend_from_slice(b);
        if self.end.len() > 2 * self.end_cap {
            let cut = self.end.len() - self.end_cap;
            self.end.drain(..cut);
        }
    }

    /// How many bytes were written in all.
    pub fn total(&self) -> u64 {
        self.total
    }

    /// What was kept, with a note of what wasn't.
    pub fn text(&self) -> String {
        let end = &self.end[self.end.len().saturating_sub(self.end_cap)..];
        let kept = (self.head.len() + end.len()) as u64;
        let mut s = String::from_utf8_lossy(&self.head).into_owned();
        if self.total > kept {
            s.push_str(&format!("\n... ({} bytes cut) ...\n", self.total - kept));
        }
        s.push_str(&String::from_utf8_lossy(end));
        s
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::Tail;

    #[test]
    fn it_is_bounded_and_keeps_both_ends() {
        let mut t = Tail::new(16, 16);
        t.write(b"the start\n");
        for _ in 0..2000 {
            t.write(b"middle middle middle");
        }
        t.write(b"the very end");
        let s = t.text();
        assert!(s.starts_with("the start"), "{s}");
        assert!(s.ends_with("the very end") && s.contains("bytes cut"), "{s}");
        assert!(s.len() < 100);
        let mut big = Tail::new(8, 8);
        big.write(&vec![b'z'; 10 << 20]);
        assert!(big.text().len() < 100 && big.text().ends_with("zzzzzzzz"));
    }
}
