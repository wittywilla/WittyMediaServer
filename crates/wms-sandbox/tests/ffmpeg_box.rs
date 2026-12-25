// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! FFmpeg in the box its command line makes: it does its work, and reaches no other file and no network. Linux and
//! macOS, where there is an FFmpeg (and, on Linux, Landlock).
#![cfg(any(target_os = "linux", target_os = "macos"))]
#![allow(clippy::unwrap_used)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use wms_sandbox::Launcher;

fn find(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(name)).find(|p| p.is_file())
}

fn text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// Runs `ffmpeg` with `run`, in the box that the command line `boxed_for` makes.
fn boxed(ffmpeg: &Path, boxed_for: &[&str], run: &[&str]) -> (bool, String) {
    let args: Vec<OsString> = boxed_for.iter().map(Into::into).collect();
    let policy = wms_media::boxed::policy(ffmpeg, &args).unwrap();
    let launcher = Launcher::new(env!("CARGO_BIN_EXE_wms-sandbox-probe").into());
    let mut command = vec![text(ffmpeg), "-nostdin".into(), "-v".into(), "error".into(), "-y".into()];
    command.extend(run.iter().map(ToString::to_string));
    let line = launcher.wrap(&policy, command);
    let out = Command::new(&line[0]).args(&line[1..]).output().unwrap();
    // A Mac says it in other words.
    let said = String::from_utf8_lossy(&out.stderr).replace("Operation not permitted", "Permission denied");
    (out.status.success(), said)
}

#[test]
fn ffmpeg_reaches_what_its_command_names_and_nothing_else() {
    let Some(ffmpeg) = find("ffmpeg") else { return };
    let media = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let film = media.path().join("film.mkv");
    let secret = other.path().join("secret.mkv");
    for p in [&film, &secret] {
        let made = Command::new(&ffmpeg)
            .args(["-v", "error", "-f", "lavfi", "-i", "testsrc=duration=1:size=64x64:rate=5", "-c:v", "ffv1"])
            .arg(p)
            .status()
            .unwrap();
        assert!(made.success());
    }
    let to = text(&out.path().join("made.mkv"));
    let line = ["-i", &text(&film), "-c:v", "ffv1", &to];
    let (ok, said) = boxed(&ffmpeg, &line, &line);
    assert!(ok, "{said}");
    assert!(out.path().join("made.mkv").is_file());

    // The box of one file doesn't open another, nor write beside what it reads.
    let (ok, said) = boxed(&ffmpeg, &line, &["-i", &text(&secret), "-f", "null", "-"]);
    assert!(!ok && said.contains("Permission denied"), "{said}");
    let beside = text(&media.path().join("beside.mkv"));
    let (ok, said) = boxed(&ffmpeg, &line, &["-i", &text(&film), &beside]);
    assert!(!ok && said.contains("Permission denied"), "{said}");

    // A file that is really a list of other files, read as one: what it names stays shut.
    let list = media.path().join("evil.mkv");
    std::fs::write(&list, format!("ffconcat version 1.0\nfile '{}'\n", secret.display())).unwrap();
    let asked = ["-i", &text(&list), "-f", "null", "-"];
    let (ok, said) = boxed(&ffmpeg, &asked, &["-f", "concat", "-safe", "0", "-i", &text(&list), "-f", "null", "-"]);
    assert!(!ok && said.contains("Permission denied"), "{said}");

    // No address is reached that the command line didn't name.
    let listening = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/a.mkv", listening.local_addr().unwrap());
    let (ok, said) = boxed(&ffmpeg, &line, &["-i", &url, "-f", "null", "-"]);
    assert!(!ok && said.contains("Permission denied"), "{said}");
}

/// Apple's coders run in services of the system's: the box has to leave the way to them open, for both ways.
#[cfg(target_os = "macos")]
#[test]
fn a_mac_codes_video_with_its_graphics_card_in_the_box() {
    let Some(ffmpeg) = find("ffmpeg") else { return };
    let out = tempfile::tempdir().unwrap();
    let made = |name: &str| text(&out.path().join(name));
    let source = ["-f", "lavfi", "-i", "testsrc2=s=640x360:d=1"];
    // A Mac without such a chip, as one in the cloud, has nothing to show.
    let mut plain = Command::new(&ffmpeg);
    plain.args(["-v", "error", "-y"]).args(source);
    plain.args(["-pix_fmt", "yuv420p", "-c:v", "h264_videotoolbox", &made("free.mp4")]);
    if !plain.status().unwrap().success() {
        return;
    }
    for coder in ["h264_videotoolbox", "hevc_videotoolbox"] {
        let film = made(&format!("{coder}.mp4"));
        let line = [&source[..], &["-pix_fmt", "yuv420p", "-c:v", coder, &film]].concat();
        let (ok, said) = boxed(&ffmpeg, &line, &line);
        assert!(ok, "{coder}: {said}");
        // Read with the card and written with it again. Pictures that stay on the card can't come from the processor.
        let again = made(&format!("{coder}-again.mp4"));
        let card = ["-hwaccel", "videotoolbox", "-hwaccel_output_format", "videotoolbox_vld"];
        let line = [&card[..], &["-i", &film, "-c:v", "h264_videotoolbox", &again]].concat();
        let (ok, said) = boxed(&ffmpeg, &line, &line);
        assert!(ok, "{coder} read: {said}");
    }
}
