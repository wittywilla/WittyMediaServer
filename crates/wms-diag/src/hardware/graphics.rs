// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the graphics chip is used for: video encoding, OpenGL (EGL) and Vulkan for games.
//!
//! EGL and Vulkan are only looked up, not run: a game's own check runs them when it starts one.

use std::path::{Path, PathBuf};

use serde::Serialize;

use super::devices::{GpuDevice, why_no_render};
use super::encoders::HwStatus;

/// One use of the chip: ready or not, and in words which driver or why not.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct GraphicsCheck {
    /// Ready.
    pub ok: bool,
    /// Which driver, or why not.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

/// The three uses of the chip.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Graphics {
    /// Video encoding on the chip (VA-API, Quick Sync or another).
    pub vaapi: GraphicsCheck,
    /// OpenGL for games, through EGL.
    pub egl: GraphicsCheck,
    /// Vulkan for games.
    pub vulkan: GraphicsCheck,
}

impl Graphics {
    /// One line saying which uses are ready.
    pub fn line(&self) -> String {
        let word = |c: &GraphicsCheck| if c.ok { format!("yes ({})", c.detail) } else { "no".to_string() };
        format!("video encoding {}, OpenGL {}, Vulkan {}", word(&self.vaapi), word(&self.egl), word(&self.vulkan))
    }
}

fn find_lib(dirs: &[PathBuf], names: &[&str]) -> Option<PathBuf> {
    dirs.iter().flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.exists())
}

/// The folders shared libraries are looked for in, with `LD_LIBRARY_PATH` first (WSL's `/usr/lib/wsl/lib`).
pub fn lib_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("LD_LIBRARY_PATH")
        .map(|v| std::env::split_paths(&v).filter(|p| !p.as_os_str().is_empty()).collect())
        .unwrap_or_default();
    let triplet = match std::env::consts::ARCH {
        "x86_64" => Some("x86_64-linux-gnu"),
        "aarch64" => Some("aarch64-linux-gnu"),
        "arm" => Some("arm-linux-gnueabihf"),
        "x86" => Some("i386-linux-gnu"),
        _ => None,
    };
    if let Some(t) = triplet {
        dirs.push(format!("/usr/lib/{t}").into());
        dirs.push(format!("/lib/{t}").into());
    }
    dirs.extend(["/usr/lib64", "/usr/lib", "/lib64", "/lib", "/usr/local/lib"].map(PathBuf::from));
    dirs
}

/// Where Vulkan drivers list themselves.
pub fn vulkan_icd_dirs() -> Vec<PathBuf> {
    ["/usr/share/vulkan/icd.d", "/etc/vulkan/icd.d", "/usr/local/share/vulkan/icd.d"].map(PathBuf::from).to_vec()
}

fn software_only(driver: &str, why: &str) -> String {
    format!("Software (no graphics chip): only {driver}, on the processor. {why}")
}

fn bad(detail: impl Into<String>) -> GraphicsCheck {
    GraphicsCheck { ok: false, detail: detail.into() }
}

fn good(detail: impl Into<String>) -> GraphicsCheck {
    GraphicsCheck { ok: true, detail: detail.into() }
}

const SOFTWARE_DRI: [&str; 3] = ["swrast_dri.so", "kms_swrast_dri.so", "libdril_dri.so"];

/// OpenGL through EGL: is the library there, and a driver for the chip.
pub fn egl_check(dirs: &[PathBuf], vendor: &str, no_device: &str) -> GraphicsCheck {
    if find_lib(dirs, &["libEGL.so.1"]).is_none() {
        return bad(
            "No OpenGL library (libEGL) is installed. In Docker, pull a newer image: 0.8.5-alpha and later have it.",
        );
    }
    if vendor == "nvidia" {
        return if find_lib(dirs, &["libEGL_nvidia.so.0"]).is_none() {
            bad(
                "NVIDIA's OpenGL library isn't here. In Docker, the NVIDIA Container Toolkit adds it when NVIDIA_DRIVER_CAPABILITIES includes graphics.",
            )
        } else {
            good("NVIDIA")
        };
    }
    if find_lib(dirs, &["libEGL_mesa.so.0"]).is_none() {
        return bad("Mesa's OpenGL library (libEGL_mesa) isn't installed.");
    }
    let dri: Vec<PathBuf> = dirs.iter().map(|d| d.join("dri")).collect();
    if !no_device.is_empty() {
        return if find_lib(&dri, &["swrast_dri.so", "kms_swrast_dri.so"]).is_some() {
            bad(software_only("llvmpipe", no_device))
        } else {
            bad(no_device)
        };
    }
    let names: &[&str] = match vendor {
        "intel" => &["iris_dri.so", "crocus_dri.so", "i915_dri.so"],
        "amd" => &["radeonsi_dri.so", "r600_dri.so"],
        _ => &[],
    };
    if !names.is_empty() {
        return match find_lib(&dri, names) {
            None => bad(format!("Mesa has no OpenGL driver for this chip ({}).", names.join(", "))),
            Some(p) => good(format!("Mesa {}", file_name(&p).trim_end_matches("_dri.so"))),
        };
    }
    for d in &dri {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.ends_with("_dri.so") && !SOFTWARE_DRI.contains(&n.as_str()) {
                return good(format!("Mesa {}", n.trim_end_matches("_dri.so")));
            }
        }
    }
    bad(software_only("llvmpipe", "Mesa has no OpenGL driver for this graphics chip."))
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Vulkan: is the loader there, and a driver for the chip.
pub fn vulkan_check(dirs: &[PathBuf], icd_dirs: &[PathBuf], vendor: &str, no_device: &str) -> GraphicsCheck {
    if find_lib(dirs, &["libvulkan.so.1"]).is_none() {
        return bad("The Vulkan loader (libvulkan) isn't installed.");
    }
    let icds: Vec<String> = icd_dirs
        .iter()
        .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".json"))
        .collect();
    let icd = |prefixes: &[&str]| {
        icds.iter()
            .find(|n| prefixes.iter().any(|p| n.starts_with(p)))
            .map(|n| n.trim_end_matches(".json").split('.').next().unwrap_or_default().to_string())
    };
    if !no_device.is_empty() {
        return if icd(&["lvp_icd"]).is_some() { bad(software_only("lavapipe", no_device)) } else { bad(no_device) };
    }
    if vendor == "nvidia" {
        return match icd(&["nvidia_icd", "nvidia_layers"]) {
            None => bad(
                "NVIDIA's Vulkan driver isn't here. In Docker, the NVIDIA Container Toolkit adds it when NVIDIA_DRIVER_CAPABILITIES includes graphics.",
            ),
            Some(_) => good("NVIDIA"),
        };
    }
    let mesa: &[&str] = match vendor {
        "intel" => &["intel_icd", "intel_hasvk_icd"],
        "amd" => &["radeon_icd"],
        _ => &[],
    };
    if !mesa.is_empty() {
        return match icd(mesa) {
            None => bad("Mesa's Vulkan driver for this chip isn't installed."),
            Some(n) => good(format!("Mesa {}", n.trim_end_matches("_icd"))),
        };
    }
    if let Some(n) = icds.iter().find(|n| !n.starts_with("lvp_icd")) {
        return good(n.trim_end_matches(".json"));
    }
    if icd(&["lvp_icd"]).is_some() {
        return bad(software_only("lavapipe", "No Vulkan driver for this graphics chip is installed."));
    }
    bad("No Vulkan driver is installed.")
}

/// Puts together what the encoder tests found and which graphics drivers are installed.
pub fn graphics_status(
    gpus: &[GpuDevice],
    encoders: &[HwStatus],
    container: bool,
    unix_gpu: bool,
    linux: bool,
) -> Graphics {
    let usable = gpus.iter().find(|d| d.usable);
    let no_device = if usable.is_none() && !gpus.is_empty() {
        format!("{} {}", gpus[0].problem, gpus[0].fix).trim().to_string()
    } else if usable.is_none() && unix_gpu {
        why_no_render(&[], "", "", container)
    } else if usable.is_none() {
        "No graphics device was found.".to_string()
    } else {
        String::new()
    };
    let mut g = Graphics::default();
    let mut why = Vec::new();
    for h in encoders.iter().filter(|h| ["vaapi", "intel", "amd", "nvidia", "apple"].contains(&h.vendor.as_str())) {
        if h.working {
            g.vaapi = good(h.label.clone());
            break;
        }
        if !h.reason.is_empty() {
            why.push(format!("{}: {}", h.label, h.reason));
        }
    }
    if !g.vaapi.ok {
        g.vaapi.detail = if !no_device.is_empty() {
            no_device.clone()
        } else if let Some(w) = why.first() {
            w.clone()
        } else {
            "No hardware encoder works here.".into()
        };
    }
    if !linux {
        // Windows and macOS have their own graphics libraries with the system; games check them.
        g.egl = good("The system's own");
        g.vulkan = good("The system's own");
        return g;
    }
    let vendor = usable.map_or("", |u| u.vendor.as_str());
    g.egl = egl_check(&lib_dirs(), vendor, &no_device);
    g.vulkan = vulkan_check(&lib_dirs(), &vulkan_icd_dirs(), vendor, &no_device);
    g
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::unwrap_in_result)]
mod tests {
    use super::*;

    fn touch(p: &Path) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "").unwrap();
    }

    #[test]
    fn opengl_needs_its_library_and_a_driver_for_the_chip() {
        let d = tempfile::tempdir().unwrap();
        let dirs = vec![d.path().to_path_buf()];
        assert!(!egl_check(&dirs, "intel", "").ok);
        touch(&d.path().join("libEGL.so.1"));
        assert!(egl_check(&dirs, "intel", "").detail.contains("libEGL_mesa"));
        touch(&d.path().join("libEGL_mesa.so.0"));
        assert!(egl_check(&dirs, "intel", "").detail.contains("no OpenGL driver for this chip"));
        touch(&d.path().join("dri/iris_dri.so"));
        assert_eq!(egl_check(&dirs, "intel", ""), good("Mesa iris"));
        // No device, only software: said as such.
        let none = egl_check(&dirs, "", "No graphics device was passed.");
        assert!(!none.ok && none.detail == "No graphics device was passed.");
        touch(&d.path().join("dri/swrast_dri.so"));
        assert!(egl_check(&dirs, "", "No device.").detail.starts_with("Software (no graphics chip): only llvmpipe"));
        assert!(!egl_check(&dirs, "nvidia", "").ok);
    }

    #[test]
    fn vulkan_needs_its_loader_and_a_driver() {
        let d = tempfile::tempdir().unwrap();
        let (libs, icd) = (vec![d.path().join("lib")], vec![d.path().join("icd")]);
        assert!(!vulkan_check(&libs, &icd, "amd", "").ok);
        touch(&libs[0].join("libvulkan.so.1"));
        assert_eq!(vulkan_check(&libs, &icd, "", "").detail, "No Vulkan driver is installed.");
        touch(&icd[0].join("lvp_icd.x86_64.json"));
        assert!(vulkan_check(&libs, &icd, "", "").detail.contains("lavapipe"));
        touch(&icd[0].join("radeon_icd.x86_64.json"));
        assert_eq!(vulkan_check(&libs, &icd, "amd", ""), good("Mesa radeon"));
        assert!(!vulkan_check(&libs, &icd, "intel", "").ok);
        assert!(!vulkan_check(&libs, &icd, "nvidia", "").ok);
    }

    #[test]
    fn video_encoding_says_what_works_or_why_not() {
        let mut working = HwStatus::new(&super::super::encoders::HW_ENCODERS[4], true);
        working.working = true;
        let g = graphics_status(
            &[GpuDevice { path: "/dev/dri/renderD128".into(), usable: true, group: -1, ..GpuDevice::default() }],
            &[working],
            false,
            true,
            false,
        );
        assert_eq!(g.vaapi, good("VAAPI (Linux: Intel/AMD)"));
        assert!(g.egl.ok && g.vulkan.ok, "elsewhere the system's own libraries");
        let g = graphics_status(&[], &[], true, true, false);
        assert!(g.vaapi.detail.contains("passed to the container"));
        assert!(g.line().contains("video encoding no"));
    }
}
