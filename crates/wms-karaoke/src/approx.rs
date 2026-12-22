// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The quick karaoke version, with FFmpeg alone: take the left channel from the right. Whatever is
//! the same in both, which in most studio recordings is the lead voice, cancels. The bass, mixed to
//! the centre too, is put back from the sum. It is approximate: it removes anything else mixed to the
//! centre, leaves reverb and backing voices, and does nothing for a mono song.

use std::path::Path;
use std::time::Duration;

use wms_media::Tools;
use wms_media::proc::{self, RunOptions};

use crate::error::{Error, Result};

/// The instrumental's file in the song's `approx` folder.
pub const INSTRUMENTAL: &str = "instrumental.m4a";
/// The whole song, encoded in the same run, so an app can blend the two sample for sample.
pub const FULL: &str = "full.m4a";

/// Both output channels carry the same left-minus-right: with left-minus-right in one and
/// right-minus-left in the other, a phone's single speaker adds the two and plays silence.
const FILTER: &str = "[0:a:0]aformat=channel_layouts=stereo,asplit=3[a][b][f];\
    [a]pan=stereo|c0=c0-c1|c1=c0-c1,highpass=f=120[side];\
    [b]pan=stereo|c0=0.5*c0+0.5*c1|c1=0.5*c0+0.5*c1,lowpass=f=120[bass];\
    [side][bass]amix=inputs=2:normalize=0[out]";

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

/// Makes the pair for `song` in `dir`.
pub async fn make(tools: &Tools, song: &Path, dir: &Path) -> Result<()> {
    let info = tools.probe(song).await?;
    let channels = info.audio().next().and_then(|s| s.audio.as_ref()).map(|a| a.channels);
    match channels {
        None => return Err(Error::Song("there is no sound in it".into())),
        Some(1) => return Err(Error::Mono),
        Some(_) => {}
    }
    tokio::fs::create_dir_all(dir).await?;
    let (instrumental, full) = (dir.join(".instrumental.tmp"), dir.join(".full.tmp"));
    let mut args = proc::args(["-v", "error", "-nostdin", "-threads", "1"]);
    args.extend(wms_media::file_input(song));
    args.extend(proc::args(["-filter_complex", FILTER, "-map", "[out]"]));
    args.extend(proc::args(ENCODE));
    args.push(instrumental.clone().into());
    args.extend(proc::args(["-map", "[f]"]));
    args.extend(proc::args(ENCODE));
    args.push(full.clone().into());
    let opts = RunOptions { low_priority: true, timeout: Some(Duration::from_secs(20 * 60)), ..RunOptions::default() };
    let made = async {
        proc::run_checked(&tools.ffmpeg, &args, &opts).await?;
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
