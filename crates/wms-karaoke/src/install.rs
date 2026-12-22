// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Installing Demucs when an administrator asks. Nothing here runs by itself, and nothing goes
//! outside the server's own folder for it:
//!
//! ```text
//! <data>/separator/
//!     uv/             the installer (uv, by Astral)
//!     python/         Python, unpacked by uv from the archive fetched here
//!     venv/           Demucs, PyTorch and what they need
//!     models/         Demucs's model (TORCH_HOME), and for DirectML the same model as ONNX
//!     installed.json  written last: without it the folder is an unfinished install
//! ```
//!
//! Every file downloaded is checked against a SHA-256 kept in [`crate::pins`]: uv, Python and the
//! model by this code, and every Python package by uv from the lock files. Removing it deletes the
//! folder.

use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::accel::Accel;
use crate::command::CommandLine;
use crate::download::{Downloader, fetch_pinned};
use crate::error::{Error, Result};
use crate::find::{Found, Origin};
use crate::pins::{self, Pin};
use crate::run::{self, Env, Run};
use crate::worker::{ONNX_SCRIPT, ONNX_SCRIPT_FILE, WORKER_SCRIPT, WORKER_SCRIPT_FILE, write_script};

/// The file that says an install finished.
const INFO_FILE: &str = "installed.json";
/// The model converted for DirectML, in `models/`.
const ONNX_MODEL_FILE: &str = "htdemucs.onnx";
/// The name of the folder; [`remove`] deletes no other.
pub const DIR_NAME: &str = "separator";

/// What `installed.json` holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Info {
    /// Demucs's version.
    pub version: String,
    /// Its model.
    pub model: String,
    /// uv's version.
    pub uv: String,
    /// Python's version.
    pub python: String,
    /// What it runs on by itself.
    pub accel: Accel,
    /// The model was converted to ONNX and passed a test run through DirectML.
    #[serde(default)]
    pub directml: bool,
    /// When, in seconds since 1970.
    pub installed: u64,
}

impl Info {
    /// What this install can run on, best first: the card it was made for, DirectML when that passed
    /// its test, and the processor.
    pub fn choices(&self) -> Vec<Accel> {
        let mut out = Vec::new();
        if !matches!(self.accel, Accel::Cpu | Accel::Dml) {
            out.push(self.accel);
        }
        if self.directml {
            out.push(Accel::Dml);
        }
        out.push(Accel::Cpu);
        out
    }
}

/// The finished install in `dir`, or None.
pub fn read_info(dir: &Path) -> Option<Info> {
    let file = std::fs::File::open(dir.join(INFO_FILE)).ok()?;
    let mut text = String::new();
    file.take(64 << 10).read_to_string(&mut text).ok()?;
    serde_json::from_str::<Info>(&text).ok().filter(|i| !i.version.is_empty())
}

fn venv_python(dir: &Path) -> PathBuf {
    if cfg!(windows) { dir.join("venv/Scripts/python.exe") } else { dir.join("venv/bin/python") }
}

/// What the installed Demucs needs: where its model is, and no reaching outside its folder.
fn demucs_env(dir: &Path) -> Vec<(OsString, OsString)> {
    vec![
        ("TORCH_HOME".into(), dir.join("models").into()),
        ("PYTHONNOUSERSITE".into(), "1".into()),
        ("PYTHONDONTWRITEBYTECODE".into(), "1".into()),
    ]
}

/// The Demucs installed in `dir`, running on `choice` when the install can (else on what the install
/// chose). None when there is none, or it is unfinished.
pub fn installed(dir: &Path, choice: Option<Accel>) -> Option<Found> {
    let info = read_info(dir)?;
    let python = venv_python(dir);
    if !python.is_file() {
        return None;
    }
    let mut accel = choice.filter(|c| info.choices().contains(c)).unwrap_or(info.accel);
    let onnx = dir.join("models").join(ONNX_MODEL_FILE);
    if accel == Accel::Dml && !onnx.is_file() {
        accel = Accel::Cpu; // the converted model is gone: Demucs itself, on the processor
    }
    let py = python.to_str()?.to_owned();
    let script = dir.join(WORKER_SCRIPT_FILE);
    let model = info.model.clone();
    let mut worker: Vec<OsString> = vec![script.into(), "--model".into(), model.clone().into()];
    let words: Vec<String> = if accel == Accel::Dml {
        worker.extend(["--onnx".into(), onnx.clone().into(), "--provider".into(), "dml".into()]);
        let onnx_script = dir.join(ONNX_SCRIPT_FILE).to_str()?.to_owned();
        let onnx = onnx.to_str()?.to_owned();
        [&py, &onnx_script, "separate", "--onnx", &onnx, "--provider", "dml", "-o", "{output}", "{input}"]
            .map(str::to_owned)
            .to_vec()
    } else {
        worker.extend(["--device".into(), accel.device().into()]);
        [&py, "-m", "demucs", "-n", &model, "-d", accel.device(), "-o", "{output}", "{input}"]
            .map(str::to_owned)
            .to_vec()
    };
    Some(Found {
        name: "Demucs".into(),
        version: Some(info.version),
        origin: Origin::Installed,
        command: CommandLine::from_words(words).ok()?,
        env: demucs_env(dir),
        accel: Some(accel),
        worker: Some(worker),
    })
}

/// Writes the scripts the installed Demucs is run through, if they aren't this version's.
pub fn refresh_scripts(dir: &Path) -> std::io::Result<()> {
    write_script(dir, WORKER_SCRIPT_FILE, WORKER_SCRIPT)?;
    if dir.join("models").join(ONNX_MODEL_FILE).is_file() {
        write_script(dir, ONNX_SCRIPT_FILE, ONNX_SCRIPT)?;
    }
    Ok(())
}

/// Whether Demucs can be installed on a system, and why not. `musl` is the system's C library, not
/// the server's own.
pub fn supported_on(os: &str, arch: &str, musl: bool) -> std::result::Result<(), String> {
    let by_hand = "Install a separator by hand, or use the quick version.";
    let made = pins::uv(os, arch).is_some() && pins::python(os, arch).is_some();
    if !made {
        return Err(match (os, arch) {
            ("freebsd", _) => format!("PyTorch, which Demucs needs, isn't made for FreeBSD. {by_hand}"),
            ("windows", "aarch64") => format!("PyTorch isn't made for Windows on ARM for this. {by_hand}"),
            _ => format!("There's no ready-made build for {arch} on {os}. {by_hand}"),
        });
    }
    if musl {
        return Err(format!("This system's C library (musl, as on Alpine) can't run PyTorch's builds. {by_hand}"));
    }
    Ok(())
}

/// [`supported_on`] for this machine.
pub fn supported() -> std::result::Result<(), String> {
    // A glibc system can have musl installed beside it, so musl's loader alone says nothing.
    let has = |dir: &str, name: &str| {
        std::fs::read_dir(dir)
            .is_ok_and(|rd| rd.filter_map(|e| e.ok()).any(|e| e.file_name().to_string_lossy().starts_with(name)))
    };
    let musl = cfg!(target_os = "linux")
        && has("/lib", "ld-musl-")
        && (Path::new("/etc/alpine-release").exists() || !(has("/lib", "ld-linux") || has("/lib64", "ld-linux")));
    supported_on(std::env::consts::OS, std::env::consts::ARCH, musl)
}

/// Deletes everything an install put in `dir`, which must be a separator folder.
pub fn remove(dir: &Path) -> std::io::Result<()> {
    if dir.file_name().is_none_or(|n| n != DIR_NAME) {
        return Err(std::io::Error::other("not a separator folder"));
    }
    // The marker goes first: a removal that is stopped half way leaves an unfinished install, not a broken one.
    for r in [std::fs::remove_file(dir.join(INFO_FILE)), std::fs::remove_dir_all(dir)] {
        match r {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

/// How much room a folder takes.
pub fn size(dir: &Path) -> u64 {
    let mut total = 0;
    let mut left = vec![dir.to_path_buf()];
    while let Some(d) = left.pop() {
        let Ok(rd) = std::fs::read_dir(d) else { continue };
        for e in rd.filter_map(|e| e.ok()) {
            match e.metadata() {
                Ok(m) if m.is_dir() => left.push(e.path()),
                Ok(m) => total += m.len(),
                Err(_) => {}
            }
        }
    }
    total
}

/// Takes the one file called `name` out of an archive (`.tar.gz` or `.zip`) and writes it, runnable.
fn take_program(archive: &Path, name: &str, to: &Path) -> Result<()> {
    const MOST: u64 = 200 << 20;
    let broken = |e: &dyn std::fmt::Display| Error::Install(format!("the download can't be unpacked: {e}"));
    let write = |from: &mut dyn Read| -> Result<()> {
        let mut file = std::fs::File::create(to)?;
        std::io::copy(&mut from.take(MOST), &mut file)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(0o755))?;
        }
        Ok(())
    };
    let is_it = |p: &Path| p.file_name().is_some_and(|n| n == name);
    if archive.extension().is_some_and(|e| e == "zip") {
        let mut zip = zip::ZipArchive::new(std::fs::File::open(archive)?).map_err(|e| broken(&e))?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| broken(&e))?;
            let path = entry.name().map_err(|e| broken(&e))?.into_owned();
            if !entry.is_dir() && is_it(Path::new(&path)) {
                return write(&mut entry);
            }
        }
    } else {
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(std::fs::File::open(archive)?));
        for entry in tar.entries()? {
            let mut entry = entry?;
            if entry.header().entry_type().is_file() && is_it(&entry.path()?) {
                return write(&mut entry);
            }
        }
    }
    Err(Error::Install(format!("{name} isn't in the download")))
}

/// Where an install is.
pub type OnStep<'a> = dyn Fn(&str, u8) + Send + Sync + 'a;

/// What an install is made with.
pub struct Install<'a> {
    /// The server's separator folder.
    pub dir: &'a Path,
    /// Where downloads come from.
    pub downloader: &'a dyn Downloader,
    /// FFmpeg's folder.
    pub ffmpeg_dir: Option<&'a Path>,
    /// What to build it for.
    pub accel: Accel,
    /// Gets a sentence and how far along, 0 to 100.
    pub step: &'a OnStep<'a>,
}

struct Builder<'a> {
    spec: &'a Install<'a>,
    env: Env,
}

impl Builder<'_> {
    async fn run(&self, phase: &str, percent: u8, program: &Path, args: &[OsString]) -> Result<()> {
        (self.spec.step)(phase, percent);
        self.quietly(phase, program, args, Duration::from_secs(3 * 60 * 60)).await
    }

    async fn quietly(&self, phase: &str, program: &Path, args: &[OsString], timeout: Duration) -> Result<()> {
        tracing::info!(cat = "extras", program = %program.display(), args = ?args, "installing Demucs");
        let job = Run { program, args, env: &self.env, cwd: self.spec.dir, low: true, timeout };
        run::run(job, &mut |_| {}).await.map_err(|e| Error::Install(format!("{phase} failed: {e}")))
    }

    /// Downloads a pinned file, moving the bar from `from` towards `to`.
    async fn fetch(&self, phase: &str, from: u8, to: u8, pin: &Pin, path: &Path) -> Result<()> {
        let step = self.spec.step;
        step(phase, from);
        let progress = move |done: u64, total: Option<u64>| {
            if let Some(total) = total.filter(|t| *t > 0) {
                let part = (done.min(total) * u64::from(to - from) / total) as u8;
                step(phase, from + part);
            }
        };
        fetch_pinned(self.spec.downloader, pin, path, 1 << 30, &progress).await
    }
}

fn args(items: &[&(dyn AsRef<std::ffi::OsStr> + Sync)]) -> Vec<OsString> {
    items.iter().map(|i| i.as_ref().to_owned()).collect()
}

fn file_url(path: &Path) -> String {
    let mut s = path.to_string_lossy().replace('\\', "/");
    if !s.starts_with('/') {
        s.insert(0, '/');
    }
    let s = s.replace('%', "%25").replace(' ', "%20").replace('#', "%23").replace('?', "%3F");
    format!("file://{s}")
}

/// Settings of the server's own environment that must not steer the install elsewhere.
const NOT_INHERITED: [&str; 7] =
    ["PYTHONPATH", "PYTHONHOME", "VIRTUAL_ENV", "UV_INDEX_URL", "UV_EXTRA_INDEX_URL", "UV_PYTHON", "UV_CONFIG_FILE"];

impl Install<'_> {
    /// Puts Demucs in the folder. A failed or dropped install leaves the folder unfinished; this
    /// removes it on failure, and the caller does when it stops the install.
    pub async fn run(&self) -> Result<Info> {
        supported().map_err(Error::Unsupported)?;
        if read_info(self.dir).is_some() {
            return Err(Error::Installed);
        }
        let dir = self.dir.to_path_buf();
        tokio::task::spawn_blocking(move || remove(&dir)).await.map_err(std::io::Error::other)??;
        tokio::fs::create_dir_all(self.dir).await?;
        let result = self.build().await;
        if result.is_err() {
            let dir = self.dir.to_path_buf();
            let _ = tokio::task::spawn_blocking(move || remove(&dir)).await;
        }
        result
    }

    async fn build(&self) -> Result<Info> {
        let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
        let dir = self.dir;
        let mut accel = self.accel;
        let none = || Error::Unsupported("There's no ready-made build for this machine.".into());
        let lock = pins::lock(accel).ok_or_else(none)?;
        let (uv_pin, python_pin) = (pins::uv(os, arch).ok_or_else(none)?, pins::python(os, arch).ok_or_else(none)?);
        let mirror = dir.join("mirror");
        let mut set = demucs_env(dir);
        for (k, v) in [
            ("UV_CACHE_DIR", dir.join("cache").into_os_string()),
            ("UV_PYTHON_INSTALL_DIR", dir.join("python").into_os_string()),
            ("UV_PYTHON_INSTALL_MIRROR", file_url(&mirror).into()),
            ("UV_PYTHON_PREFERENCE", "only-managed".into()),
            ("UV_NO_CONFIG", "1".into()),
            ("UV_NO_PROGRESS", "1".into()),
            ("UV_LINK_MODE", "copy".into()),
            // Python stays in the folder: nothing on the user's PATH, nothing in the registry.
            ("UV_PYTHON_INSTALL_BIN", "0".into()),
            ("UV_PYTHON_INSTALL_REGISTRY", "0".into()),
        ] {
            set.push((k.into(), v));
        }
        let env = Env {
            set,
            remove: NOT_INHERITED.map(OsString::from).to_vec(),
            path_first: self.ffmpeg_dir.map(Path::to_path_buf).into_iter().collect(),
        };
        let b = Builder { spec: self, env };

        let uv_dir = dir.join("uv");
        let archive = uv_dir.join(&uv_pin.name);
        b.fetch("Downloading the installer", 2, 5, &uv_pin, &archive).await?;
        let uv = uv_dir.join(if cfg!(windows) { "uv.exe" } else { "uv" });
        let (from, to, name) = (archive.clone(), uv.clone(), if cfg!(windows) { "uv.exe" } else { "uv" });
        tokio::task::spawn_blocking(move || take_program(&from, name, &to)).await.map_err(std::io::Error::other)??;
        tokio::fs::remove_file(&archive).await?;

        let python_archive = mirror.join(pins::PYTHON_RELEASE).join(&python_pin.name);
        b.fetch("Getting Python", 6, 10, &python_pin, &python_archive).await?;
        b.run("Unpacking Python", 11, &uv, &args(&[&"python", &"install", &pins::PYTHON_VERSION])).await?;
        let venv = dir.join("venv");
        let make = args(&[&"venv", &"--python", &pins::PYTHON_VERSION, &venv]);
        b.run("Making a place for Demucs", 13, &uv, &make).await?;
        tokio::fs::remove_dir_all(&mirror).await?;
        let py = venv_python(dir);

        let build_lock = dir.join("build.txt");
        let requirements = dir.join("requirements.txt");
        tokio::fs::write(&build_lock, pins::BUILD_LOCK).await?;
        tokio::fs::write(&requirements, lock).await?;
        let pip = |extra: Vec<OsString>| {
            let mut a = args(&[&"pip", &"install", &"--python", &py, &"--require-hashes", &"--no-deps"]);
            a.extend(extra);
            a
        };
        b.run("Getting the build tools", 15, &uv, &pip(args(&[&"-r", &build_lock]))).await?;
        let packages = args(&[
            &"--no-build-isolation",
            &"--index-url",
            &pins::torch_index(accel),
            &"--extra-index-url",
            &"https://pypi.org/simple",
            &"--index-strategy",
            &"unsafe-best-match",
            &"-r",
            &requirements,
        ]);
        let phase = format!("Getting Demucs and PyTorch for {} (about {} MB)", accel.name(), accel.download_mb());
        b.run(&phase, 18, &uv, &pip(packages)).await?;

        let weights = pins::model();
        let checkpoint = dir.join("models/hub/checkpoints").join(&weights.name);
        b.fetch("Getting Demucs's model", 75, 85, &weights, &checkpoint).await?;
        let load = format!("from demucs.pretrained import get_model; get_model('{}')", pins::MODEL);
        b.run("Checking it", 86, &py, &args(&[&"-c", &load])).await?;

        let mut directml = false;
        refresh_scripts(dir)?;
        if accel == Accel::Dml {
            // A card that fails here leaves Demucs on the processor; the rest of the install stands.
            match self.directml(&b, &py).await {
                Ok(()) => directml = true,
                Err(e) => {
                    tracing::warn!(cat = "extras", error = %e, "DirectML won't be used");
                    accel = Accel::Cpu;
                }
            }
        }
        if matches!(accel, Accel::Cuda | Accel::Rocm | Accel::Mps) {
            (self.step)("Checking the graphics card", 97);
            let test =
                if accel == Accel::Mps { "torch.backends.mps.is_available()" } else { "torch.cuda.is_available()" };
            let probe = format!("import torch,sys;sys.exit(0 if {test} else 1)");
            if b.quietly("Checking the graphics card", &py, &args(&[&"-c", &probe]), Duration::from_secs(300))
                .await
                .is_err()
            {
                tracing::warn!(
                    cat = "extras",
                    accel = accel.id(),
                    "the card isn't usable from PyTorch here, so Demucs will use the processor"
                );
                accel = Accel::Cpu;
            }
        }
        for leftover in [dir.join("cache"), build_lock, requirements] {
            let gone = if leftover.is_dir() {
                tokio::fs::remove_dir_all(&leftover).await
            } else {
                tokio::fs::remove_file(&leftover).await
            };
            if let Err(e) = gone {
                tracing::warn!(cat = "extras", path = %leftover.display(), error = %e, "couldn't tidy up");
            }
        }
        let info = Info {
            version: pins::DEMUCS_VERSION.into(),
            model: pins::MODEL.into(),
            uv: pins::UV_VERSION.into(),
            python: pins::PYTHON_VERSION.into(),
            accel,
            directml,
            installed: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()),
        };
        let text = serde_json::to_vec_pretty(&info).map_err(std::io::Error::other)?;
        let partial = dir.join("installed.json.part");
        tokio::fs::write(&partial, text).await?;
        tokio::fs::rename(&partial, dir.join(INFO_FILE)).await?;
        (self.step)("Installed", 100);
        Ok(info)
    }

    /// Converts the model to ONNX, checked against PyTorch on the processor, and runs it once on the card.
    async fn directml(&self, b: &Builder<'_>, py: &Path) -> Result<()> {
        write_script(self.dir, ONNX_SCRIPT_FILE, ONNX_SCRIPT)?;
        let script = self.dir.join(ONNX_SCRIPT_FILE);
        let model = self.dir.join("models").join(ONNX_MODEL_FILE);
        (self.step)("Converting the model for DirectML", 90);
        let export = args(&[&script, &"export", &"--out", &model]);
        b.quietly("Converting the model", py, &export, Duration::from_secs(20 * 60)).await?;
        (self.step)("Checking the graphics card with DirectML", 94);
        let probe = args(&[&script, &"probe", &"--onnx", &model, &"--provider", &"dml"]);
        let tried = b.quietly("The test run through DirectML", py, &probe, Duration::from_secs(5 * 60)).await;
        if tried.is_err() {
            let _ = tokio::fs::remove_file(&model).await;
        }
        tried
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn where_it_can_be_installed() {
        assert!(supported_on("linux", "x86_64", false).is_ok());
        assert!(supported_on("macos", "aarch64", false).is_ok());
        assert!(supported_on("windows", "x86_64", false).is_ok());
        for (os, arch, musl) in [
            ("linux", "x86_64", true),
            ("windows", "aarch64", false),
            ("freebsd", "x86_64", false),
            ("linux", "riscv64", false),
        ] {
            assert!(supported_on(os, arch, musl).unwrap_err().contains("by hand"), "{os} {arch}");
        }
    }

    #[test]
    fn only_a_finished_install_counts_and_only_its_folder_is_removed() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(DIR_NAME);
        std::fs::create_dir_all(venv_python(&dir).parent().unwrap()).unwrap();
        std::fs::write(venv_python(&dir), "").unwrap();
        assert!(installed(&dir, None).is_none());
        let info = Info {
            version: "4.0.1".into(),
            model: "htdemucs".into(),
            uv: "0".into(),
            python: "3".into(),
            accel: Accel::Cuda,
            directml: false,
            installed: 1,
        };
        std::fs::write(dir.join(INFO_FILE), serde_json::to_vec(&info).unwrap()).unwrap();
        assert_eq!(info.choices(), [Accel::Cuda, Accel::Cpu]);
        let found = installed(&dir, None).unwrap();
        assert_eq!(found.accel, Some(Accel::Cuda));
        assert!(found.command.on_graphics() && found.worker.is_some());
        // A choice the install can't run falls back to what it was made for.
        assert_eq!(installed(&dir, Some(Accel::Mps)).unwrap().accel, Some(Accel::Cuda));
        assert_eq!(installed(&dir, Some(Accel::Cpu)).unwrap().accel, Some(Accel::Cpu));
        assert!(remove(tmp.path()).is_err());
        assert!(size(&dir) > 0);
        remove(&dir).unwrap();
        assert!(!dir.exists());
        remove(&dir).unwrap();
    }
}
