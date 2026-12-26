// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Making the quick karaoke version of a song: FFmpeg reads it, [`witty_voice`] takes the voice out a
//! piece at a time, and a second FFmpeg writes both that and the song itself, sample for sample. The
//! song is never whole in memory and nothing uncompressed is put on the disk.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use witty_voice::{Strength, VoiceRemover};
use wms_media::proc::{self, Child};
use wms_media::{Tail, Tools};

use crate::error::{Error, Result};

/// The instrumental's file in the song's folder for one strength.
pub const INSTRUMENTAL: &str = "instrumental.m4a";
/// The whole song, encoded in the same run, so an app can blend the two sample for sample: that
/// blend is how much of the voice is taken out.
pub const FULL: &str = "full.m4a";

/// The two stereo files from the four channels sent: the instrumental's pair, then the song's.
const FILTER: &str = "[0:a]asplit=2[a][b];[a]pan=stereo|c0=c0|c1=c1[music];[b]pan=stereo|c0=c2|c1=c3[full]";

/// How each of the two files is encoded.
const ENCODE: [&str; 14] = [
    "-vn",
    "-sn",
    "-dn",
    "-map_metadata",
    "-1",
    "-c:a",
    "aac",
    "-b:a",
    "160k",
    "-movflags",
    "+faststart",
    "-f",
    "mp4",
    "-y",
];

/// The longest one song may take.
const TIMEOUT: Duration = Duration::from_secs(20 * 60);

async fn tail(from: Option<impl AsyncRead + Unpin>) -> String {
    let mut tail = Tail::new(2 << 10, 6 << 10);
    let Some(mut from) = from else { return String::new() };
    let mut buf = [0u8; 4096];
    while let Ok(n) = from.read(&mut buf).await {
        if n == 0 {
            break;
        }
        tail.write(&buf[..n]);
    }
    tail.text().trim().to_owned()
}

/// Runs the song through: decode, take the voice out, encode both.
async fn convert(tools: &Tools, read: &[OsString], write: &[OsString], mut remover: VoiceRemover) -> Result<()> {
    let mut decoder = Child::spawn(&tools.ffmpeg, read, true, Stdio::piped(), Stdio::piped())?;
    let mut encoder =
        Child::spawn_with_stdin(&tools.ffmpeg, write, true, Stdio::piped(), Stdio::null(), Stdio::piped())?;
    let (decoded, decoder_said) = (decoder.inner_mut().stdout.take(), decoder.inner_mut().stderr.take());
    let (sink, encoder_said) = (encoder.inner_mut().stdin.take(), encoder.inner_mut().stderr.take());
    let (Some(mut decoded), Some(mut sink)) = (decoded, sink) else {
        return Err(Error::Song("FFmpeg couldn't be joined up".into()));
    };
    let pass = async {
        let mut buf = vec![0u8; 64 << 10];
        // Bytes of a sample pair not yet whole, the song's samples waiting for their instrumental.
        let mut bytes = Vec::new();
        let mut waiting = VecDeque::new();
        let (mut ready, mut out) = (Vec::new(), Vec::new());
        loop {
            let n = decoded.read(&mut buf).await?;
            bytes.extend_from_slice(&buf[..n]);
            let whole = bytes.len() / 8 * 8;
            let samples: Vec<f32> = bytes[..whole]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect();
            bytes.drain(..whole);
            waiting.extend(samples.iter().copied());
            if n == 0 {
                remover.finish(&mut ready);
            } else {
                remover.push(&samples, &mut ready);
            }
            out.clear();
            for pair in ready.as_chunks::<2>().0 {
                let song = [waiting.pop_front().unwrap_or(0.0), waiting.pop_front().unwrap_or(0.0)];
                for sample in [pair[0], pair[1], song[0], song[1]] {
                    out.extend_from_slice(&sample.to_le_bytes());
                }
            }
            ready.clear();
            sink.write_all(&out).await?;
            if n == 0 {
                break;
            }
        }
        sink.shutdown().await?;
        drop(sink);
        Ok::<_, std::io::Error>(remover.is_one_channel())
    };
    let (passed, decoder_said, encoder_said) = tokio::join!(
        async {
            let passed = pass.await;
            // Nothing reads the decoder any more, so it is stopped if the writing gave up.
            if passed.is_err() {
                let _ = decoder.kill().await;
            }
            passed
        },
        tail(decoder_said),
        tail(encoder_said),
    );
    let (read, written) = (decoder.wait().await?, encoder.wait().await?);
    if !written.success() {
        return Err(Error::Song(format!("FFmpeg: {}: {encoder_said}", proc::describe_status(&written))));
    }
    let one_channel = passed?;
    if !read.success() {
        return Err(Error::Song(format!("FFmpeg: {}: {decoder_said}", proc::describe_status(&read))));
    }
    if one_channel { Err(Error::Mono) } else { Ok(()) }
}

/// Makes the pair for `song` in `dir`.
pub async fn make(tools: &Tools, song: &Path, dir: &Path, strength: Strength) -> Result<()> {
    let info = tools.probe(song).await?;
    let Some(audio) = info.audio().next().and_then(|s| s.audio.as_ref()) else {
        return Err(Error::Song("there is no sound in it".into()));
    };
    if audio.channels == 1 {
        return Err(Error::Mono);
    }
    // The two rates AAC players all take; anything else becomes the second.
    let rate: u32 = if audio.sample_rate == Some(44_100) { 44_100 } else { 48_000 };
    let hz = rate.to_string();
    tokio::fs::create_dir_all(dir).await?;
    let (instrumental, full) = (dir.join(".instrumental.tmp"), dir.join(".full.tmp"));
    let mut read = proc::args(["-v", "error", "-nostdin", "-threads", "1"]);
    read.extend(wms_media::file_input(song));
    read.extend(proc::args(["-map", "0:a:0", "-ac", "2", "-ar", &hz, "-f", "f32le", "pipe:1"]));
    let mut write = proc::args(["-v", "error", "-threads", "1", "-f", "f32le", "-ar", &hz, "-ac", "4", "-i", "pipe:0"]);
    write.extend(proc::args(["-filter_complex", FILTER, "-map", "[music]"]));
    write.extend(proc::args(ENCODE));
    write.push(instrumental.clone().into());
    write.extend(proc::args(["-map", "[full]"]));
    write.extend(proc::args(ENCODE));
    write.push(full.clone().into());
    let remover = VoiceRemover::new(rate, 1.0, strength);
    let made = async {
        tokio::time::timeout(TIMEOUT, convert(tools, &read, &write, remover))
            .await
            .map_err(|_| Error::Song("it took too long".into()))??;
        let usable = |p: &Path| crate::stems::plain(p).is_some_and(|n| n > 0 && n <= crate::stems::MAX_STEM);
        if !usable(&instrumental) || !usable(&full) {
            return Err(Error::Song("FFmpeg made nothing usable".into()));
        }
        // The full song first: it is only used once the instrumental is there.
        tokio::fs::rename(&full, dir.join(FULL)).await?;
        tokio::fs::rename(&instrumental, dir.join(INSTRUMENTAL)).await?;
        Ok(())
    }
    .await;
    for partial in [&instrumental, &full] {
        let _ = tokio::fs::remove_file(partial).await;
    }
    made
}
