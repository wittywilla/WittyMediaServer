// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A graphics chip that keeps a stream waiting: its driver can take ten seconds to begin while something else uses the
//! chip, and players give up before that. How long is too long, whether the drive is what is slow, and whether the
//! processor could do the job instead.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

use super::limit::Load;

/// What a chip has for a stream's first piece, on top of what reading the file takes.
pub(crate) const PATIENCE: Duration = Duration::from_secs(4);
/// How long a chip that was too slow isn't asked again for a stream the processor can make.
pub(crate) const REMEMBER: Duration = Duration::from_secs(10 * 60);
/// What is read to learn how fast the file comes.
const SAMPLE: u64 = 2 << 20;

/// How long the file at `path` takes to give what `length` seconds from `at` (of `duration`) need: a little is read there
/// and timed, so a drive that has to wake up, or a slow share, shows. It returns when the drive has answered. None when
/// it can't be read, which FFmpeg will say better.
pub(crate) fn reading(path: &Path, at: f64, length: f64, duration: f64) -> Option<Duration> {
    let started = std::time::Instant::now();
    let mut file = std::fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || duration <= 0.0 {
        return None;
    }
    let size = meta.len();
    let share = |sec: f64| (size as f64 * (sec / duration).clamp(0.0, 1.0)) as u64;
    file.seek(SeekFrom::Start(share(at).min(size.saturating_sub(SAMPLE)))).ok()?;
    let answered = started.elapsed();
    let first = std::time::Instant::now();
    let read = std::io::copy(&mut file.take(SAMPLE), &mut std::io::sink()).ok()?;
    let took = first.elapsed();
    let times = if read == 0 { 1.0 } else { (share(length) as f64 / read as f64).max(1.0) };
    Some(answered + took.mul_f64(times.min(1000.0)))
}

/// Whether a processor of `cores` has room for `load` beside `used` (in halves of a place, as [`Load::halves`]) at the
/// speed it plays: about four threads for an HD conversion. A small computer never has.
pub(crate) fn processor_has_room(small: bool, cores: usize, used: usize, load: Load) -> bool {
    !small && used + Load { chip: None, ..load }.halves() <= cores / 4 * 2
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn only_a_processor_with_room_takes_over() {
        let hd = Load { lines: 1080, ..Load::default() };
        let hdr = Load { lines: 2160, tone_map: true, ..Load::default() };
        assert!(processor_has_room(false, 8, 0, hd));
        assert!(!processor_has_room(true, 8, 0, hd), "a small computer needs its chip");
        assert!(!processor_has_room(false, 8, 4, hd), "it is busy with others");
        assert!(!processor_has_room(false, 8, 0, hdr) && processor_has_room(false, 16, 0, hdr));
        assert!(!processor_has_room(false, 2, 0, hd));
    }

    #[test]
    fn a_file_is_timed_and_a_missing_one_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("film.mkv");
        std::fs::write(&file, vec![1u8; 4096]).unwrap();
        assert!(reading(&file, 5.0, 4.0, 10.0).is_some());
        assert!(reading(&dir.path().join("none.mkv"), 0.0, 4.0, 10.0).is_none());
        assert!(reading(dir.path(), 0.0, 4.0, 10.0).is_none(), "a disc's folder isn't a file");
    }
}
