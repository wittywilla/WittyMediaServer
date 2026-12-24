// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The files a module has made: where one may go, and an audio file made from a source.

use crate::{
    Inner,
    host::Call,
    route_media,
    transcode::{Also, Kind, Owned, Shown, Source, Title, busy, failed, inside, mismatch},
};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, PoisonError},
};
use tokio::sync::watch;
use witty_api::{
    Problem,
    host::{TranscodeOutput, TranscodeOutputFormat, TranscodeRequest, TranscodeRequestProfile, TranscodeStream},
};
use wms_play::hls::{Load, Slot};

/// An audio file's format, as FFmpeg is told it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SoundFile {
    container: &'static str,
    ends: &'static str,
}

impl SoundFile {
    pub(crate) fn of(format: TranscodeOutputFormat) -> Option<SoundFile> {
        let (container, ends) = match format {
            TranscodeOutputFormat::Aac => ("adts", "aac"),
            TranscodeOutputFormat::Flac => ("flac", "flac"),
            TranscodeOutputFormat::Opus => ("ogg", "opus"),
            TranscodeOutputFormat::Wav => ("wav", "wav"),
            _ => return None,
        };
        Some(SoundFile { container, ends })
    }

    /// The codec for this format at so many bits a sample.
    fn codec(self, bits: Option<i64>) -> &'static [&'static str] {
        match (self.ends, bits) {
            ("aac", _) => &["-c:a", "aac", "-b:a", "256k"],
            ("opus", _) => &["-c:a", "libopus", "-b:a", "160k"],
            ("flac", Some(24)) => &["-c:a", "flac", "-sample_fmt", "s32", "-bits_per_raw_sample", "24"],
            ("flac", _) => &["-c:a", "flac", "-sample_fmt", "s16"],
            (_, Some(24)) => &["-c:a", "pcm_s24le"],
            (_, Some(32)) => &["-c:a", "pcm_s32le"],
            _ => &["-c:a", "pcm_s16le"],
        }
    }
}

/// Whether what is asked of an audio file can be in one.
pub(crate) fn check_sound_file(b: &TranscodeRequest, o: &TranscodeOutput) -> Result<(), Problem> {
    let format = SoundFile::of(o.format).map(|f| f.ends).unwrap_or_default();
    if !matches!(b.profile, TranscodeRequestProfile::Auto | TranscodeRequestProfile::AudioFile) {
        return Err(mismatch("an audio file is made with profile audio-file or auto"));
    }
    let picture = b.still == Some(true) || b.warm == Some(true) || b.copy_video == Some(true);
    if picture || b.hdr.is_some() || b.max_height.is_some() || b.subtitle.is_some() || b.second_video.is_some() {
        return Err(mismatch("an audio file has sound alone"));
    }
    if o.append.is_some() {
        return Err(mismatch("append is for recordings"));
    }
    if o.sample_rate.is_some_and(|r| !(8000..=192_000).contains(&r)) {
        return Err(mismatch("sampleRate is 8000 to 192000"));
    }
    if format == "opus" && o.sample_rate.is_some_and(|r| ![8000, 12_000, 16_000, 24_000, 48_000].contains(&r)) {
        return Err(mismatch("opus is made at 8000, 12000, 16000, 24000 or 48000 hertz"));
    }
    let bits: &[i64] = match format {
        "flac" => &[16, 24],
        "wav" => &[16, 24, 32],
        _ => &[],
    };
    if o.bits.is_some_and(|x| !bits.contains(&x)) {
        return Err(mismatch("bits is 16 or 24 for flac, and 16, 24 or 32 for wav"));
    }
    if o.channels.is_some_and(|x| !(1..=8).contains(&x)) {
        return Err(mismatch("channels is 1 to 8"));
    }
    Ok(())
}

fn denied(what: &str, cap: &str) -> Problem {
    Problem::new(403, "WM2003", "The module may not do this", format!("{what} needs the capability {cap}"))
        .fix(format!("Ask for {cap} in witty.json's permissions."))
}

fn there_already() -> Problem {
    Problem::new(409, "WM4002", "It is there already", "a file a module makes never writes over one")
}

impl Inner {
    /// Where a file a module has made goes: `data:<path>` in its data folder, or `folder:<setting>/<path>` in the
    /// folder an administrator picked for that setting. `other` says it for anything else.
    pub(crate) async fn output_file(&self, c: &Call, to: &str, other: &str) -> Result<PathBuf, Problem> {
        let may = |cap: &str, what: &str| {
            c.capabilities.iter().any(|x| x == cap).then_some(()).ok_or_else(|| denied(what, cap))
        };
        if let Some(p) = to.strip_prefix("data:") {
            may("data", "writing to the data folder")?;
            return inside(self.data.join(&c.module), p, "output.to").await;
        }
        let Some((setting, rest)) = to.strip_prefix("folder:").and_then(|t| t.split_once('/')) else {
            return Err(mismatch(other));
        };
        let m = self.running(&c.module)?;
        let p = m.settings.as_ref().map_or(Value::Null, |s| s.0["properties"][setting].clone());
        if p["format"] != "folder" || p["x-witty-access"] != "write" {
            return Err(mismatch(format!(
                "{setting} isn't a folder setting the module writes (format folder, x-witty-access write)"
            )));
        }
        may("files.write", "writing to a picked folder")?;
        let (module, schema) = (c.module.clone(), m.settings.clone());
        let now = self.db.read(move |db| crate::data::settings(db, &module, schema.as_deref(), None)).await?;
        let picked = now.values.get(setting).and_then(Value::as_str).filter(|v| !v.is_empty());
        // With no folder picked it goes to the module's own.
        let folder = picked.map_or_else(|| self.data.join(&c.module), PathBuf::from);
        inside(folder, rest, "output.to").await
    }

    /// The new file an audio file is to be written to.
    pub(crate) async fn sound_to(&self, c: &Call, o: &TranscodeOutput) -> Result<PathBuf, Problem> {
        let other = "an audio file goes to a file: data:<path> or folder:<setting>/<path>";
        let file = self.output_file(c, o.to.as_deref().unwrap_or("stream"), other).await?;
        let ends = SoundFile::of(o.format).map(|f| f.ends).unwrap_or_default();
        if !file.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case(ends)) {
            return Err(mismatch(format!("output.to ends in .{ends}")));
        }
        if file.exists() {
            return Err(there_already());
        }
        if let Some(folder) = file.parent() {
            tokio::fs::create_dir_all(folder)
                .await
                .map_err(|e| Problem::new(422, "WM3002", "The folder can't be written", e.kind().to_string()))?;
        }
        Ok(file)
    }

    /// Makes `source`'s sound into the file `to`. It answers at once with a session, and the module hears when it is
    /// over. A file that isn't whole is taken away.
    pub(crate) fn sound_file(
        &self,
        c: &Call,
        source: Source,
        o: &TranscodeOutput,
        to: PathBuf,
    ) -> Result<TranscodeStream, Problem> {
        let cleared = |s: &Source| {
            if let Some(d) = &s.lists {
                let _ = std::fs::remove_dir_all(d);
            }
            s.also.clear();
        };
        let ready = self.transcoding().and_then(|t| {
            let load = Load { light: true, ..Load::default() };
            Ok((t.sessions.slot(load).ok_or_else(busy)?, t.tools.ffmpeg.clone()))
        });
        let format = SoundFile::of(o.format).ok_or_else(|| mismatch("not an audio format"));
        let ((slot, ffmpeg), format) = match ready.and_then(|r| Ok((r, format?))) {
            Ok(ready) => ready,
            Err(e) => {
                cleared(&source);
                return Err(e);
            }
        };
        let id = crate::transcode::session_id();
        let part = to.with_file_name(format!(".wms-part-{}", &witty_hostkit::secret()[..12]));
        let args = sound_args(&source, format, o, &part);
        let (stop, stopped) = watch::channel(false);
        let (over, done) = watch::channel(false);
        let kind = Kind::Recording { stop, done };
        let owned = Owned {
            module: c.module.clone(),
            bound: Vec::new(),
            lists: None,
            feed: None,
            also: Also::default(),
            kind,
            channel: None,
            title: Title::default(),
            shown: Shown::default(),
        };
        self.transcodes.lock().unwrap_or_else(PoisonError::into_inner).insert(id.clone(), owned);
        let (inner, ended) = (self.me.clone(), id.clone());
        tracing::info!(module = c.module, session = id, "a module's audio file started");
        tokio::spawn(async move {
            let why = make(&ffmpeg, &args, &source, slot, stopped).await;
            let why = if why == "done" { place(&part, &to).await } else { why };
            let _ = tokio::fs::remove_file(&part).await;
            cleared(&source);
            tracing::info!(session = ended, why, "a module's audio file ended");
            if let Some(inner) = inner.upgrade() {
                let owned = inner.transcodes.lock().unwrap_or_else(PoisonError::into_inner).remove(&ended);
                if let Some(o) = owned {
                    inner.tell_ended(&o.module, &ended, why);
                }
            }
            over.send_replace(true);
        });
        Ok(TranscodeStream { url: String::new(), session: Some(id), video_copied: None, video_not_copied: None })
    }
}

fn sound_args(s: &Source, format: SoundFile, o: &TranscodeOutput, to: &Path) -> Vec<std::ffi::OsString> {
    let mut args = wms_media::proc::args(["-hide_banner", "-loglevel", "error", "-nostdin", "-n"]);
    if s.start > 0.0 {
        args.extend(wms_media::proc::args(["-ss", &format!("{:.3}", s.start)]));
    }
    args.extend(s.input.args());
    let second = s.second.sound.as_ref();
    if let Some(second) = second {
        args.extend(second.timed.args(0.0));
    }
    match second {
        Some(second) => {
            let graph = second.graph("0:a:0", 1, 0.0, "anull");
            args.extend(wms_media::proc::args(["-filter_complex", &graph, "-map", "[aout]"]));
        }
        None => args.extend(wms_media::proc::args(["-map", "0:a:0"])),
    }
    args.extend(wms_media::proc::args(["-vn", "-sn", "-dn", "-map_metadata", "-1", "-t", &format!("{:.3}", s.length)]));
    args.extend(wms_media::proc::args(format.codec(o.bits).iter().copied()));
    if let Some(rate) = o.sample_rate {
        args.extend(wms_media::proc::args(["-ar", &rate.to_string()]));
    }
    if let Some(channels) = o.channels {
        args.extend(wms_media::proc::args(["-ac", &channels.to_string()]));
    }
    args.extend(wms_media::proc::args(["-f", format.container]));
    args.push(to.into());
    args
}

/// Runs FFmpeg until the file is made or `stopped` says to leave it, and says which in the words a module is told.
async fn make(
    ffmpeg: &Path,
    args: &[std::ffi::OsString],
    source: &Source,
    _slot: Slot,
    mut stopped: watch::Receiver<bool>,
) -> &'static str {
    let bytes: Option<Arc<route_media::Source>> = source.feed.as_ref().map(|f| f.source.clone());
    let child = wms_media::Child::spawn(ffmpeg, args, false, Stdio::null(), Stdio::null());
    let mut child = match child {
        Ok(c) => c,
        Err(error) => {
            failed("an audio file couldn't be made", error);
            return "source";
        }
    };
    let made = tokio::select! {
        status = child.wait() => status.is_ok_and(|s| s.success()),
        () = async { let _ = stopped.wait_for(|s| *s).await; } => {
            let _ = child.kill().await;
            return "stopped";
        }
    };
    match bytes.and_then(|b| b.broken()) {
        Some(p) if p.code == "DISC403" => "encrypted",
        Some(_) => "source",
        None if made => "done",
        None => "source",
    }
}

/// Gives a whole file its name, never over another.
async fn place(part: &Path, to: &Path) -> &'static str {
    let linked = tokio::fs::hard_link(part, to).await;
    let placed = match linked {
        Ok(()) => true,
        // A disk without links: the name is looked at first.
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => {
            !to.exists() && tokio::fs::rename(part, to).await.is_ok()
        }
        Err(_) => false,
    };
    if placed { "done" } else { "disk" }
}
