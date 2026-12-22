// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Everything the install downloads, pinned: uv, Python, the Python packages and Demucs's model,
//! each with its SHA-256. The packages are in `locks/`, every file of every one with its hash, made by
//! `uv pip compile --generate-hashes`; changing a version means making those again. uv's hashes are
//! from the `.sha256` files beside its archives, Python's from that release's `SHA256SUMS`, and the
//! model's from the file as Demucs's makers publish it (its name starts with the same eight digits).

use crate::accel::Accel;

/// One file to download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    /// Its file name.
    pub name: String,
    /// Where it is.
    pub url: String,
    /// What its bytes must hash to, in hex.
    pub sha256: String,
}

/// The installer used.
pub const UV_VERSION: &str = "0.13.5";
/// The Python Demucs and PyTorch run on.
pub const PYTHON_VERSION: &str = "3.11.17";
/// The python-build-standalone release that Python is from.
pub const PYTHON_RELEASE: &str = "20261021";
/// Demucs.
pub const DEMUCS_VERSION: &str = "4.0.1";
/// The Demucs model used. Demucs, its weights included, is released under the MIT licence.
pub const MODEL: &str = "htdemucs";

/// What is needed to build the few packages that come as source.
pub const BUILD_LOCK: &str = include_str!("../locks/build.txt");

/// uv for a system ("linux", "x86_64").
pub fn uv(os: &str, arch: &str) -> Option<Pin> {
    let (name, sha256) = match (os, arch) {
        ("windows", "x86_64") => (
            "uv-x86_64-pc-windows-msvc.zip",
            "a38b8d1902b7cfbc76b423ba1bb456f623f42064cdc72628b6075b89afd1019a",
        ),
        ("linux", "x86_64") => (
            "uv-x86_64-unknown-linux-gnu.tar.gz",
            "f68d291c75783122dad58ab77def0e13f3233f358731db5d6d7e8715603b928f",
        ),
        ("linux", "aarch64") => (
            "uv-aarch64-unknown-linux-gnu.tar.gz",
            "4bb69cf95ed13f23713bb7bc09f241896ea0c75b7c557e615a20604b82f9c403",
        ),
        ("macos", "x86_64") => (
            "uv-x86_64-apple-darwin.tar.gz",
            "b0f52b0e3945b4107d89024ea38e625683011fbfc05a0d98f9fa2d6dcee28c66",
        ),
        ("macos", "aarch64") => (
            "uv-aarch64-apple-darwin.tar.gz",
            "743f85035a1996ecb350659e01cd9faea9709829be09b1b4b03c73eaf3c9cd73",
        ),
        _ => return None,
    };
    Some(Pin {
        name: name.into(),
        url: format!("https://github.com/astral-sh/uv/releases/download/{UV_VERSION}/{name}"),
        sha256: sha256.into(),
    })
}

/// Python for a system.
pub fn python(os: &str, arch: &str) -> Option<Pin> {
    let (target, sha256) = match (os, arch) {
        ("windows", "x86_64") => {
            ("x86_64-pc-windows-msvc", "7222d3245519b9f2e786b085af65a3fac06dffa1ddfbe27821ad9b75f2d98c62")
        }
        ("linux", "x86_64") => {
            ("x86_64-unknown-linux-gnu", "224ca8be2d28841e7a382a27c51e74f4ed0aabe249a79294684e782363165948")
        }
        ("linux", "aarch64") => {
            ("aarch64-unknown-linux-gnu", "a2364356a17f63de74120a55d5af1f8ae56b8e700c9d43f478ba90e2f543f3a6")
        }
        ("macos", "x86_64") => {
            ("x86_64-apple-darwin", "2a9df73aa8f6ff595f912dfb642c7933f604f5c6e24234fd524cb77b2629b9fc")
        }
        ("macos", "aarch64") => {
            ("aarch64-apple-darwin", "1d1335d9d526bc37061af3fe72b0edd88056d7e7d9488eb631946b10b4ab97bb")
        }
        _ => return None,
    };
    let name = format!("cpython-{PYTHON_VERSION}+{PYTHON_RELEASE}-{target}-install_only_stripped.tar.gz");
    Some(Pin {
        url: format!(
            "https://github.com/astral-sh/python-build-standalone/releases/download/{PYTHON_RELEASE}/{}",
            name.replace('+', "%2B")
        ),
        name,
        sha256: sha256.into(),
    })
}

/// The model's weights.
pub fn model() -> Pin {
    Pin {
        name: "955717e8-8726e21a.th".into(),
        url: "https://dl.fbaipublicfiles.com/demucs/hybrid_transformer/955717e8-8726e21a.th".into(),
        sha256: "8726e21a993978c7ba086d3872e7608d7d5bfca646ca4aca459ffda844faa8b4".into(),
    }
}

/// The package index holding PyTorch's build for an accelerator.
pub fn torch_index(accel: Accel) -> &'static str {
    match accel {
        Accel::Cuda => "https://download.pytorch.org/whl/cu121",
        Accel::Rocm => "https://download.pytorch.org/whl/rocm6.2",
        _ => "https://download.pytorch.org/whl/cpu",
    }
}

/// The packages, each file with its hash, for this system and an accelerator. None where no build is made.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub fn lock(accel: Accel) -> Option<&'static str> {
    match accel {
        Accel::Cpu => Some(include_str!("../locks/linux-x64-cpu.txt")),
        Accel::Cuda => Some(include_str!("../locks/linux-x64-cuda.txt")),
        Accel::Rocm => Some(include_str!("../locks/linux-x64-rocm.txt")),
        _ => None,
    }
}

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
pub fn lock(accel: Accel) -> Option<&'static str> {
    match accel {
        Accel::Cpu => Some(include_str!("../locks/linux-arm64-cpu.txt")),
        _ => None,
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub fn lock(accel: Accel) -> Option<&'static str> {
    match accel {
        Accel::Cpu | Accel::Mps => Some(include_str!("../locks/macos-arm64.txt")),
        _ => None,
    }
}

#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
pub fn lock(accel: Accel) -> Option<&'static str> {
    match accel {
        Accel::Cpu => Some(include_str!("../locks/macos-x64.txt")),
        _ => None,
    }
}

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
pub fn lock(accel: Accel) -> Option<&'static str> {
    match accel {
        Accel::Cpu => Some(include_str!("../locks/windows-x64-cpu.txt")),
        Accel::Cuda => Some(include_str!("../locks/windows-x64-cuda.txt")),
        Accel::Dml => Some(include_str!("../locks/windows-x64-dml.txt")),
        _ => None,
    }
}

/// The packages, each file with its hash, for this system and an accelerator. None where no build is made.
#[cfg(not(any(all(target_os = "linux", target_arch = "x86_64"), all(target_os = "linux", target_arch = "aarch64"), all(target_os = "macos", target_arch = "aarch64"), all(target_os = "macos", target_arch = "x86_64"), all(target_os = "windows", target_arch = "x86_64"))))]
pub fn lock(_accel: Accel) -> Option<&'static str> {
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn hex64(s: &str) -> bool {
        s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
    }

    #[test]
    fn every_download_is_pinned() {
        for os in ["linux", "macos", "windows"] {
            for arch in ["x86_64", "aarch64"] {
                for pin in [uv(os, arch), python(os, arch)].into_iter().flatten().chain([model()]) {
                    assert!(pin.url.starts_with("https://") && hex64(&pin.sha256), "{pin:?}");
                }
            }
        }
        assert!(model().name.ends_with(&format!("-{}.th", &model().sha256[..8])));
    }

    /// Every package in every lock file is at an exact version and lists the hashes it may have.
    #[test]
    fn every_package_is_pinned() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("locks");
        let mut files = 0;
        for f in std::fs::read_dir(dir).unwrap() {
            let path = f.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            files += 1;
            let joined = text.replace("\\\n", " ");
            let lines: Vec<&str> = joined.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')).collect();
            assert!(!lines.is_empty(), "{path:?}");
            for l in lines {
                let spec = l.split_whitespace().next().unwrap();
                assert!(spec.contains("=="), "{path:?}: {spec}");
                let hashes: Vec<&str> = l.split_whitespace().filter_map(|w| w.strip_prefix("--hash=sha256:")).collect();
                assert!(!hashes.is_empty() && hashes.iter().all(|h| hex64(h)), "{path:?}: {spec}");
            }
            if !path.ends_with("build.txt") {
                assert!(joined.contains(&format!("demucs=={DEMUCS_VERSION} ")), "{path:?}");
            }
        }
        assert_eq!(files, 10);
    }
}
