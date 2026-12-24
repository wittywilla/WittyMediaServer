// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Every picture here is drawn by the test.

use std::cell::RefCell;

use image::{Rgb, RgbImage};

use super::{Frames, best_frame, crop_bars, judge, poster_crop};

/// A lively picture: blocks of different colours and brightness.
fn scene(w: u32, h: u32, seed: u32) -> RgbImage {
    RgbImage::from_fn(w, h, |x, y| {
        let v = (x / 23 * 7919 + y / 17 * 104_729 + seed * 31) % 200;
        Rgb([(40 + v) as u8, (40 + (v * 3) % 200) as u8, (60 + (v * 7) % 150) as u8])
    })
}

fn barred(w: u32, h: u32, top: u32, side: u32) -> RgbImage {
    let mut img = RgbImage::new(w, h);
    let inner = scene(w - 2 * side, h - 2 * top, 1);
    image::imageops::replace(&mut img, &inner, i64::from(side), i64::from(top));
    img
}

#[test]
fn black_bars_are_cut_off() {
    let cut = crop_bars(&barred(640, 360, 45, 0));
    assert_eq!((cut.width(), cut.height()), (640, 360 - 2 * 47));
    let cut = crop_bars(&barred(640, 360, 0, 80));
    assert_eq!((cut.width(), cut.height()), (640 - 2 * 82, 360));
    let cut = crop_bars(&barred(640, 360, 45, 80));
    assert_eq!((cut.width(), cut.height()), (476, 266));
    // Nothing to cut, and a picture that is dark all over is not all bar.
    assert_eq!(crop_bars(&scene(640, 360, 2)).dimensions(), (640, 360));
    assert_eq!(crop_bars(&RgbImage::new(640, 360)).dimensions(), (640, 360));
}

#[test]
fn dark_blurred_flat_and_lettered_frames_are_left_out() {
    assert!(judge(&scene(640, 360, 3)).is_some());
    let mut dark = scene(640, 360, 3);
    dark.pixels_mut().for_each(|p| p.0 = p.0.map(|c| c / 8));
    assert_eq!(judge(&dark), None, "dark");
    assert_eq!(judge(&RgbImage::from_pixel(640, 360, Rgb([120, 40, 40]))), None, "one colour");
    // Far out of focus: the picture made tiny and drawn large again.
    let tiny = image::imageops::thumbnail(&scene(640, 360, 3), 12, 7);
    let soft = image::imageops::resize(&tiny, 640, 360, image::imageops::FilterType::CatmullRom);
    assert_eq!(judge(&soft), None, "blurred");
    let credits = RgbImage::from_fn(640, 360, |x, y| {
        let ink = y % 30 < 12 && x % 14 < 8 && (160..480).contains(&x);
        Rgb(if ink { [240, 240, 240] } else { [90, 90, 90] })
    });
    assert_eq!(judge(&credits), None, "lettering");
}

#[test]
fn the_cut_keeps_what_matters() {
    // A plain picture with something lively near its right.
    let mut wide = RgbImage::from_pixel(900, 450, Rgb([100, 100, 100]));
    image::imageops::replace(&mut wide, &scene(200, 450, 5), 620, 0);
    let cut = poster_crop(&wide);
    assert_eq!(cut.dimensions(), (300, 450));
    assert!((0..300).filter(|&x| cut.get_pixel(x, 200).0 != [100, 100, 100]).count() >= 195, "the lively part is in");
    // Nothing to tell apart: the middle. A tall one loses height.
    assert_eq!(poster_crop(&RgbImage::new(900, 450)).dimensions(), (300, 450));
    assert_eq!(poster_crop(&scene(300, 600, 1)).dimensions(), (300, 450));
}

#[test]
fn the_best_of_ten_frames_is_taken_and_watching_stops_it() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("frame.jpg");
    let seen = RefCell::new(Vec::new());
    // The frames are dark but one, which is taken late in the film.
    let run = |args: &[String]| -> Result<(), String> {
        let at: f64 = args[args.iter().position(|a| a == "-ss").unwrap() + 1].parse().unwrap();
        seen.borrow_mut().push(at);
        let img = if at == 620.0 { barred(1280, 720, 90, 0) } else { RgbImage::new(1280, 720) };
        img.save(args.last().unwrap()).map_err(|e| e.to_string())
    };
    let input = ["-i".to_owned(), "film.mkv".to_owned()];
    let Some(Frames::Good(best)) = best_frame(&run, &input, 1000.0, &work, &|| false) else { panic!("no frame") };
    assert!(best.height() < 720 - 170, "its bars are cut off");
    assert_eq!(seen.borrow().len(), 10);
    assert!(seen.borrow().iter().all(|&at| (90.0..=780.0).contains(&at)), "away from the start and the end");
    assert!(!work.exists());
    assert!(best_frame(&run, &input, 1000.0, &work, &|| true).is_none());
    let failing = |_: &[String]| -> Result<(), String> { Err("no".into()) };
    assert!(matches!(best_frame(&failing, &input, 1000.0, &work, &|| false), Some(Frames::Unreadable)));
}
