// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A disc stream as one input: the stretches of files a disc module names, written as an ffconcat list FFmpeg reads
//! as one stream. Each stretch of the timeline is one entry of the list; the byte ranges of one entry are joined by
//! a list of `subfile` addresses of its own (`concatf`).

use std::io::{self, Read};
use std::path::{Path, PathBuf};

use wms_guard::Range;

/// The most one `subfile` address reads. Past 2 GiB in one, FFmpeg misjudges a program stream's end and loses about
/// a second of its start.
const MOST_SUBFILE: u64 = 1 << 30;

/// One stretch of a disc stream's timeline: its bytes, as ranges of files in order, and how long it plays.
#[derive(Debug, Clone, PartialEq)]
pub struct Stretch {
    /// Its bytes.
    pub ranges: Vec<Range>,
    /// Seconds; 0 when not known, which lets FFmpeg find out.
    pub duration: f64,
}

/// One of a disc's streams, in a list that names those it reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Listed {
    /// FFmpeg's own id for it.
    pub id: u32,
    /// Its codec, for a stream that may not have shown itself yet where the list starts, as subtitles haven't. FFmpeg
    /// can't use one it doesn't know the codec of.
    pub codec: Option<&'static str>,
}

impl Listed {
    /// A stream FFmpeg finds the codec of by itself.
    pub fn of(id: u32) -> Listed {
        Listed { id, codec: None }
    }

    /// Its lines in the list.
    pub fn lines(&self) -> String {
        let codec = self.codec.map(|c| format!("stream_codec {c}\n")).unwrap_or_default();
        format!("stream\nexact_stream_id 0x{:x}\n{codec}", self.id)
    }
}

/// Writes the list for `stretches` into `dir` as `<name>.ffconcat`, with the side files it needs, and gives its path.
/// `streams` pins the output's streams to these stream ids (MPEG-PS) or PIDs (transport streams), in this order:
/// without them the concat demuxer pairs streams by position, and a disc doesn't list them in a steady order.
///
/// # Errors
/// A file name FFmpeg's lists can't hold (a line break in it), a stretch whose bytes are themselves a list, or the
/// folder can't be written.
pub fn write_list(dir: &Path, name: &str, stretches: &[Stretch], streams: &[Listed]) -> io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let mut list = String::from("ffconcat version 1.0\n");
    list.extend(streams.iter().map(Listed::lines));
    for (i, s) in stretches.iter().enumerate() {
        let pieces = split(&s.ranges);
        let Some(first) = pieces.first() else { continue };
        for r in &pieces {
            let file = r.file.to_string_lossy();
            if file.contains(['\n', '\r', '\0']) {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("an unusable file name: {file:?}")));
            }
        }
        // The concat format stays on the list of formats FFmpeg may read here, so bytes that are themselves a list
        // are stopped before FFmpeg sees them: it would follow that list's entries.
        if starts_a_list(first)? {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "a stretch of the disc is itself a list"));
        }
        let url = if pieces.len() == 1 && !misleading(&first.file) {
            subfile(first)
        } else {
            let side = dir.join(format!("{name}-{}.txt", i + 1));
            let lines: String = pieces.iter().map(|r| subfile(r) + "\n").collect();
            std::fs::write(&side, lines)?;
            format!("concatf:{}", slashes(&side))
        };
        list += &format!("file {}\n", quoted(&url));
        if s.duration > 0.0 {
            list += &format!("duration {:.6}\n", s.duration);
        }
    }
    let path = dir.join(format!("{name}.ffconcat"));
    std::fs::write(&path, list)?;
    Ok(path)
}

/// The ranges, none longer than FFmpeg reads well in one.
fn split(ranges: &[Range]) -> Vec<Range> {
    let mut out = Vec::new();
    for r in ranges.iter().filter(|r| r.length > 0) {
        let mut r = r.clone();
        while r.length > MOST_SUBFILE {
            out.push(Range { length: MOST_SUBFILE, ..r.clone() });
            r.offset += MOST_SUBFILE;
            r.length -= MOST_SUBFILE;
        }
        out.push(r);
    }
    out
}

/// FFmpeg's address of one range.
fn subfile(r: &Range) -> String {
    format!("subfile,,start,{},end,{},,:{}", r.offset, r.offset + r.length, slashes(&r.file))
}

fn slashes(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// A string in an ffconcat list.
fn quoted(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// FFmpeg picks how to read an input partly by its name, and to it an `.img` is a picture: such a file goes through
/// a list of addresses, whose own name says nothing.
fn misleading(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("img"))
}

/// Whether the bytes of a range start as an ffconcat list.
fn starts_a_list(r: &Range) -> io::Result<bool> {
    use std::io::Seek;
    let mut f = std::fs::File::open(&r.file)?;
    f.seek(io::SeekFrom::Start(r.offset))?;
    let mut head = Vec::with_capacity(8);
    f.take(r.length.min(8)).read_to_end(&mut head)?;
    Ok(head.starts_with(b"ffconcat"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_list_joins_the_ranges_of_each_stretch() {
        let dir = tempfile::tempdir().unwrap();
        let vob = dir.path().join("VTS_01_1.VOB");
        std::fs::write(&vob, vec![0u8; 4096]).unwrap();
        let r = |offset: u64, length: u64| Range { file: vob.clone(), offset, length };
        let stretches = [
            Stretch { ranges: vec![r(0, 2048)], duration: 1.5 },
            Stretch { ranges: vec![r(2048, 1024), r(3072, 1024), r(0, 0)], duration: 0.0 },
        ];
        let list =
            write_list(&dir.path().join("lists"), "clip-a", &stretches, &[Listed::of(0xE0), Listed::of(0x80)]).unwrap();
        let text = std::fs::read_to_string(&list).unwrap();
        let f = slashes(&vob);
        assert!(text.starts_with("ffconcat version 1.0\nstream\nexact_stream_id 0xe0\nstream\nexact_stream_id 0x80\n"));
        assert!(text.contains(&format!("file 'subfile,,start,0,end,2048,,:{f}'\nduration 1.500000\n")), "{text}");
        let side = dir.path().join("lists").join("clip-a-2.txt");
        assert!(text.contains(&format!("file 'concatf:{}'\n", slashes(&side))), "{text}");
        assert_eq!(
            std::fs::read_to_string(side).unwrap(),
            format!("subfile,,start,2048,end,3072,,:{f}\nsubfile,,start,3072,end,4096,,:{f}\n")
        );
    }

    #[test]
    fn long_ranges_are_cut_and_lists_inside_refused() {
        let big = Range { file: "x".into(), offset: 10, length: 2 * MOST_SUBFILE + 5 };
        let parts = split(&[big]);
        assert_eq!(
            parts.iter().map(|r| (r.offset, r.length)).collect::<Vec<_>>(),
            [(10, MOST_SUBFILE), (10 + MOST_SUBFILE, MOST_SUBFILE), (10 + 2 * MOST_SUBFILE, 5)]
        );
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.VOB");
        std::fs::write(&file, b"....ffconcat version 1.0\nfile 'other.vob'\n").unwrap();
        let s = |offset| [Stretch { ranges: vec![Range { file: file.clone(), offset, length: 30 }], duration: 0.0 }];
        assert!(write_list(dir.path(), "l", &s(4), &[]).is_err());
        assert!(write_list(dir.path(), "l", &s(0), &[]).is_ok());
        assert_eq!(quoted("it's"), r"'it'\''s'");
    }
}
