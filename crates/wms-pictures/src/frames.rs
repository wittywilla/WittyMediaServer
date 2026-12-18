// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Pictures taken from a film with FFmpeg: the argument lists, the choice of the moment, and the order of tries.
//! Nothing here runs a process: [`grab_frame`] calls the runner it is given (the caller's FFmpeg child process).

use std::fs;
use std::path::Path;

use crate::PictureError;

/// Runs FFmpeg with these arguments (the program itself is the runner's), and says why if it failed.
pub type FrameRunner<'a> = &'a dyn Fn(&[String]) -> Result<(), String>;

/// A thumbnail at scan is taken this far into the film at most, however long it is.
pub const SCAN_STILL_CAP_SEC: f64 = 30.0;

/// The moment a title's poster frame is taken: a fifth of the way into the film, where the credits are over and
/// nothing has been given away. A disc's main feature counts from its own start.
pub fn poster_frame_time(runtime_sec: f64) -> f64 {
    (runtime_sec * 0.2).max(0.0)
}

/// The moment of the video still for a thumbnail made when it is first asked for: a tenth of the way in, never
/// past 30 seconds, so the seek is short on a long film.
pub fn scan_still_time(runtime_sec: f64) -> f64 {
    (runtime_sec * 0.1).clamp(0.0, SCAN_STILL_CAP_SEC)
}

fn scale_filter(width: u32, jpeg: bool) -> String {
    let mut vf = if width > 0 {
        // Square pixels first, so a film stored with a stretched picture is the shape it is shown in.
        format!("scale=iw*sar:ih,scale={width}:-2,setsar=1")
    } else {
        "scale=iw*sar:ih,setsar=1".to_string()
    };
    if jpeg {
        // The JPEG encoder only takes full-range YUV; convert explicitly instead of relying on format negotiation
        // (which fails on some discs with recent FFmpeg builds).
        vf.push_str(",format=yuvj420p");
    }
    vf
}

fn is_jpeg(out: &Path) -> bool {
    out.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("jpg"))
}

fn strings(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| (*s).to_string()).collect()
}

/// The arguments for one exact frame: seeks to `at_sec` before the input (when above zero), decodes up to there,
/// and writes one picture `width` wide (0 for as stored) to `out`, JPEG when it ends in `.jpg`. `input` is
/// everything up to and including `-i FILE`.
pub fn still_args(input: &[String], at_sec: f64, width: u32, out: &Path) -> Vec<String> {
    let mut a = strings(&["-hide_banner", "-loglevel", "error", "-y"]);
    if at_sec > 0.0 {
        a.extend(strings(&["-ss", &format!("{at_sec:.3}")]));
    }
    a.extend_from_slice(input);
    a.extend(strings(&["-an", "-sn", "-frames:v", "1", "-vf", &scale_filter(width, is_jpeg(out)), "-q:v", "3"]));
    a.push(out.to_string_lossy().into_owned());
    a
}

/// The arguments for the keyframe before `at_sec`, read on one thread. A title's picture does not need the exact
/// frame, and going straight to a keyframe takes a tenth of the work and a third of the memory of decoding up to the
/// moment on every core (measured on a 7 GB film: 110 ms and 77 MB against 2560 ms and 219 MB).
///
/// It never asks for the graphics chip, even where one decodes the film: for one keyframe, starting the chip costs
/// more than the decoding (a 4K film's picture took 250 ms on one processor thread and 300 ms through a graphics
/// chip).
pub fn keyframe_args(input: &[String], at_sec: f64, width: u32, out: &Path) -> Vec<String> {
    let mut a = strings(&[
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-threads",
        "1",
        "-skip_frame",
        "nokey",
        "-noaccurate_seek",
        "-ss",
        &format!("{at_sec:.3}"),
    ]);
    a.extend_from_slice(input);
    a.extend(strings(&[
        "-an",
        "-sn",
        "-frames:v",
        "1",
        "-vf",
        &scale_filter(width, is_jpeg(out)),
        "-q:v",
        "3",
        "-threads",
        "1",
    ]));
    a.push(out.to_string_lossy().into_owned());
    a
}

/// Takes a picture from a film at about `at_sec` into `out`: the keyframe before that moment, and if that finds
/// nothing, the exact frame. The folder of `out` is made first (a cache folder can be removed while the server
/// runs, and FFmpeg will not make it). With `at_sec` zero or less, the first frame.
pub fn grab_frame(
    run: FrameRunner<'_>,
    input: &[String],
    at_sec: f64,
    width: u32,
    out: &Path,
) -> Result<(), PictureError> {
    if let Some(dir) = out.parent() {
        fs::create_dir_all(dir)?;
    }
    let made = || fs::metadata(out).is_ok_and(|m| m.len() > 0);
    if at_sec > 0.0 && run(&keyframe_args(input, at_sec, width, out)).is_ok() && made() {
        return Ok(());
    }
    run(&still_args(input, at_sec, width, out)).map_err(|e| PictureError::Failed(format!("ffmpeg still: {e}")))?;
    if made() { Ok(()) } else { Err(PictureError::Failed("ffmpeg made no picture".into())) }
}

/// How many times a JPEG can halve while decoding and still cover `width` (0 to 3), which saves most of the time
/// and memory on large photos. 0 for anything that is not a JPEG by its name, or when the size is not known.
pub fn jpeg_shrink(path: &Path, long_side: u32, width: u32) -> u32 {
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    if !matches!(ext.as_str(), "jpg" | "jpeg" | "jpe")
        || long_side == 0
        || width == 0
        || long_side < width.saturating_mul(2)
    {
        return 0;
    }
    (31 - (long_side / width).leading_zeros()).min(3)
}

/// The arguments to make a JPEG of a picture FFmpeg reads (a RAW's preview, a Photoshop file's, a format this crate
/// does not decode): at most `width` along its longer side, upright by its EXIF `orientation` (1 to 8; 0 is as
/// stored), a JPEG halved `shrink` times while decoding. The rotation is done here and not by FFmpeg, whose
/// handling differs between versions. `input` is the picture's own input arguments ending in `-i FILE`.
pub fn image_thumb_args(input: &[String], orientation: u8, width: u32, shrink: u32, out: &Path) -> Vec<String> {
    let mut a = strings(&["-hide_banner", "-loglevel", "error", "-y", "-noautorotate", "-threads", "1"]);
    if shrink > 0 {
        a.extend(strings(&["-lowres", &shrink.min(3).to_string()]));
    }
    a.extend_from_slice(input);
    let turn = match orientation {
        2 => "hflip,",
        3 => "hflip,vflip,",
        4 => "vflip,",
        5 => "transpose=0,",
        6 => "transpose=1,",
        7 => "transpose=3,",
        8 => "transpose=2,",
        _ => "",
    };
    let vf = format!(
        "{turn}scale='min({width},iw)':'min({width},ih)':force_original_aspect_ratio=decrease:force_divisible_by=2,format=yuvj420p"
    );
    a.extend(strings(&["-an", "-sn", "-frames:v", "1", "-vf", &vf, "-q:v", "4", "-update", "1"]));
    a.push(out.to_string_lossy().into_owned());
    a
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::path::PathBuf;

    fn input() -> Vec<String> {
        strings(&["-i", "film.mkv"])
    }

    #[test]
    fn the_poster_frame_is_a_fifth_in_and_the_scan_still_a_tenth_capped() {
        assert_eq!(poster_frame_time(7200.0), 1440.0);
        assert_eq!(poster_frame_time(-5.0), 0.0);
        assert_eq!(scan_still_time(100.0), 10.0);
        assert_eq!(scan_still_time(7200.0), 30.0);
        assert_eq!(scan_still_time(f64::NAN.max(0.0)), 0.0);
    }

    #[test]
    fn a_still_seeks_before_the_input_and_scales_to_square_pixels() {
        let a = still_args(&input(), 12.3456, 600, Path::new("/c/x.jpg"));
        let pos = |s: &str| a.iter().position(|x| x == s).unwrap();
        assert_eq!(&a[pos("-ss")..pos("-ss") + 2], ["-ss", "12.346"]);
        assert!(pos("-ss") < pos("-i"));
        assert!(a.contains(&"scale=iw*sar:ih,scale=600:-2,setsar=1,format=yuvj420p".to_string()));
        assert_eq!(a.last().unwrap(), "/c/x.jpg");
        let none = still_args(&input(), 0.0, 0, Path::new("/c/x.png"));
        assert!(!none.contains(&"-ss".to_string()));
        assert!(none.contains(&"scale=iw*sar:ih,setsar=1".to_string()), "no JPEG format for a PNG");
    }

    #[test]
    fn the_keyframe_is_one_thread_and_never_the_graphics_chip() {
        let a = keyframe_args(&input(), 60.0, 1280, Path::new("/c/x.jpg"));
        for want in ["-skip_frame", "nokey", "-noaccurate_seek"] {
            assert!(a.contains(&want.to_string()), "{want}");
        }
        assert_eq!(a.iter().filter(|x| *x == "-threads").count(), 2);
        assert!(!a.iter().any(|x| x.contains("hwaccel") || x.contains("cuda") || x.contains("vaapi")));
        assert!(a.iter().position(|x| x == "-ss").unwrap() < a.iter().position(|x| x == "-i").unwrap());
    }

    #[test]
    fn photo_thumbnails_turn_upright_here() {
        let a = image_thumb_args(&strings(&["-i", "p.raw"]), 6, 640, 2, Path::new("o.jpg"));
        assert!(a.contains(&"-noautorotate".to_string()));
        assert!(a.iter().any(|x| x.starts_with("transpose=1,scale='min(640,iw)'")));
        assert_eq!(a[a.iter().position(|x| x == "-lowres").unwrap() + 1], "2");
        let plain = image_thumb_args(&strings(&["-i", "p.raw"]), 0, 640, 0, Path::new("o.jpg"));
        assert!(!plain.contains(&"-lowres".to_string()) && plain.iter().any(|x| x.starts_with("scale=")));
    }

    #[test]
    fn a_jpeg_halves_while_decoding_only_when_it_is_far_bigger() {
        let p = Path::new("a.JPG");
        assert_eq!(jpeg_shrink(p, 6000, 640), 3);
        assert_eq!(jpeg_shrink(p, 1500, 640), 1);
        assert_eq!(jpeg_shrink(p, 1200, 640), 0);
        assert_eq!(jpeg_shrink(Path::new("a.png"), 6000, 640), 0);
        assert_eq!(jpeg_shrink(p, 0, 640), 0);
    }

    #[test]
    fn the_exact_frame_is_the_fallback_when_the_keyframe_fails() {
        let dir = tempfile::tempdir().unwrap();
        let out: PathBuf = dir.path().join("not").join("yet").join("x.jpg"); // LIB-113: the folder is made
        let calls = RefCell::new(Vec::<Vec<String>>::new());
        let run = |args: &[String]| -> Result<(), String> {
            calls.borrow_mut().push(args.to_vec());
            if args.contains(&"nokey".to_string()) {
                return Err("no keyframe".into());
            }
            fs::write(args.last().unwrap(), b"jpeg").map_err(|e| e.to_string())
        };
        grab_frame(&run, &input(), 30.0, 600, &out).unwrap();
        let calls = calls.borrow();
        assert_eq!(calls.len(), 2);
        assert!(calls[0].contains(&"nokey".to_string()) && !calls[1].contains(&"nokey".to_string()));
        assert_eq!(fs::read(&out).unwrap(), b"jpeg");
    }

    #[test]
    fn a_keyframe_that_works_is_the_only_try_and_the_start_of_a_film_is_one_exact_frame() {
        let dir = tempfile::tempdir().unwrap();
        let n = RefCell::new(0);
        let run = |args: &[String]| -> Result<(), String> {
            *n.borrow_mut() += 1;
            fs::write(args.last().unwrap(), b"j").map_err(|e| e.to_string())
        };
        grab_frame(&run, &input(), 30.0, 0, &dir.path().join("a.jpg")).unwrap();
        assert_eq!(*n.borrow(), 1);
        grab_frame(&run, &input(), 0.0, 0, &dir.path().join("b.jpg")).unwrap();
        assert_eq!(*n.borrow(), 2);
    }

    #[test]
    fn no_picture_made_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let run = |_: &[String]| -> Result<(), String> { Ok(()) };
        assert!(grab_frame(&run, &input(), 5.0, 0, &dir.path().join("a.jpg")).is_err());
    }
}
