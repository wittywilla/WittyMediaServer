// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Graphics card readings for the statistics screen. No card means nothing is shown.
//!
//! The card's own tool (`nvidia-smi`) is a program of its own and takes a moment, so [`GpuReader`] only asks
//! when called and no more often than every five seconds; there is no timer here.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::machine::exec;

/// A graphics card, as far as its driver tells. `None` numbers are not known.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Gpu {
    /// The card's name.
    pub name: String,
    /// Percent busy.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub percent: Option<f64>,
    /// Percent of the video encoder in use.
    #[serde(rename = "encoderPercent", skip_serializing_if = "Option::is_none")]
    pub encoder_percent: Option<f64>,
    /// Percent of the video decoder in use.
    #[serde(rename = "decoderPercent", skip_serializing_if = "Option::is_none")]
    pub decoder_percent: Option<f64>,
    /// Memory in use, bytes.
    #[serde(rename = "memoryUsed", skip_serializing_if = "Option::is_none")]
    pub memory_used: Option<u64>,
    /// Memory the card has, bytes.
    #[serde(rename = "memoryTotal", skip_serializing_if = "Option::is_none")]
    pub memory_total: Option<u64>,
    /// Degrees Celsius.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub celsius: Option<f64>,
    /// Video encoding sessions going on.
    #[serde(rename = "encoderSessions", skip_serializing_if = "Option::is_none")]
    pub encoder_sessions: Option<u32>,
    /// Frames a second the encoder averages.
    #[serde(rename = "encoderFps", skip_serializing_if = "Option::is_none")]
    pub encoder_fps: Option<f64>,
}

/// What is asked of `nvidia-smi`.
pub const NVIDIA_QUERY: &str = "--query-gpu=name,utilization.gpu,utilization.encoder,utilization.decoder,memory.used,memory.total,temperature.gpu,encoder.stats.sessionCount,encoder.stats.averageFps";

/// The fewest seconds between two questions to the card.
pub const ASK_EVERY: Duration = Duration::from_secs(5);

fn number(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok() // "[N/A]" and "[Not Supported]" are not numbers
}

/// Reads `nvidia-smi`'s CSV (`--format=csv,noheader,nounits`). Memory comes in MiB and is given in bytes.
pub fn parse_nvidia_smi(text: &str) -> Vec<Gpu> {
    let mib = |s: &str| number(s).filter(|v| *v >= 0.0).map(|v| (v as u64) << 20);
    text.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.trim().split(',').collect();
            (f.len() >= 9).then(|| Gpu {
                name: f[0].trim().to_string(),
                percent: number(f[1]),
                encoder_percent: number(f[2]),
                decoder_percent: number(f[3]),
                memory_used: mib(f[4]),
                memory_total: mib(f[5]),
                celsius: number(f[6]),
                encoder_sessions: number(f[7]).map(|v| v as u32),
                encoder_fps: number(f[8]),
            })
        })
        .collect()
}

/// Reads what Linux's AMD driver offers in files under `drm_dir` (`/sys/class/drm`). Elsewhere, and for other
/// cards, there is nothing there and this finds nothing.
pub fn read_sysfs_gpus(drm_dir: &Path) -> Vec<Gpu> {
    let Ok(dir) = std::fs::read_dir(drm_dir) else { return Vec::new() };
    let mut cards: Vec<PathBuf> =
        dir.flatten().map(|e| e.path()).filter(|p| p.join("device/gpu_busy_percent").exists()).collect();
    cards.sort();
    cards
        .into_iter()
        .map(|card| {
            let dev = card.join("device");
            let num = |f: &str| std::fs::read_to_string(dev.join(f)).ok().and_then(|t| number(&t));
            let bytes = |f: &str| num(f).map(|v| v as u64);
            Gpu {
                name: format!("AMD {}", card.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
                percent: num("gpu_busy_percent"),
                memory_used: bytes("mem_info_vram_used"),
                memory_total: bytes("mem_info_vram_total"),
                ..Gpu::default()
            }
        })
        .collect()
}

/// Asks the graphics cards, at most every few seconds.
#[derive(Debug, Default)]
pub struct GpuReader {
    inner: Mutex<Cache>,
}

#[derive(Debug, Default)]
struct Cache {
    at: Option<Instant>,
    last: Vec<Gpu>,
    smi: Option<Option<PathBuf>>,
}

impl GpuReader {
    /// A reader that has not asked yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// What is known, asking again if it has been a while. Starts `nvidia-smi` when it is installed, so call it
    /// only while someone is looking.
    pub fn read(&self) -> Vec<Gpu> {
        let mut c = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if c.at.is_some_and(|t| t.elapsed() < ASK_EVERY) {
            return c.last.clone();
        }
        c.at = Some(Instant::now());
        let smi = c.smi.get_or_insert_with(|| exec::find_on_path("nvidia-smi")).clone();
        let mut out = Vec::new();
        if let Some(smi) = smi
            && let Ok(o) = exec::run(
                &smi.to_string_lossy(),
                &[NVIDIA_QUERY, "--format=csv,noheader,nounits"],
                Duration::from_secs(3),
            )
            && o.success
        {
            out = parse_nvidia_smi(&o.stdout);
        }
        out.extend(read_sysfs_gpus(Path::new("/sys/class/drm")));
        c.last = out.clone();
        out
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::unwrap_in_result)]
mod tests {
    use super::*;

    #[test]
    fn nvidia_smi_is_read_with_memory_in_mib() {
        let text = "NVIDIA GeForce RTX 3060, 12, 3, 0, 1024, 12288, 41, 2, 59.5\nTesla T4, [N/A], [Not Supported], 0, 0, 15360, 30, 0, [N/A]\nsome junk line\n";
        let g = parse_nvidia_smi(text);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].name, "NVIDIA GeForce RTX 3060");
        assert_eq!((g[0].percent, g[0].encoder_percent, g[0].celsius), (Some(12.0), Some(3.0), Some(41.0)));
        assert_eq!((g[0].memory_used, g[0].memory_total), (Some(1024 << 20), Some(12288 << 20)));
        assert_eq!((g[0].encoder_sessions, g[0].encoder_fps), (Some(2), Some(59.5)));
        assert_eq!((g[1].percent, g[1].encoder_percent, g[1].encoder_fps), (None, None, None));
        assert_eq!(g[1].memory_total, Some(15360 << 20));
    }

    #[test]
    fn no_card_means_nothing() {
        assert!(parse_nvidia_smi("").is_empty());
        assert!(read_sysfs_gpus(Path::new("/definitely/not/here")).is_empty());
    }

    #[test]
    fn amd_cards_are_read_from_files() {
        let d = tempfile::tempdir().unwrap();
        let dev = d.path().join("card0/device");
        std::fs::create_dir_all(&dev).unwrap();
        std::fs::write(dev.join("gpu_busy_percent"), "37\n").unwrap();
        std::fs::write(dev.join("mem_info_vram_used"), "1048576\n").unwrap();
        std::fs::write(dev.join("mem_info_vram_total"), "8589934592\n").unwrap();
        std::fs::create_dir_all(d.path().join("card1/device")).unwrap(); // a card with no readings
        let g = read_sysfs_gpus(d.path());
        assert_eq!(g.len(), 1);
        assert_eq!(
            (g[0].name.as_str(), g[0].percent, g[0].memory_used, g[0].memory_total),
            ("AMD card0", Some(37.0), Some(1_048_576), Some(8_589_934_592))
        );
    }

    #[test]
    fn the_reader_does_not_ask_twice_in_a_row() {
        let r = GpuReader::new();
        let first = r.read();
        assert_eq!(r.read(), first);
    }
}
