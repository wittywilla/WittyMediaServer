// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What this server can do with its graphics chip, at a glance: the devices it sees and whether it may open them, and for each
//! use of a chip whether it is ready, with the reason when it isn't. Transcoding uses VA-API (and Quick Sync on Intel);
//! games draw with OpenGL through EGL, or with Vulkan. A NAS owner whose chip isn't used sees here which part is missing.
//!
//! EGL and Vulkan are only looked up, not run: the games' own check runs them, in their sandbox, when a game starts. The
//! lookups take the folders as parameters, so they are tested on folders of fixtures.

use std::path::{Path, PathBuf};

use super::devices::{self, GpuDevice};
use super::probe::{HwStatus, Probe};

/// One use of the chip: ready or not, and in words which driver or why not.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GraphicsCheck {
    /// Ready.
    pub ok: bool,
    /// Which driver, or why not.
    pub detail: String,
}

impl GraphicsCheck {
    fn no(detail: impl Into<String>) -> GraphicsCheck {
        GraphicsCheck { ok: false, detail: detail.into() }
    }

    fn yes(detail: impl Into<String>) -> GraphicsCheck {
        GraphicsCheck { ok: true, detail: detail.into() }
    }
}

/// What the server can do with its graphics chip.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Graphics {
    /// The devices.
    pub devices: Vec<GpuDevice>,
    /// The server runs in a container.
    pub container: bool,
    /// Video encoding on the chip (VA-API or Quick Sync).
    pub vaapi: GraphicsCheck,
    /// OpenGL for games, through EGL.
    pub egl: GraphicsCheck,
    /// Vulkan for games.
    pub vulkan: GraphicsCheck,
}

/// Where the shared libraries are looked for, as the dynamic loader would on Debian and the common distributions, with
/// `LD_LIBRARY_PATH` first (WSL's `/usr/lib/wsl/lib`, for one).
pub fn lib_dirs(ld_library_path: &str) -> Vec<PathBuf> {
    let triplet = match std::env::consts::ARCH {
        "x86_64" => "x86_64-linux-gnu",
        "aarch64" => "aarch64-linux-gnu",
        "arm" => "arm-linux-gnueabihf",
        "x86" => "i386-linux-gnu",
        _ => "",
    };
    let mut dirs: Vec<PathBuf> = ld_library_path.split(':').filter(|d| !d.is_empty()).map(PathBuf::from).collect();
    if !triplet.is_empty() {
        dirs.push(PathBuf::from(format!("/usr/lib/{triplet}")));
        dirs.push(PathBuf::from(format!("/lib/{triplet}")));
    }
    dirs.extend(["/usr/lib64", "/usr/lib", "/lib64", "/lib", "/usr/local/lib"].map(PathBuf::from));
    dirs
}

/// Where Vulkan's driver files are.
pub const VULKAN_ICD_DIRS: [&str; 3] =
    ["/usr/share/vulkan/icd.d", "/etc/vulkan/icd.d", "/usr/local/share/vulkan/icd.d"];

/// The first folder that has one of these files.
pub fn find_lib(dirs: &[PathBuf], names: &[&str]) -> Option<PathBuf> {
    dirs.iter().flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.exists())
}

fn mesa_gl(vendor: &str) -> &'static [&'static str] {
    match vendor {
        "intel" => &["iris_dri.so", "crocus_dri.so", "i915_dri.so"],
        "amd" => &["radeonsi_dri.so", "r600_dri.so"],
        _ => &[],
    }
}

fn mesa_vulkan(vendor: &str) -> &'static [&'static str] {
    match vendor {
        "intel" => &["intel_icd", "intel_hasvk_icd"],
        "amd" => &["radeon_icd"],
        _ => &[],
    }
}

/// The DRI drivers that draw on the processor.
const SOFTWARE_DRI: [&str; 3] = ["swrast_dri.so", "kms_swrast_dri.so", "libdril_dri.so"];

/// The answer when the only driver there is the processor's (llvmpipe for OpenGL, lavapipe for Vulkan): plainly a no, as
/// transcoding mustn't count it as a chip and a person shouldn't either.
fn software_only(driver: &str, why: &str) -> String {
    format!("Software (no graphics chip): only {driver}, on the processor. {why}")
}

fn file_names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> =
        std::fs::read_dir(dir).into_iter().flatten().filter_map(|e| e.ok()?.file_name().into_string().ok()).collect();
    v.sort();
    v
}

/// Whether OpenGL through EGL works for this vendor's chip.
pub fn egl_check(dirs: &[PathBuf], vendor: &str, no_device: &str) -> GraphicsCheck {
    if find_lib(dirs, &["libEGL.so.1"]).is_none() {
        return GraphicsCheck::no(
            "No OpenGL library (libEGL) is installed. In Docker, pull a newer image: 0.8.5-alpha and later have it.",
        );
    }
    if vendor == "nvidia" {
        if find_lib(dirs, &["libEGL_nvidia.so.0"]).is_none() {
            return GraphicsCheck::no(
                "NVIDIA's OpenGL library isn't here. In Docker, the NVIDIA Container Toolkit adds it when NVIDIA_DRIVER_CAPABILITIES includes graphics.",
            );
        }
        return GraphicsCheck::yes("NVIDIA");
    }
    if find_lib(dirs, &["libEGL_mesa.so.0"]).is_none() {
        return GraphicsCheck::no("Mesa's OpenGL library (libEGL_mesa) isn't installed.");
    }
    let dri: Vec<PathBuf> = dirs.iter().map(|d| d.join("dri")).collect();
    if !no_device.is_empty() {
        if find_lib(&dri, &["swrast_dri.so", "kms_swrast_dri.so"]).is_some() {
            return GraphicsCheck::no(software_only("llvmpipe", no_device));
        }
        return GraphicsCheck::no(no_device);
    }
    let names = mesa_gl(vendor);
    if !names.is_empty() {
        return match find_lib(&dri, names) {
            None => GraphicsCheck::no(format!("Mesa has no OpenGL driver for this chip ({}).", names.join(", "))),
            Some(p) => GraphicsCheck::yes(format!(
                "Mesa {}",
                p.file_name().and_then(|n| n.to_str()).unwrap_or_default().trim_end_matches("_dri.so")
            )),
        };
    }
    // A chip of another make: Mesa draws on it only with a driver for a chip. llvmpipe and softpipe (swrast) are the
    // processor's, never a yes.
    for d in &dri {
        for n in file_names(d) {
            if n.ends_with("_dri.so") && !SOFTWARE_DRI.contains(&n.as_str()) {
                return GraphicsCheck::yes(format!("Mesa {}", n.trim_end_matches("_dri.so")));
            }
        }
    }
    GraphicsCheck::no(software_only("llvmpipe", "Mesa has no OpenGL driver for this graphics chip."))
}

/// Whether Vulkan works for this vendor's chip.
pub fn vulkan_check(dirs: &[PathBuf], icd_dirs: &[PathBuf], vendor: &str, no_device: &str) -> GraphicsCheck {
    if find_lib(dirs, &["libvulkan.so.1"]).is_none() {
        return GraphicsCheck::no("The Vulkan loader (libvulkan) isn't installed.");
    }
    let icd = |prefixes: &[&str]| -> Option<String> {
        icd_dirs
            .iter()
            .flat_map(|d| file_names(d))
            .find(|n| n.ends_with(".json") && prefixes.iter().any(|p| n.starts_with(p)))
            .map(|n| n.trim_end_matches(".json").to_string())
    };
    if !no_device.is_empty() {
        if icd(&["lvp_icd"]).is_some() {
            return GraphicsCheck::no(software_only("lavapipe", no_device));
        }
        return GraphicsCheck::no(no_device);
    }
    if vendor == "nvidia" {
        if icd(&["nvidia_icd", "nvidia_layers"]).is_none() {
            return GraphicsCheck::no(
                "NVIDIA's Vulkan driver isn't here. In Docker, the NVIDIA Container Toolkit adds it when NVIDIA_DRIVER_CAPABILITIES includes graphics.",
            );
        }
        return GraphicsCheck::yes("NVIDIA");
    }
    let names = mesa_vulkan(vendor);
    if !names.is_empty() {
        return match icd(names) {
            None => GraphicsCheck::no("Mesa's Vulkan driver for this chip isn't installed."),
            Some(n) => GraphicsCheck::yes(format!("Mesa {}", n.trim_end_matches("_icd"))),
        };
    }
    // A chip of another make: any driver for a chip, never lavapipe (lvp), which is the processor's.
    for d in icd_dirs {
        for n in file_names(d) {
            if n.ends_with(".json") && !n.starts_with("lvp_icd") {
                return GraphicsCheck::yes(n.trim_end_matches(".json"));
            }
        }
    }
    if icd(&["lvp_icd"]).is_some() {
        return GraphicsCheck::no(software_only("lavapipe", "No Vulkan driver for this graphics chip is installed."));
    }
    GraphicsCheck::no("No Vulkan driver is installed.")
}

/// Puts together what the hardware test found and which graphics drivers are installed. `done` says the tests have
/// finished; `unix_gpu` says the devices are files in `/dev`.
pub fn graphics_status(probe: &Probe, done: bool, unix_gpu: bool) -> Graphics {
    let mut g = Graphics { devices: probe.gpus.clone(), container: probe.container, ..Graphics::default() };
    let usable = g.devices.iter().find(|d| d.usable).cloned();
    let no_device = if usable.is_some() {
        String::new()
    } else if let Some(d) = g.devices.first() {
        format!("{} {}", d.problem, d.fix).trim().to_string()
    } else if unix_gpu {
        devices::why_no_render(&[], "", "", g.container)
    } else {
        "No graphics device was found.".to_string()
    };

    // Video encoding: what the encoder tests said, for every make (0.9.5). A Mac has no device to list, so
    // VideoToolbox's own test is the only sign of its chip.
    let mut why = Vec::new();
    let mut ok: Option<&HwStatus> = None;
    for h in &probe.status {
        if h.working {
            ok = Some(h);
            break;
        }
        if !h.reason.is_empty() {
            why.push(format!("{}: {}", h.encoder.label, h.reason));
        }
    }
    g.vaapi = match ok {
        Some(h) => GraphicsCheck::yes(h.encoder.label),
        None if !done => GraphicsCheck::no("Still being tested."),
        None if !no_device.is_empty() => GraphicsCheck::no(no_device.clone()),
        None if !why.is_empty() => GraphicsCheck::no(why[0].clone()),
        None => GraphicsCheck::no("No hardware encoder works here."),
    };

    if !cfg!(target_os = "linux") {
        // Windows and macOS have their own graphics libraries with the system; games check them.
        g.egl = GraphicsCheck::yes("The system's own");
        g.vulkan = GraphicsCheck::yes("The system's own");
        return g;
    }
    let vendor = usable.map(|d| d.vendor).unwrap_or_default();
    let dirs = lib_dirs(&std::env::var("LD_LIBRARY_PATH").unwrap_or_default());
    let icd: Vec<PathBuf> = VULKAN_ICD_DIRS.iter().map(PathBuf::from).collect();
    g.egl = egl_check(&dirs, &vendor, &no_device);
    g.vulkan = vulkan_check(&dirs, &icd, &vendor, &no_device);
    g
}

impl Graphics {
    /// The status in one line, for the log and the hardware report.
    pub fn line(&self) -> String {
        let word = |c: &GraphicsCheck| if c.ok { format!("yes ({})", c.detail) } else { format!("no: {}", c.detail) };
        let mut dev = "none".to_string();
        if let Some(d) = self.devices.iter().find(|d| d.usable) {
            dev = format!("{} ({})", d.path, format!("{} {}", d.vendor, d.driver).trim());
        } else if let Some(d) = self.devices.first() {
            dev = format!("{}, which can't be opened", d.path);
        }
        format!(
            "device {dev}; video encoding {}; OpenGL (EGL) {}; Vulkan {}",
            word(&self.vaapi),
            word(&self.egl),
            word(&self.vulkan)
        )
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::hw::encoders::hw_encoder;

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"").unwrap();
    }

    /// Port of TestGraphicsChecks: what games can draw with, from the libraries and drivers that are installed.
    #[test]
    fn what_games_can_draw_with() {
        let (lib, icd) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (dirs, icds) = (vec![lib.path().to_path_buf()], vec![icd.path().to_path_buf()]);
        let c = egl_check(&dirs, "intel", "");
        assert!(!c.ok && c.detail.contains("libEGL"), "{c:?}");
        let c = vulkan_check(&dirs, &icds, "intel", "");
        assert!(!c.ok && c.detail.contains("libvulkan"), "{c:?}");

        for f in ["libEGL.so.1", "libEGL_mesa.so.0", "libvulkan.so.1"] {
            touch(&lib.path().join(f));
        }
        let c = egl_check(&dirs, "intel", "");
        assert!(!c.ok && c.detail.contains("iris_dri.so"), "no driver for the chip: {c:?}");
        for f in ["dri/iris_dri.so", "dri/swrast_dri.so"] {
            touch(&lib.path().join(f));
        }
        for f in ["intel_icd.x86_64.json", "lvp_icd.x86_64.json"] {
            touch(&icd.path().join(f));
        }
        assert_eq!(egl_check(&dirs, "intel", ""), GraphicsCheck::yes("Mesa iris"));
        let c = vulkan_check(&dirs, &icds, "intel", "");
        assert!(c.ok && c.detail.starts_with("Mesa intel"), "{c:?}");

        let why = "No graphics device was passed to the container.";
        let c = egl_check(&dirs, "", why);
        assert!(!c.ok && c.detail.contains("llvmpipe") && c.detail.contains(why), "no chip, OpenGL: {c:?}");
        let c = vulkan_check(&dirs, &icds, "", why);
        assert!(!c.ok && c.detail.contains("lavapipe"), "no chip, Vulkan: {c:?}");
        // A chip of another make: Mesa's software drivers are never a yes.
        let c = egl_check(&dirs, "other", "");
        assert!(c.ok && c.detail == "Mesa iris", "any real driver counts: {c:?}");
        std::fs::remove_file(lib.path().join("dri/iris_dri.so")).unwrap();
        let c = egl_check(&dirs, "other", "");
        assert!(!c.ok && c.detail.contains("llvmpipe"), "swrast alone is the processor's: {c:?}");
        std::fs::remove_file(icd.path().join("intel_icd.x86_64.json")).unwrap();
        let c = vulkan_check(&dirs, &icds, "other", "");
        assert!(!c.ok && c.detail.contains("lavapipe"), "lavapipe alone is the processor's: {c:?}");
    }

    #[test]
    fn nvidia_needs_its_own_libraries() {
        let (lib, icd) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (dirs, icds) = (vec![lib.path().to_path_buf()], vec![icd.path().to_path_buf()]);
        touch(&lib.path().join("libEGL.so.1"));
        touch(&lib.path().join("libvulkan.so.1"));
        assert!(egl_check(&dirs, "nvidia", "").detail.contains("Container Toolkit"));
        assert!(vulkan_check(&dirs, &icds, "nvidia", "").detail.contains("Container Toolkit"));
        touch(&lib.path().join("libEGL_nvidia.so.0"));
        touch(&icd.path().join("nvidia_icd.json"));
        assert_eq!(egl_check(&dirs, "nvidia", ""), GraphicsCheck::yes("NVIDIA"));
        assert_eq!(vulkan_check(&dirs, &icds, "nvidia", ""), GraphicsCheck::yes("NVIDIA"));
    }

    #[test]
    fn the_one_line_says_what_is_ready() {
        let dev = GpuDevice {
            path: "/dev/dri/renderD128".into(),
            vendor: "intel".into(),
            driver: "i915".into(),
            usable: true,
            group: 105,
            ..GpuDevice::default()
        };
        let mut working = HwStatus::new(*hw_encoder("h264_qsv").unwrap(), true);
        working.working = true;
        let probe = Probe { gpus: vec![dev], status: vec![working], ..Probe::default() };
        let g = graphics_status(&probe, true, true);
        assert_eq!(g.vaapi, GraphicsCheck::yes("Intel Quick Sync"));
        assert!(
            g.line().starts_with(
                "device /dev/dri/renderD128 (intel i915); video encoding yes (Intel Quick Sync); OpenGL (EGL) "
            ),
            "{}",
            g.line()
        );

        let none = graphics_status(&Probe::default(), false, true);
        assert_eq!(none.vaapi.detail, "Still being tested.");
        let none = graphics_status(&Probe::default(), true, true);
        assert!(none.vaapi.detail.contains("No graphics device"), "{}", none.vaapi.detail);
        assert!(none.line().starts_with("device none; video encoding no: "));
        let mut failing = HwStatus::new(*hw_encoder("h264_nvenc").unwrap(), true);
        failing.reason = "No NVIDIA device is in the container.".into();
        let g = graphics_status(
            &Probe {
                status: vec![failing],
                gpus: vec![GpuDevice { usable: true, ..GpuDevice::at("/dev/dri/renderD128") }],
                ..Probe::default()
            },
            true,
            true,
        );
        assert_eq!(g.vaapi.detail, "NVIDIA NVENC: No NVIDIA device is in the container.");
    }

    /// Port of 0.9.5's TestVideoToolboxIsVideoEncodingOnTheChip: a Mac lists no graphics device, so VideoToolbox
    /// passing its test encode is what says video encoding is on the chip.
    #[test]
    fn video_toolbox_is_video_encoding_on_the_chip() {
        let mut working = HwStatus::new(*hw_encoder("h264_videotoolbox").unwrap(), true);
        working.working = true;
        let g = graphics_status(&Probe { status: vec![working], ..Probe::default() }, true, false);
        assert!(g.vaapi.ok, "{:?}", g.vaapi);
        assert_eq!(g.vaapi.detail, "Apple VideoToolbox");
    }

    #[test]
    fn libraries_are_looked_for_where_the_loader_would() {
        let dirs = lib_dirs("/usr/lib/wsl/lib::/opt/x");
        assert_eq!(dirs[0], PathBuf::from("/usr/lib/wsl/lib"));
        assert_eq!(dirs[1], PathBuf::from("/opt/x"));
        assert!(dirs.contains(&PathBuf::from("/usr/lib")) && dirs.last() == Some(&PathBuf::from("/usr/local/lib")));
    }
}
