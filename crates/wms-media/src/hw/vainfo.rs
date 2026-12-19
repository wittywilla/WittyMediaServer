// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the chip's VA-API driver says it decodes (LIB2-078). Quick Sync decodes through the same driver on Linux, so this
//! holds for both.
//!
//! Which pictures a chip decodes depends on its generation: AV1 from Intel's 11th (Tiger Lake), HEVC at 10 bits from the 7th
//! (Kaby Lake), VP9 at 10 bits likewise, and an older chip has none of them. The pipelines' test decodes only a little
//! H.264, so a film in AV1 on an older chip would be sent to the chip's decoder, fail its first job, and only then decode on
//! the processor. `vainfo` (in the Docker image) lists the driver's profiles; without it, or where it says nothing, nothing
//! changes.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use crate::proc::{self, RunOptions};

/// What `vainfo` said about a render node.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VaInfo {
    /// The render node.
    pub device: String,
    /// `Intel iHD driver for Intel(R) Gen Graphics - 24.1.0 ()`.
    pub driver: String,
    /// VA profiles with a decoding entry point (`VAEntrypointVLD`).
    pub decode: BTreeSet<String>,
    /// VA profiles with an encoding entry point (`EncSlice` or `EncSliceLP`).
    pub encode: BTreeSet<String>,
    /// H.264 is encoded only in the low-power mode (no `EncSlice`), which keeps to a bitrate only with the HuC firmware.
    pub low_power_only: bool,
    /// What went wrong when `vainfo` failed.
    pub error: String,
}

/// The VA profiles that decode each codec, at 8 and at 10 bits.
fn va_profiles(codec: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    Some(match codec {
        "h264" => (&["VAProfileH264Main", "VAProfileH264High", "VAProfileH264ConstrainedBaseline"], &[]),
        "hevc" => (&["VAProfileHEVCMain"], &["VAProfileHEVCMain10"]),
        "vp9" => (&["VAProfileVP9Profile0"], &["VAProfileVP9Profile2"]),
        "av1" => (&["VAProfileAV1Profile0"], &["VAProfileAV1Profile0"]),
        "mpeg2video" => (&["VAProfileMPEG2Main", "VAProfileMPEG2Simple"], &[]),
        "vc1" => (&["VAProfileVC1Advanced", "VAProfileVC1Main", "VAProfileVC1Simple"], &[]),
        _ => return None,
    })
}

/// Reads `vainfo`'s output.
pub fn parse_va_info(device: &str, out: &str) -> VaInfo {
    let mut v = VaInfo { device: device.to_string(), ..VaInfo::default() };
    let (mut slice, mut lp) = (false, false);
    for line in out.lines() {
        let line = line.trim();
        if let Some((_, d)) = line.split_once("Driver version:") {
            v.driver = d.trim().to_string();
            continue;
        }
        let Some((prof, entry)) = line.split_once(':') else { continue };
        let (prof, entry) = (prof.trim(), entry.trim());
        if !prof.starts_with("VAProfile") || !entry.starts_with("VAEntrypoint") {
            continue;
        }
        match entry {
            "VAEntrypointVLD" => {
                v.decode.insert(prof.to_string());
            }
            "VAEntrypointEncSlice" | "VAEntrypointEncSliceLP" => {
                v.encode.insert(prof.to_string());
                if prof.starts_with("VAProfileH264") {
                    if entry == "VAEntrypointEncSlice" {
                        slice = true;
                    } else {
                        lp = true;
                    }
                }
            }
            _ => {}
        }
    }
    v.low_power_only = lp && !slice;
    v
}

impl VaInfo {
    /// Whether the driver decodes this codec at this depth: None when `vainfo` wasn't there or listed nothing, and then the
    /// chip is tried as before.
    pub fn decodes(&self, codec: &str, ten_bit: bool) -> Option<bool> {
        if self.decode.is_empty() {
            return None;
        }
        let Some((eight, ten)) = va_profiles(codec) else { return Some(false) };
        let profiles = if ten_bit { ten } else { eight };
        Some(profiles.iter().any(|p| self.decode.contains(*p)))
    }
}

/// Runs `vainfo` on a render node. No profiles and no error when there's no `vainfo` or no device.
pub async fn read_va_info(vainfo: Option<&Path>, device: &str) -> VaInfo {
    let Some(path) = vainfo.filter(|_| !device.is_empty()) else {
        return VaInfo { device: device.to_string(), ..VaInfo::default() };
    };
    let opts = RunOptions {
        low_priority: true,
        timeout: Some(Duration::from_secs(15)),
        stderr_head: 8 << 10,
        stderr_end: 0,
        ..RunOptions::default()
    };
    let out = proc::run(path, &proc::args(["--display", "drm", "--device", device]), &opts).await;
    let (text, ok) = match out {
        // vainfo writes its profile list to standard output and its libva chatter to standard error.
        Ok(o) => (format!("{}\n{}", o.stderr, String::from_utf8_lossy(&o.stdout)), o.success()),
        Err(e) => (e.to_string(), false),
    };
    let mut v = parse_va_info(device, &text);
    if !ok && v.decode.is_empty() {
        v.error = super::probe::last_lines(&text, 300);
    }
    v
}

/// The `vainfo` program, found on the `PATH`.
pub fn find_vainfo() -> Option<std::path::PathBuf> {
    let name = if cfg!(windows) { "vainfo.exe" } else { "vainfo" };
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(name)).find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// vainfo on an older Intel chip (9th generation): H.264, HEVC at 8 bits, VP9 at 8 bits, no AV1.
    pub(crate) const GEN9: &str = "libva info: VA-API version 1.22.0
libva info: Trying to open /usr/lib/x86_64-linux-gnu/dri/iHD_drv_video.so
libva info: va_openDriver() returns 0
vainfo: VA-API version: 1.22 (libva 2.22.0)
vainfo: Driver version: Intel iHD driver for Intel(R) Gen Graphics - 25.2.3 ()
vainfo: Supported profile and entrypoints
      VAProfileNone                   :\tVAEntrypointVideoProc
      VAProfileMPEG2Simple            :\tVAEntrypointVLD
      VAProfileMPEG2Main              :\tVAEntrypointVLD
      VAProfileH264Main               :\tVAEntrypointVLD
      VAProfileH264Main               :\tVAEntrypointEncSlice
      VAProfileH264Main               :\tVAEntrypointEncSliceLP
      VAProfileH264High               :\tVAEntrypointVLD
      VAProfileH264High               :\tVAEntrypointEncSlice
      VAProfileHEVCMain               :\tVAEntrypointVLD
      VAProfileHEVCMain               :\tVAEntrypointEncSlice
      VAProfileVP9Profile0            :\tVAEntrypointVLD
";

    /// vainfo on a chip that encodes only in low-power mode, with AV1 and 10-bit decoding.
    pub(crate) const LOW_POWER: &str = "vainfo: Driver version: Intel iHD driver for Intel(R) Gen Graphics - 24.1.0 ()
      VAProfileH264Main               :\tVAEntrypointVLD
      VAProfileH264Main               :\tVAEntrypointEncSliceLP
      VAProfileH264High               :\tVAEntrypointVLD
      VAProfileH264High               :\tVAEntrypointEncSliceLP
      VAProfileHEVCMain               :\tVAEntrypointVLD
      VAProfileHEVCMain10             :\tVAEntrypointVLD
      VAProfileVP9Profile0            :\tVAEntrypointVLD
      VAProfileVP9Profile2            :\tVAEntrypointVLD
      VAProfileAV1Profile0            :\tVAEntrypointVLD
";

    /// Port of TestParseVAInfo.
    #[test]
    fn vainfo_is_read() {
        let old = parse_va_info("/dev/dri/renderD128", GEN9);
        assert_eq!(old.driver, "Intel iHD driver for Intel(R) Gen Graphics - 25.2.3 ()");
        assert!(!old.low_power_only);
        assert!(old.encode.contains("VAProfileH264High") && !old.encode.contains("VAProfileNone"));
        let lp = parse_va_info("/dev/dri/renderD128", LOW_POWER);
        assert!(lp.low_power_only, "H.264 only through EncSliceLP should be low-power only");
        for (v, codec, ten, want) in [
            (&old, "h264", false, Some(true)),
            (&old, "hevc", false, Some(true)),
            (&old, "hevc", true, Some(false)),
            (&old, "av1", false, Some(false)),
            (&old, "vp9", true, Some(false)),
            (&old, "mpeg2video", false, Some(true)),
            (&old, "vc1", false, Some(false)),
            (&lp, "av1", true, Some(true)),
            (&lp, "hevc", true, Some(true)),
            (&lp, "vp9", true, Some(true)),
            (&lp, "h264", true, Some(false)), // 10-bit H.264: no chip decodes it
            (&lp, "mpeg4", false, Some(false)),
            (&VaInfo::default(), "av1", false, None),
        ] {
            assert_eq!(v.decodes(codec, ten), want, "{codec} 10-bit={ten} on {:?}", v.driver);
        }
    }

    #[tokio::test]
    async fn no_vainfo_says_nothing() {
        let v = read_va_info(None, "/dev/dri/renderD128").await;
        assert_eq!((v.device.as_str(), v.decode.len(), v.error.as_str()), ("/dev/dri/renderD128", 0, ""));
        assert_eq!(v.decodes("h264", false), None);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_vainfo_that_fails_says_why() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let fake = dir.path().join("vainfo");
        std::fs::write(
            &fake,
            "#!/bin/sh\necho 'libva error: vaGetDriverNames() failed with unknown libva error' >&2\nexit 1\n",
        )
        .unwrap_or_default();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap_or_default();
        let v = read_va_info(Some(&fake), "/dev/dri/renderD128").await;
        assert!(v.decode.is_empty() && v.error.contains("vaGetDriverNames"), "{v:?}");
    }
}
