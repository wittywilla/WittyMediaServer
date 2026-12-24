// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use data_encoding::HEXLOWER;
use image::{DynamicImage, ImageEncoder, RgbImage, imageops};
use sha2::{Digest, Sha256};

use crate::cache::{touch_if_old, write_atomic};
use crate::flight::Flights;
use crate::{
    FailureLog, FailurePolicy, MAX_THUMB_SOURCE_PIXELS, MAX_WIDTH, PictureError, Rounding, Slots, decode, read_header,
    snap_width,
};

/// What small copies are called in the image cache (they live beside the artwork, which is never trimmed).
pub(crate) const SMALL_PREFIX: &str = "small-";

/// The colour that see-through parts become: JPEG has no way to say otherwise.
const BEHIND: [u8; 3] = [16, 16, 20];

/// The JPEG quality of small copies.
const QUALITY: u8 = 82;

/// What a request for a small copy comes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SmallCopy {
    /// Send the picture as it is: it is already no bigger than asked, or it cannot be read, or it is too big to
    /// decode on a small machine. The caller must read it again from its start.
    Original,
    /// Send this file, a JPEG in the image cache.
    Made(PathBuf),
}

/// The width a picture should be sent at, from a `?width=&height=` ask: no bigger than either, keeping the
/// picture's shape. [`None`] when neither is given (or both are zero): send it as it is.
pub fn fit_width(src_width: u32, src_height: u32, ask_width: Option<u32>, ask_height: Option<u32>) -> Option<u32> {
    let w = ask_width.filter(|&w| w > 0).map(u64::from);
    let from_h = ask_height
        .filter(|&h| h > 0 && src_height > 0)
        .map(|h| u64::from(h) * u64::from(src_width) / u64::from(src_height));
    let best = match (w, from_h) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) | (None, Some(a)) => a,
        (None, None) => return None,
    };
    Some(u32::try_from(best.max(1)).unwrap_or(u32::MAX))
}

/// The name of a small copy: it follows the picture's identity (`key`, usually its `cache:` reference or its path)
/// and date, so a replaced picture gets a new copy, and the width.
pub fn small_copy_name(key: &str, modified: SystemTime, width: u32) -> String {
    let t = modified.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    let h = Sha256::digest(format!("{key}|{}.{}", t.as_secs(), t.subsec_nanos()));
    format!("{SMALL_PREFIX}{}-{width}.jpg", HEXLOWER.encode(&h[..12]))
}

/// A smaller copy of a picture, made the first time one is asked for and kept in `images_dir` (the image cache).
///
/// `ask_width` is rounded onto [`THUMB_WIDTHS`](crate::THUMB_WIDTHS) the way `rounding` says, and an ask wider
/// than the widest copy gets the widest copy, never the original. A picture already that narrow, or one that cannot
/// be decoded, or one of more than 16 megapixels (decoding it could take all of a small machine's memory), is
/// [`SmallCopy::Original`]; that is decided from the header, before waiting for a turn in `slots`, so such pictures
/// never queue behind the large ones being decoded. The turn is held for the decode, the resize and the write.
pub fn small_copy(
    source: &Path,
    key: &str,
    images_dir: &Path,
    ask_width: u32,
    rounding: Rounding,
    slots: &Slots,
) -> Result<SmallCopy, PictureError> {
    if ask_width == 0 {
        return Ok(SmallCopy::Original);
    }
    let width = snap_width(ask_width.min(MAX_WIDTH), rounding);
    let meta = fs::metadata(source)?;
    if meta.is_dir() {
        return Ok(SmallCopy::Original);
    }
    let out = images_dir.join(small_copy_name(key, meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), width));
    if fs::metadata(&out).is_ok_and(|m| m.is_file() && m.len() > 0) {
        touch_if_old(&out);
        return Ok(SmallCopy::Made(out));
    }
    let worth = read_header(BufReader::new(File::open(source)?))
        .is_ok_and(|h| h.width > width && h.height > 0 && h.pixels() <= MAX_THUMB_SOURCE_PIXELS);
    if !worth {
        return Ok(SmallCopy::Original);
    }
    let _turn = slots.take();
    // Another request may have made it while this one waited.
    if fs::metadata(&out).is_ok_and(|m| m.is_file() && m.len() > 0) {
        return Ok(SmallCopy::Made(out));
    }
    let img = match decode(BufReader::new(File::open(source)?), MAX_THUMB_SOURCE_PIXELS) {
        Ok(i) => i,
        Err(e) => {
            // Whoever serves the original reads it from its start: a picture that cannot be decoded here is sent
            // whole, not refused as having no artwork.
            tracing::debug!(file = %source.display(), error = %e, "a picture could not be shrunk, so it is sent as it is");
            return Ok(SmallCopy::Original);
        }
    };
    let small = shrink(img, width);
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, QUALITY)
        .write_image(small.as_raw(), small.width(), small.height(), image::ExtendedColorType::Rgb8)
        .map_err(|e| PictureError::Encode(e.to_string()))?;
    write_atomic(&out, &jpeg)?;
    Ok(SmallCopy::Made(out))
}

/// Makes a picture narrower by averaging the pixels each new one covers, which keeps fine print on box art
/// readable. See-through parts become dark.
pub(crate) fn shrink(img: DynamicImage, width: u32) -> RgbImage {
    let rgb = if img.color().has_alpha() {
        let rgba = img.into_rgba8();
        RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
            let p = rgba.get_pixel(x, y).0;
            let a = u32::from(p[3]);
            let mix = |c: u8, b: u8| ((u32::from(c) * a + u32::from(b) * (255 - a) + 127) / 255) as u8;
            image::Rgb([mix(p[0], BEHIND[0]), mix(p[1], BEHIND[1]), mix(p[2], BEHIND[2])])
        })
    } else {
        img.into_rgb8()
    };
    let height = (u64::from(rgb.height()) * u64::from(width) / u64::from(rgb.width().max(1))).max(1);
    imageops::thumbnail(&rgb, width, u32::try_from(height).unwrap_or(u32::MAX))
}

/// The key of a thumbnail made on demand, from the file's identity (its path, date and size) and the width: a
/// changed file gets a new one. 20 hex digits.
pub fn thumb_key(path: &str, mtime_secs: i64, size: u64, width: u32) -> String {
    let h = Sha256::digest(format!("{path}|{mtime_secs}|{size}|{width}"));
    HEXLOWER.encode(&h[..10])
}

/// Thumbnails made the first time they are asked for, so a scan of a hundred thousand photos costs no resizing at
/// all, and pictures nobody opens cost nothing. A few at a time (the turns in [`Slots`]), each made once however
/// many ask, kept in `root/XX/KEY.jpg`, and a file that keeps failing is given up (see [`FailureLog`]).
#[derive(Debug)]
pub struct Thumbnailer {
    root: PathBuf,
    slots: Slots,
    flights: Flights,
    failures: FailureLog,
}

impl Thumbnailer {
    /// Thumbnails go under `root` (the `thumbs` folder of the cache).
    pub fn new(root: impl Into<PathBuf>, slots: Slots, policy: FailurePolicy) -> Self {
        Self { root: root.into(), slots, flights: Flights::default(), failures: FailureLog::new(policy) }
    }

    /// Where the thumbnail of `key` is, or would be.
    pub fn path_of(&self, key: &str) -> PathBuf {
        let bucket = key.get(..2).unwrap_or("00");
        self.root.join(bucket).join(format!("{key}.jpg"))
    }

    /// The failure log, for a settings page or a test.
    pub fn failures(&self) -> &FailureLog {
        &self.failures
    }

    /// Returns the path of the thumbnail for `key`, making it first if it is not there. `make` writes the JPEG
    /// to the path it is given (in the thumbnail's own folder, which exists by then: a cache folder can be removed
    /// while the server runs, and the thumbnail is made again, not failed), and holds a turn while it runs. Call
    /// from a thread that may block.
    ///
    /// A file given up on returns [`PictureError::GivenUp`] without running `make`.
    pub fn get(&self, key: &str, make: impl FnOnce(&Path) -> Result<(), String>) -> Result<PathBuf, PictureError> {
        self.get_at(key, Instant::now(), make)
    }

    pub(crate) fn get_at(
        &self,
        key: &str,
        now: Instant,
        make: impl FnOnce(&Path) -> Result<(), String>,
    ) -> Result<PathBuf, PictureError> {
        let out = self.path_of(key);
        if fs::metadata(&out).is_ok_and(|m| m.len() > 0) {
            touch_if_old(&out);
            return Ok(out);
        }
        if let Some(reason) = self.failures.given_up(key, now) {
            return Err(PictureError::GivenUp(reason));
        }
        let (leader, result) = self.flights.once(key, || {
            let _turn = self.slots.take();
            let dir = out.parent().unwrap_or(Path::new("."));
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            let tmp = dir.join(format!("{key}.tmp.jpg"));
            let made = make(&tmp).and_then(|()| {
                if fs::metadata(&tmp).is_ok_and(|m| m.len() > 0) {
                    fs::rename(&tmp, &out).map_err(|e| e.to_string())
                } else {
                    Err("no picture was made".to_string())
                }
            });
            if made.is_err() {
                let _ = fs::remove_file(&tmp);
            }
            made
        });
        match result {
            Ok(()) => {
                if leader {
                    self.failures.clear(key);
                }
                Ok(out)
            }
            Err(reason) => {
                if leader {
                    tracing::debug!(thumbnail = key, error = %reason, "could not make a thumbnail");
                    self.failures.note(key, &reason, now);
                }
                Err(PictureError::Failed(reason))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::test_pictures::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    fn size_of(p: &Path) -> (u32, u32) {
        let h = read_header(BufReader::new(File::open(p).unwrap())).unwrap();
        (h.width, h.height)
    }

    // Ported from the Go test: a backdrop asked for wider than the widest copy gets the widest copy, not the original.
    #[test]
    fn a_wide_ask_gets_the_widest_copy_not_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("backdrop.jpg");
        fs::write(&src, jpeg(3000, 1688)).unwrap();
        let images = dir.path().join("images");
        let slots = Slots::new(1);
        for ask in [2560, 3840] {
            for rounding in [Rounding::Down, Rounding::Up] {
                let SmallCopy::Made(p) = small_copy(&src, "k", &images, ask, rounding, &slots).unwrap() else {
                    panic!("ask {ask} got the original");
                };
                assert!(p.to_string_lossy().ends_with("-2560.jpg"));
                assert_eq!(size_of(&p), (2560, 1440));
            }
        }
    }

    #[test]
    fn small_copies_for_lists_round_by_the_rule_and_keep_their_shape() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("poster.jpg");
        fs::write(&src, jpeg(1000, 1500)).unwrap();
        let slots = Slots::new(1);
        let images = dir.path().join("i");
        let SmallCopy::Made(p) = small_copy(&src, "k", &images, 400, Rounding::Down, &slots).unwrap() else { panic!() };
        assert_eq!(size_of(&p), (320, 480));
        let SmallCopy::Made(p) = small_copy(&src, "k", &images, 400, Rounding::Up, &slots).unwrap() else { panic!() };
        assert_eq!(size_of(&p), (480, 720));
        // Asked again: the same file, not made again.
        let SmallCopy::Made(q) = small_copy(&src, "k", &images, 400, Rounding::Up, &slots).unwrap() else { panic!() };
        assert_eq!(p, q);
    }

    #[test]
    fn a_picture_no_wider_than_asked_is_sent_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("p.jpg");
        fs::write(&src, jpeg(500, 700)).unwrap();
        let slots = Slots::new(1);
        let r = small_copy(&src, "k", dir.path(), 640, Rounding::Down, &slots).unwrap();
        assert_eq!(r, SmallCopy::Original);
        assert_eq!(small_copy(&src, "k", dir.path(), 0, Rounding::Down, &slots).unwrap(), SmallCopy::Original);
    }

    #[test]
    fn what_cannot_be_decoded_is_sent_whole() {
        let dir = tempfile::tempdir().unwrap();
        let slots = Slots::new(1);
        let junk = dir.path().join("j.jpg");
        fs::write(&junk, b"definitely not a picture").unwrap();
        assert_eq!(small_copy(&junk, "k", dir.path(), 160, Rounding::Down, &slots).unwrap(), SmallCopy::Original);
        // Right header, damaged body.
        let mut j = jpeg(800, 800);
        j.truncate(400);
        let cut = dir.path().join("c.jpg");
        fs::write(&cut, j).unwrap();
        assert_eq!(small_copy(&cut, "k", dir.path(), 160, Rounding::Down, &slots).unwrap(), SmallCopy::Original);
        assert!(small_copy(&dir.path().join("nope.jpg"), "k", dir.path(), 160, Rounding::Down, &slots).is_err());
    }

    #[test]
    fn see_through_parts_become_dark() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("logo.png");
        fs::write(&src, png_rgba(400, 400, 0)).unwrap();
        let SmallCopy::Made(p) = small_copy(&src, "k", dir.path(), 160, Rounding::Down, &Slots::new(1)).unwrap() else {
            panic!()
        };
        let img = image::open(p).unwrap().to_rgb8();
        let px = img.get_pixel(50, 50).0;
        assert!(px.iter().all(|&c| c < 40), "{px:?}");
    }

    #[test]
    fn the_ask_is_fitted_into_both_sides() {
        assert_eq!(fit_width(2000, 1000, Some(800), None), Some(800));
        assert_eq!(fit_width(2000, 1000, None, Some(300)), Some(600));
        assert_eq!(fit_width(2000, 1000, Some(800), Some(300)), Some(600));
        assert_eq!(fit_width(2000, 1000, Some(500), Some(300)), Some(500));
        assert_eq!(fit_width(2000, 1000, None, None), None);
        assert_eq!(fit_width(2000, 1000, Some(0), Some(0)), None);
    }

    #[test]
    fn a_hostile_picture_is_not_decoded() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = png_rgba(4, 4, 255);
        p[16..20].copy_from_slice(&40_000u32.to_be_bytes());
        p[20..24].copy_from_slice(&40_000u32.to_be_bytes());
        let src = dir.path().join("bomb.png");
        fs::write(&src, p).unwrap();
        assert_eq!(
            small_copy(&src, "k", dir.path(), 160, Rounding::Down, &Slots::new(1)).unwrap(),
            SmallCopy::Original
        );
    }

    fn thumbnailer(root: &Path) -> Thumbnailer {
        Thumbnailer::new(root, Slots::new(2), FailurePolicy::default())
    }

    // Ported from the Go test: a thumbnail after its folder was removed is made again.
    #[test]
    fn a_thumbnail_after_its_folder_was_removed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("cache").join("thumbs");
        let t = thumbnailer(&root);
        let key = thumb_key("/m/a.mkv", 5, 99, 320);
        let write = |p: &Path| fs::write(p, b"jpeg").map_err(|e| e.to_string());
        assert!(!root.exists(), "the folder is there already, so this shows nothing");
        let p = t.get(&key, write).unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"jpeg");
        fs::remove_dir_all(dir.path().join("cache")).unwrap();
        let again = t.get(&key, write).unwrap();
        assert_eq!(fs::read(again).unwrap(), b"jpeg");
    }

    #[test]
    fn each_is_made_once_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let t = Arc::new(thumbnailer(dir.path()));
        let runs = Arc::new(AtomicUsize::new(0));
        let handles: Vec<_> = (0..5)
            .map(|_| {
                let (t, runs) = (t.clone(), runs.clone());
                std::thread::spawn(move || {
                    t.get("abcdef", |p| {
                        runs.fetch_add(1, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(100));
                        fs::write(p, b"x").map_err(|e| e.to_string())
                    })
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap().unwrap();
        }
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        // And from the cache afterwards, without making.
        t.get("abcdef", |_| Err("must not run".into())).unwrap();
        assert!(!dir.path().join("ab").join("abcdef.tmp.jpg").exists());
    }

    // Ported from the Go test: a file that keeps failing is given up, and is not run again.
    #[test]
    fn a_file_that_keeps_failing_is_given_up() {
        let dir = tempfile::tempdir().unwrap();
        let t = thumbnailer(dir.path());
        let runs = AtomicUsize::new(0);
        let now = Instant::now();
        for _ in 0..10 {
            let r = t.get_at("badbad", now, |_| {
                runs.fetch_add(1, Ordering::SeqCst);
                Err("can't".into())
            });
            assert!(r.is_err());
        }
        assert_eq!(runs.load(Ordering::SeqCst), 3);
        assert!(matches!(t.get_at("badbad", now, |_| Ok(())), Err(PictureError::GivenUp(_))));
        // Later it gets a fresh set of tries.
        let later = now + Duration::from_secs(3601);
        assert!(t.get_at("badbad", later, |p| fs::write(p, b"x").map_err(|e| e.to_string())).is_ok());
    }

    #[test]
    fn an_empty_result_is_a_failure() {
        let dir = tempfile::tempdir().unwrap();
        let t = thumbnailer(dir.path());
        assert!(t.get("emptyk", |p| fs::write(p, b"").map_err(|e| e.to_string())).is_err());
        assert!(!t.path_of("emptyk").exists());
    }
}
