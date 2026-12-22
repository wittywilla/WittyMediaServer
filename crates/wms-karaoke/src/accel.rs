// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What Demucs runs on: a graphics card when there's one it can use, else the processor. Fastest
//! first: CUDA (NVIDIA, Windows and Linux), ROCm (AMD, Linux) and Metal (Apple silicon) through
//! PyTorch; DirectML (Intel and AMD cards on Windows) through ONNX Runtime; then the processor.

use std::path::Path;

/// One thing Demucs can run on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Accel {
    /// The processor.
    Cpu,
    /// NVIDIA graphics.
    Cuda,
    /// AMD graphics, on Linux.
    Rocm,
    /// Apple graphics.
    Mps,
    /// DirectX 12 graphics, on Windows.
    Dml,
}

impl Accel {
    /// The word it is stored and chosen by.
    pub fn id(self) -> &'static str {
        match self {
            Accel::Cpu => "cpu",
            Accel::Cuda => "cuda",
            Accel::Rocm => "rocm",
            Accel::Mps => "mps",
            Accel::Dml => "dml",
        }
    }

    /// The accelerator a word names.
    pub fn parse(s: &str) -> Option<Accel> {
        [Accel::Cpu, Accel::Cuda, Accel::Rocm, Accel::Mps, Accel::Dml].into_iter().find(|a| a.id() == s)
    }

    /// Said for people.
    pub fn name(self) -> &'static str {
        match self {
            Accel::Cpu => "the processor",
            Accel::Cuda => "NVIDIA graphics (CUDA)",
            Accel::Rocm => "AMD graphics (ROCm)",
            Accel::Mps => "Apple graphics (Metal)",
            Accel::Dml => "DirectX 12 graphics (DirectML)",
        }
    }

    /// What Demucs's `-d` is told. ROCm builds of PyTorch answer to "cuda"; for DirectML, PyTorch
    /// only does the spectrogram steps, on the processor.
    pub fn device(self) -> &'static str {
        match self {
            Accel::Cpu | Accel::Dml => "cpu",
            Accel::Cuda | Accel::Rocm => "cuda",
            Accel::Mps => "mps",
        }
    }

    /// Roughly how much an install with this build downloads, in megabytes.
    pub fn download_mb(self) -> u32 {
        match self {
            Accel::Cpu => 500,
            Accel::Mps => 300,
            Accel::Dml => 550,
            Accel::Cuda => 3200,
            Accel::Rocm => 4200,
        }
    }
}

/// What a machine has, as far as choosing an accelerator goes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Machine {
    /// "linux", "macos", "windows" or another, as Rust names them.
    pub os: &'static str,
    /// "x86_64", "aarch64" or another.
    pub arch: &'static str,
    /// An NVIDIA driver is installed.
    pub nvidia: bool,
    /// AMD's ROCm is installed.
    pub rocm: bool,
    /// Another card (Intel or AMD) on Windows, which only DirectML reaches.
    pub other_gpu: bool,
}

impl Machine {
    /// This machine. Looks at files only; nothing is started.
    pub fn here() -> Machine {
        let mut m = Machine { os: std::env::consts::OS, arch: std::env::consts::ARCH, ..Machine::default() };
        let windows = std::env::var_os("SystemRoot").map(|r| Path::new(&r).join("System32"));
        m.nvidia = on_path(if cfg!(windows) { "nvidia-smi.exe" } else { "nvidia-smi" })
            || Path::new("/proc/driver/nvidia/version").exists()
            || windows.as_ref().is_some_and(|w| w.join("nvidia-smi.exe").is_file());
        m.rocm = m.os == "linux" && Path::new("/opt/rocm").exists() && Path::new("/dev/kfd").exists();
        if let Some(w) = windows.filter(|_| !m.nvidia) {
            // Intel and AMD cards are reached through DirectML. Their drivers are how they're found; a
            // small test run at install decides whether one is really used.
            let drivers = w.join("DriverStore").join("FileRepository");
            m.other_gpu = std::fs::read_dir(drivers).is_ok_and(|rd| {
                rd.filter_map(|e| e.ok()).take(5000).any(|e| {
                    e.file_name().to_string_lossy().starts_with("iigd") || e.path().join("amdxx64.dll").is_file()
                })
            });
        }
        m
    }

    /// What can be chosen here, fastest first. The processor is always the last.
    pub fn usable(&self) -> Vec<Accel> {
        let mut out = Vec::new();
        let x64 = self.arch == "x86_64";
        if self.os == "macos" && self.arch == "aarch64" {
            out.push(Accel::Mps);
        }
        if x64 && self.nvidia && matches!(self.os, "linux" | "windows") {
            out.push(Accel::Cuda);
        }
        if x64 && self.rocm && self.os == "linux" {
            out.push(Accel::Rocm);
        }
        if x64 && (self.other_gpu || self.nvidia) && self.os == "windows" {
            out.push(Accel::Dml);
        }
        out.push(Accel::Cpu);
        out
    }

    /// The one an install uses unless told otherwise.
    pub fn best(&self) -> Accel {
        self.usable().first().copied().unwrap_or(Accel::Cpu)
    }

    /// Why no card is used, when none is.
    pub fn why_processor(&self) -> Option<&'static str> {
        (self.best() == Accel::Cpu).then_some(if self.os == "macos" {
            "Intel Macs have no graphics PyTorch can use, so it uses the processor."
        } else {
            "No graphics card Demucs can use was found, so it uses the processor."
        })
    }
}

fn on_path(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(os: &'static str, arch: &'static str, nvidia: bool, rocm: bool, other_gpu: bool) -> Machine {
        Machine { os, arch, nvidia, rocm, other_gpu }
    }

    #[test]
    fn what_each_machine_can_use() {
        use Accel::*;
        assert_eq!(m("macos", "aarch64", false, false, false).usable(), [Mps, Cpu]);
        assert_eq!(m("macos", "x86_64", false, false, false).usable(), [Cpu]);
        assert_eq!(m("linux", "x86_64", true, true, false).usable(), [Cuda, Rocm, Cpu]);
        assert_eq!(m("linux", "aarch64", true, false, false).usable(), [Cpu]);
        assert_eq!(m("windows", "x86_64", true, false, false).usable(), [Cuda, Dml, Cpu]);
        assert_eq!(m("windows", "x86_64", false, false, true).usable(), [Dml, Cpu]);
        assert!(m("linux", "x86_64", false, false, false).why_processor().is_some());
        assert!(m("linux", "x86_64", true, false, false).why_processor().is_none());
        assert!([Cpu, Cuda, Rocm, Mps, Dml].iter().all(|a| Accel::parse(a.id()) == Some(*a)));
    }
}
