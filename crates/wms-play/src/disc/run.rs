// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Running a disc title: the guarded reader's bytes go to FFmpeg's standard input, and FFmpeg writes HLS.
//!
//! The reader runs on a blocking thread and hands chunks over a small channel, so memory stays at a few chunks however
//! long the title is. When the reader stops at a scrambled unit the channel closes, FFmpeg finishes with what it was
//! given, and [`Running::wait`] says why it stopped.

use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use wms_guard::{GuardedReader, Refused, refused_from};
use wms_media::{Child, MediaInfo, Tools};

use super::media::{DiscError, ListedFile, Media, Resolved};
use super::plan::{Settings, hls_args, pipe_input, still_args};
use crate::hls::Quality;

/// How much of the start of the guarded stream is looked at to decide how to convert it (tone mapping, the size).
pub const PROBE_BYTES: usize = 2 << 20;
/// How much is passed to FFmpeg at a time.
const CHUNK: usize = 64 << 10;
/// How many chunks wait for FFmpeg.
const QUEUE: usize = 4;
/// The largest picture a still may be.
const MAX_STILL: u64 = 16 << 20;

/// Starts disc streams and pictures. One per server.
#[derive(Debug, Clone)]
pub struct Runner {
    tools: Arc<Tools>,
    settings: Settings,
}

/// A conversion that is running.
pub struct Running {
    child: Child,
    pump: JoinHandle<()>,
    feed: JoinHandle<()>,
    refused: Arc<Mutex<Option<Refused>>>,
    stderr: JoinHandle<String>,
    /// What the head of the stream showed, when ffprobe could read it.
    pub info: Option<MediaInfo>,
    /// The playlist FFmpeg writes, in the folder it was given.
    pub playlist: PathBuf,
}

fn read_error(e: &std::io::Error) -> DiscError {
    match refused_from(e) {
        Some(r) => DiscError::Refused(r),
        None => DiscError::Ffmpeg(format!("the title could not be read: {e}")),
    }
}

/// Reads the guarded stream on a blocking thread and queues it. Ends at the end of the stream, at a refusal (kept),
/// or when FFmpeg stops listening.
fn pump(mut reader: GuardedReader, refused: Arc<Mutex<Option<Refused>>>) -> (mpsc::Receiver<Vec<u8>>, JoinHandle<()>) {
    let (tx, rx) = mpsc::channel::<Vec<u8>>(QUEUE);
    let task = tokio::task::spawn_blocking(move || {
        let mut buf = vec![0u8; CHUNK];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => return,
                Ok(n) => {
                    if tx.blocking_send(buf[..n].to_vec()).is_err() {
                        return;
                    }
                }
                Err(e) => {
                    if let Some(r) = refused_from(&e)
                        && let Ok(mut slot) = refused.lock()
                    {
                        *slot = Some(r);
                    } else {
                        tracing::warn!(target: "transcode", err = %e, "a disc title could not be read to the end");
                    }
                    return;
                }
            }
        }
    });
    (rx, task)
}

/// Writes queued chunks to FFmpeg's standard input and closes it at the end.
fn feed(mut rx: mpsc::Receiver<Vec<u8>>, mut stdin: tokio::process::ChildStdin) -> JoinHandle<()> {
    tokio::spawn(async move {
        while let Some(chunk) = rx.recv().await {
            if stdin.write_all(&chunk).await.is_err() {
                break; // FFmpeg has all it wants
            }
        }
        let _ = stdin.shutdown().await;
    })
}

impl Runner {
    /// A runner that converts with `tools`' FFmpeg.
    #[must_use]
    pub fn new(tools: Arc<Tools>, settings: Settings) -> Runner {
        Runner { tools, settings }
    }

    /// The same runner, converting with this quality.
    #[must_use]
    pub fn with_quality(&self, quality: Quality) -> Runner {
        Runner { tools: self.tools.clone(), settings: Settings { quality, ..self.settings.clone() } }
    }

    /// Opens the title from `from_seg`'s time, probes the head of it, and looks at the first bytes.
    async fn open(&self, res: &Resolved, byte: u64) -> Result<(GuardedReader, Option<MediaInfo>, Vec<u8>), DiscError> {
        let mut reader = res.plan().open(byte);
        let head = match reader.peek(PROBE_BYTES) {
            Ok(h) => h.to_vec(),
            Err(e) => return Err(read_error(&e)),
        };
        let format = if res.media().container == "mpegts" { "mpegts" } else { "mpeg" };
        // What the stream says about itself decides the tone mapping and the size; a probe that fails leaves it to
        // what the module said.
        let info = self.tools.probe_bytes(&head, Some(format)).await.ok();
        Ok((reader, info, head))
    }

    /// Starts converting `media` to HLS in `dir`, from HLS segment `from_seg` (0 for the start).
    ///
    /// # Errors
    /// [`DiscError`]: the request is not valid, the title is encrypted, or FFmpeg can't be started.
    pub async fn start(
        &self,
        media: &Media,
        listed: &[ListedFile],
        dir: &Path,
        from_seg: u32,
    ) -> Result<Running, DiscError> {
        let res = media.resolve(listed)?;
        tokio::fs::create_dir_all(dir)
            .await
            .map_err(|e| DiscError::Ffmpeg(format!("no folder for the stream: {e}")))?;
        let seg_len = if self.settings.segment_sec > 0.0 { self.settings.segment_sec } else { 4.0 };
        let at = res.locate(f64::from(from_seg) * seg_len);
        let (reader, info, head) = self.open(&res, at.byte).await?;
        let input = pipe_input(&head)?;
        drop(head);
        let (args, _) = hls_args(&res, info.as_ref(), input, dir, from_seg, &self.settings);
        tracing::debug!(target: "transcode", args = %wms_media::redact_args(&args), "disc ffmpeg command");
        let mut child =
            Child::spawn_with_stdin(&self.tools.ffmpeg, &args, false, Stdio::piped(), Stdio::null(), Stdio::piped())
                .map_err(|e| DiscError::Ffmpeg(e.to_string()))?;
        let stdin = child.inner_mut().stdin.take().ok_or_else(|| DiscError::Ffmpeg("no pipe to FFmpeg".into()))?;
        let mut err = child.inner_mut().stderr.take();
        let stderr = tokio::spawn(async move {
            let mut text = Vec::new();
            if let Some(e) = err.as_mut() {
                let _ = e.take(16 << 10).read_to_end(&mut text).await;
                // Keep reading so FFmpeg never waits on a full pipe.
                let _ = tokio::io::copy(e, &mut tokio::io::sink()).await;
            }
            String::from_utf8_lossy(&text).into_owned()
        });
        let refused = Arc::new(Mutex::new(None));
        let (rx, pump) = pump(reader, refused.clone());
        let feed = feed(rx, stdin);
        let first = format!("ffmpeg-{from_seg}.m3u8");
        Ok(Running { child, pump, feed, refused, stderr, info, playlist: dir.join(first) })
    }

    /// One JPEG of the picture at `at` seconds into the title.
    ///
    /// # Errors
    /// [`DiscError`], as [`Runner::start`].
    pub async fn still(&self, media: &Media, listed: &[ListedFile], at: f64) -> Result<Vec<u8>, DiscError> {
        let res = media.resolve(listed)?;
        let start = res.locate(at);
        let (reader, info, _head) = self.open(&res, start.byte).await?;
        let args: Vec<OsString> = still_args(&res, info.as_ref(), start.skip_sec);
        let mut child =
            Child::spawn_with_stdin(&self.tools.ffmpeg, &args, false, Stdio::piped(), Stdio::piped(), Stdio::null())
                .map_err(|e| DiscError::Ffmpeg(e.to_string()))?;
        let stdin = child.inner_mut().stdin.take().ok_or_else(|| DiscError::Ffmpeg("no pipe to FFmpeg".into()))?;
        let mut stdout = child.inner_mut().stdout.take().ok_or_else(|| DiscError::Ffmpeg("no output".into()))?;
        let refused = Arc::new(Mutex::new(None));
        let (rx, pump) = pump(reader, refused.clone());
        let feed = feed(rx, stdin);
        let mut jpeg = Vec::new();
        let done = {
            let mut limited = (&mut stdout).take(MAX_STILL);
            let read = limited.read_to_end(&mut jpeg);
            tokio::time::timeout(std::time::Duration::from_secs(60), read).await
        };
        // FFmpeg has its picture (or has given up); the reader has no more to do.
        let _ = child.kill().await;
        feed.abort();
        let _ = pump.await;
        if let Some(r) = refused.lock().ok().and_then(|g| g.clone()) {
            return Err(DiscError::Refused(r));
        }
        match done {
            Ok(Ok(_)) if !jpeg.is_empty() => Ok(jpeg),
            _ => Err(DiscError::Ffmpeg("no picture could be made there".into())),
        }
    }
}

impl std::fmt::Debug for Running {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Running").field("playlist", &self.playlist).finish_non_exhaustive()
    }
}

impl Running {
    /// Waits until FFmpeg has finished.
    ///
    /// # Errors
    /// [`DiscError::Refused`] when the title was stopped at an encrypted unit (what FFmpeg wrote before it is clear,
    /// and the caller should drop it), otherwise [`DiscError::Ffmpeg`] when FFmpeg failed.
    pub async fn wait(mut self) -> Result<(), DiscError> {
        let status = self.child.wait().await.map_err(|e| DiscError::Ffmpeg(e.to_string()))?;
        let _ = self.feed.await;
        let _ = self.pump.await;
        if let Some(r) = self.refused.lock().ok().and_then(|g| g.clone()) {
            return Err(DiscError::Refused(r));
        }
        if status.success() {
            return Ok(());
        }
        let said = self.stderr.await.unwrap_or_default();
        Err(DiscError::Ffmpeg(format!(
            "FFmpeg failed ({}): {}",
            wms_media::proc::describe_status(&status),
            said.trim()
        )))
    }

    /// Stops it now.
    pub async fn stop(mut self) {
        let _ = self.child.kill().await;
        self.feed.abort();
        let _ = self.pump.await;
    }

    /// Whether the title was stopped at an encrypted unit so far.
    #[must_use]
    pub fn refusal(&self) -> Option<Refused> {
        self.refused.lock().ok().and_then(|g| g.clone())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::process::Command;

    use wms_media::Locate;

    use super::*;
    use crate::disc::Segment;

    /// The system FFmpeg, or None (the test then passes without doing anything).
    async fn tools() -> Option<Arc<Tools>> {
        let l = Locate { search_dirs: vec!["/opt/homebrew/bin".into(), "/usr/local/bin".into()], ..Locate::default() };
        Tools::locate(l).await.ok().map(Arc::new)
    }

    /// Six seconds of picture and silence as DVD sectors, made by FFmpeg.
    fn make_vob(tools: &Tools, dir: &Path) -> Option<Vec<u8>> {
        let out = dir.join("src.vob");
        let ok = Command::new(&tools.ffmpeg)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=duration=6:size=160x120:rate=25"])
            .args(["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo", "-t", "6"])
            .args(["-c:v", "mpeg2video", "-b:v", "400k", "-c:a", "mp2", "-f", "vob"])
            .arg(&out)
            .status()
            .ok()?
            .success();
        ok.then(|| std::fs::read(&out).ok()).flatten()
    }

    /// The seconds a playlist lists.
    fn listed_seconds(playlist: &Path) -> f64 {
        std::fs::read_to_string(playlist)
            .unwrap()
            .lines()
            .filter_map(|l| l.strip_prefix("#EXTINF:"))
            .filter_map(|l| l.trim_end_matches(',').split(',').next()?.parse::<f64>().ok())
            .sum()
    }

    struct Title {
        _dir: tempfile::TempDir,
        listed: Vec<ListedFile>,
        media: Media,
        bytes: Vec<u8>,
    }

    /// The film split into two files at a pack boundary and named by extents across both.
    fn title(tools: &Tools) -> Option<Title> {
        let dir = tempfile::tempdir().unwrap();
        let bytes = make_vob(tools, dir.path())?;
        assert_eq!(bytes.len() % 2048, 0, "FFmpeg wrote whole sectors");
        // Where a disc cuts a title: at a sector with a sequence header, from where a decoder can begin.
        let seq = bytes[bytes.len() / 2..].windows(4).position(|w| w == [0, 0, 1, 0xB3]).unwrap();
        let cut = (bytes.len() / 2 + seq) / 2048 * 2048;
        let (a, b) = (dir.path().join("VTS_01_1.VOB"), dir.path().join("VTS_01_2.VOB"));
        std::fs::write(&a, &bytes[..cut]).unwrap();
        std::fs::write(&b, &bytes[cut..]).unwrap();
        let (n1, n2) = (cut as i64, (bytes.len() - cut) as i64);
        let media = Media {
            kind: "clip".into(),
            container: "mpeg".into(),
            files: vec!["VTS_01_1.VOB".into(), "VTS_01_2.VOB".into()],
            extents: vec![[0, 0, n1], [1, 0, n2]],
            segments: vec![
                Segment { bytes: n1, start_sec: 0.0, duration_sec: 3.0, base_pts: -1 },
                Segment { bytes: n2, start_sec: 3.0, duration_sec: 3.0, base_pts: -1 },
            ],
            video: 0xE0,
            audio: 0xC0,
            duration_sec: 6.0,
            ..Media::default()
        };
        let listed = vec![
            ListedFile { name: "VTS_01_1.VOB".into(), path: a },
            ListedFile { name: "VTS_01_2.VOB".into(), path: b },
        ];
        Some(Title { _dir: dir, listed, media, bytes })
    }

    /// A title split across two files plays for its whole length as HLS.
    #[tokio::test]
    async fn a_split_title_plays_its_whole_length() {
        let Some(tools) = tools().await else { return };
        let Some(t) = title(&tools) else { return };
        let out = tempfile::tempdir().unwrap();
        let runner = Runner::new(tools, Settings { segment_sec: 2.0, ..Settings::default() });
        let run = runner.start(&t.media, &t.listed, out.path(), 0).await.unwrap();
        assert!(run.info.as_ref().is_some_and(|i| i.video().is_some()), "the head was probed");
        let playlist = run.playlist.clone();
        run.wait().await.unwrap();
        let secs = listed_seconds(&playlist);
        assert!((secs - 6.0).abs() < 0.6, "the playlist lists {secs} s");
        assert!(std::fs::read_to_string(&playlist).unwrap().contains("#EXT-X-ENDLIST"));
        assert!(out.path().join("init.mp4").exists());
    }

    /// Starting from a later segment plays what is left, numbered where the player expects it.
    #[tokio::test]
    async fn a_later_start_plays_the_rest() {
        let Some(tools) = tools().await else { return };
        let Some(t) = title(&tools) else { return };
        let out = tempfile::tempdir().unwrap();
        let runner = Runner::new(tools, Settings { segment_sec: 2.0, ..Settings::default() });
        // Segment 2 is at 4 s: in the second part, 1 s in.
        let run = runner.start(&t.media, &t.listed, out.path(), 2).await.unwrap();
        let playlist = run.playlist.clone();
        assert!(playlist.ends_with("ffmpeg-2.m3u8"));
        run.wait().await.unwrap();
        let text = std::fs::read_to_string(&playlist).unwrap();
        assert!(text.contains("#EXT-X-MEDIA-SEQUENCE:2") || text.contains("seg00002"), "{text}");
        let secs = listed_seconds(&playlist);
        assert!((1.0..=3.2).contains(&secs), "the rest is about two seconds, not {secs}");
    }

    /// A pack scrambled in the middle stops the stream there, and the person is told why.
    #[tokio::test]
    async fn a_scrambled_pack_stops_the_stream() {
        let Some(tools) = tools().await else { return };
        let Some(mut t) = title(&tools) else { return };
        // Set the scrambling bits of the first PES in a pack past the middle of the second file.
        let path = t.listed[1].path.clone();
        let mut b = std::fs::read(&path).unwrap();
        let mut hit = false;
        for sector in (b.len() / 2 / 2048..b.len() / 2048).map(|s| s * 2048) {
            let p = &mut b[sector..sector + 2048];
            if p[..4] == [0, 0, 1, 0xBA] && p[14..17] == [0, 0, 1] && p[17] == 0xE0 {
                p[20] |= 0x30;
                hit = true;
                break;
            }
        }
        assert!(hit);
        std::fs::write(&path, &b).unwrap();
        t.bytes.clear();
        let out = tempfile::tempdir().unwrap();
        let runner = Runner::new(tools, Settings { segment_sec: 2.0, ..Settings::default() });
        let run = runner.start(&t.media, &t.listed, out.path(), 0).await.unwrap();
        match run.wait().await {
            Err(DiscError::Refused(r)) => assert_eq!(r.message(), wms_guard::DISC_REFUSAL),
            other => panic!("expected the refusal, got {other:?}"),
        }
    }

    /// A title scrambled from its first pack is refused before FFmpeg is started.
    #[tokio::test]
    async fn a_scrambled_title_does_not_start() {
        let Some(tools) = tools().await else { return };
        let Some(t) = title(&tools) else { return };
        let path = t.listed[0].path.clone();
        let mut b = std::fs::read(&path).unwrap();
        let pes = (0..2040).find(|&i| b[i..i + 3] == [0, 0, 1] && matches!(b[i + 3], 0xE0 | 0xC0)).unwrap();
        b[pes + 6] |= 0x30;
        std::fs::write(&path, &b).unwrap();
        let out = tempfile::tempdir().unwrap();
        let runner = Runner::new(tools, Settings::default());
        let err = runner.start(&t.media, &t.listed, out.path(), 0).await.unwrap_err();
        assert!(matches!(err, DiscError::Refused(_)), "{err:?}");
        let err = runner.still(&t.media, &t.listed, 1.0).await.unwrap_err();
        assert!(matches!(err, DiscError::Refused(_)), "{err:?}");
    }

    /// A range outside the files is refused before anything is read.
    #[tokio::test]
    async fn a_range_outside_the_files_is_refused() {
        let Some(tools) = tools().await else { return };
        let Some(mut t) = title(&tools) else { return };
        t.media.extents[1][2] += 1;
        t.media.segments.clear();
        let out = tempfile::tempdir().unwrap();
        let runner = Runner::new(tools, Settings::default());
        let err = runner.start(&t.media, &t.listed, out.path(), 0).await.unwrap_err();
        assert!(matches!(err, DiscError::Extent(_)), "{err:?}");
    }

    /// A menu's picture is a JPEG.
    #[tokio::test]
    async fn a_still_is_a_jpeg() {
        let Some(tools) = tools().await else { return };
        let Some(t) = title(&tools) else { return };
        let runner = Runner::new(tools, Settings::default());
        let jpeg = runner.still(&t.media, &t.listed, 1.0).await.unwrap();
        assert_eq!(&jpeg[..3], &[0xFF, 0xD8, 0xFF]);
        // From the second part, and with the size capped.
        let mut m = t.media.clone();
        m.max_height = 60;
        let jpeg = runner.still(&m, &t.listed, 4.0).await.unwrap();
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
    }
}
