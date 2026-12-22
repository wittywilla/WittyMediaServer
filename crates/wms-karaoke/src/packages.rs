// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What installing the separator brought to this server, read from the installed files themselves: each
//! Python package's name, version, licence and licence text, with uv, Python and the model.

use std::io::Read;
use std::path::{Component, Path, PathBuf};

use crate::install::{self, Info};
use crate::pins;

/// One thing the install brought.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Its licence, as the package names it.
    pub license: String,
    /// Where to read more; empty when the package says nothing.
    pub url: String,
    /// The licence texts it carries; empty when it carries none.
    pub text: String,
}

/// The most of one file that is read, of one package's texts together, and of folder entries looked at.
const MAX_FILE: u64 = 2 << 20;
const MAX_TEXT: usize = 4 << 20;
const MAX_ENTRIES: usize = 5_000;

/// Everything installed in the separator folder `dir`: uv and Python first, the packages by name, then
/// the model. Empty when nothing is installed.
///
/// The server's own list of licences is fixed when it is built and can't know what was installed here:
/// the Licences page should append this list to it.
#[must_use]
pub fn installed(dir: &Path) -> Vec<Package> {
    let Some(info) = install::read_info(dir) else { return Vec::new() };
    let mut out = vec![Package {
        name: "uv".into(),
        version: info.uv.clone(),
        license: "MIT OR Apache-2.0".into(),
        url: "https://github.com/astral-sh/uv".into(),
        text: "uv is made by Astral Software Inc. and offered under the MIT license or the Apache License 2.0, at \
               your choice. See https://github.com/astral-sh/uv for both texts."
            .into(),
    }];
    if let Some(text) = python_license(&dir.join("python"), 0) {
        out.push(Package {
            name: "Python".into(),
            version: info.python.clone(),
            license: "PSF-2.0".into(),
            url: "https://www.python.org".into(),
            text,
        });
    }
    let mut packages: Vec<Package> = site_packages(dir)
        .iter()
        .flat_map(|site| entries(site))
        .filter(|path| path.extension().is_some_and(|e| e == "dist-info"))
        .filter_map(|path| package(&path))
        .collect();
    packages.sort_by_key(|p| p.name.to_lowercase());
    let demucs = packages.iter().find(|p| p.name.eq_ignore_ascii_case("demucs")).map(|p| p.text.clone());
    out.extend(packages);
    out.push(model(&info, demucs.unwrap_or_default()));
    out
}

/// The model's weights are fetched from Meta, not from us, and come under Demucs's own licence.
fn model(info: &Info, demucs_text: String) -> Package {
    let name = if info.model.is_empty() { pins::MODEL } else { &info.model };
    let mut note = format!(
        "The {name} model's weights, as published by Meta Platforms, Inc. with Demucs ({}), fetched from there by \
         this server when Demucs was installed. Demucs, its pretrained models included, is released under the MIT \
         license.",
        pins::model().url
    );
    if info.directml {
        note.push_str(" On this machine they were also converted to ONNX, for DirectML; that copy stays here.");
    }
    Package {
        name: format!("Demucs {name} model"),
        version: info.version.clone(),
        license: "MIT".into(),
        url: "https://github.com/facebookresearch/demucs".into(),
        text: format!("{note}\n\n{demucs_text}").trim().into(),
    }
}

/// What is in a folder, links left out, in name order.
fn entries(dir: &Path) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<PathBuf> = read
        .take(MAX_ENTRIES)
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| !t.is_symlink()))
        .map(|e| e.path())
        .collect();
    out.sort();
    out
}

/// `venv/Lib/site-packages` on Windows, `venv/lib/python*/site-packages` elsewhere.
fn site_packages(dir: &Path) -> Vec<PathBuf> {
    let venv = dir.join("venv");
    let mut out = vec![venv.join("Lib/site-packages")];
    out.extend(entries(&venv.join("lib")).into_iter().map(|p| p.join("site-packages")));
    out.retain(|p| p.is_dir());
    // One folder under two names (a filesystem blind to case) is looked at once.
    out.dedup_by_key(|p| std::fs::canonicalize(p).ok());
    out
}

/// An ordinary file's text, when it isn't too large.
fn read(path: &Path) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok().filter(|m| m.is_file() && m.len() <= MAX_FILE)?;
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    std::fs::File::open(path).ok()?.take(MAX_FILE).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Python's own LICENSE.txt, a few folders down in what uv installed.
fn python_license(dir: &Path, depth: u32) -> Option<String> {
    let inside = entries(dir);
    let here = inside.iter().filter(|p| p.file_name().is_some_and(|n| n == "LICENSE.txt"));
    let found = here.filter_map(|p| read(p)).find(|t| t.contains("PYTHON SOFTWARE FOUNDATION"));
    found.or_else(|| {
        if depth >= 4 {
            return None;
        }
        inside.iter().filter(|p| p.is_dir()).find_map(|p| python_license(p, depth + 1))
    })
}

fn is_license_name(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else { return false };
    let name = name.to_ascii_uppercase();
    let code = [".PY", ".PYC", ".PYI", ".SO", ".PYD", ".DLL"].iter().any(|e| name.ends_with(e));
    !code
        && ["LICENSE", "LICENCE", "COPYING", "NOTICE", "AUTHORS", "THIRDPARTYNOTICES", "THIRD_PARTY"]
            .iter()
            .any(|p| name.starts_with(p))
}

/// Every licence file under a folder, a few folders deep.
fn license_files(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    for path in entries(dir) {
        if path.is_dir() {
            if depth < 4 {
                license_files(&path, depth + 1, out);
            }
        // Everything in a `licenses` folder is one, whatever it is called.
        } else if is_license_name(&path) || path.parent().and_then(Path::file_name).is_some_and(|n| n == "licenses") {
            out.push(path);
        }
    }
}

/// Licence files a package keeps elsewhere than in its dist-info: what its RECORD lists, and the tops
/// of the folders `top_level.txt` names (ONNX Runtime keeps its licence there).
fn elsewhere(dist_info: &Path) -> Vec<PathBuf> {
    let Some(site) = dist_info.parent() else { return Vec::new() };
    // A path from a package stays inside site-packages.
    let inside = |p: &str| {
        let p = Path::new(p);
        p.components().all(|c| matches!(c, Component::Normal(_))).then(|| site.join(p))
    };
    let mut out: Vec<PathBuf> = read(&dist_info.join("RECORD"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| inside(l.split(',').next()?.trim_matches('"')))
        .filter(|p| is_license_name(p))
        .collect();
    for top in read(&dist_info.join("top_level.txt")).unwrap_or_default().split_whitespace() {
        if let Some(folder) = inside(top) {
            out.extend(entries(&folder).into_iter().filter(|p| is_license_name(p)));
        }
    }
    out.sort();
    out.dedup();
    out
}

/// What a METADATA file says in its headers.
#[derive(Default)]
struct Headers {
    name: String,
    version: String,
    expression: String,
    license: String,
    classifier: String,
    home: String,
    project: String,
}

fn headers(metadata: &str) -> Headers {
    let mut out = Headers::default();
    let mut license = false;
    for line in metadata.lines() {
        // The headers end where the description starts.
        if line.is_empty() {
            break;
        }
        // Some packages put their whole licence in the header, carried on over indented lines.
        if line.starts_with([' ', '\t']) {
            if license {
                out.license.push('\n');
                out.license.push_str(line.trim_start().trim_start_matches('|'));
            }
            continue;
        }
        let Some((key, value)) = line.split_once(':') else { continue };
        let value = value.trim().to_owned();
        license = key == "License";
        match key {
            "Name" => out.name = value,
            "Version" => out.version = value,
            "License-Expression" => out.expression = value,
            "License" => out.license = value,
            "Home-page" => out.home = value,
            "Project-URL" if out.project.is_empty() => {
                out.project = value.split_once(',').map(|(_, u)| u.trim().to_owned()).unwrap_or_default();
            }
            "Classifier" if value.starts_with("License :: ") && out.classifier.is_empty() => {
                out.classifier = value.rsplit(" :: ").next().unwrap_or_default().to_owned();
            }
            _ => {}
        }
    }
    out
}

fn package(dist_info: &Path) -> Option<Package> {
    let h = headers(&read(&dist_info.join("METADATA"))?);
    if h.name.is_empty() {
        return None;
    }
    let short = !h.license.contains('\n') && h.license.len() <= 60 && !h.license.eq_ignore_ascii_case("UNKNOWN");
    let license = [h.expression, if short { h.license.clone() } else { String::new() }, h.classifier]
        .into_iter()
        .find(|l| !l.is_empty())
        .unwrap_or_else(|| "See its license text".into());

    let mut files = Vec::new();
    license_files(dist_info, 0, &mut files);
    if files.is_empty() {
        files = elsewhere(dist_info);
    }
    let mut text = String::new();
    for found in files.iter().filter_map(|f| read(f)) {
        if text.len() + found.len() > MAX_TEXT {
            break;
        }
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(&found);
    }
    // No file: a licence written out in the header is the text.
    if text.is_empty() && !short && !h.license.eq_ignore_ascii_case("UNKNOWN") {
        text = h.license;
    }
    let url = if h.home.is_empty() || h.home == "UNKNOWN" { h.project } else { h.home };
    Some(Package { name: h.name, version: h.version, license, url, text })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn put(root: &Path, path: &str, text: &str) {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn packages_are_read_with_their_licences_wherever_they_keep_them() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("separator");
        let site = dir.join(if cfg!(windows) { "venv/Lib/site-packages" } else { "venv/lib/python3.11/site-packages" });
        put(
            &site,
            "demucs-4.0.1.dist-info/METADATA",
            "Metadata-Version: 2.1\nName: demucs\nVersion: 4.0.1\nHome-page: https://example.org/demucs\nClassifier: License :: OSI Approved :: MIT License\n\nLong description.\nLicense: not this\n",
        );
        put(&site, "demucs-4.0.1.dist-info/licenses/LICENSE", "MIT License, Meta Platforms");
        put(
            &site,
            "torch-2.5.1.dist-info/METADATA",
            "Name: torch\nVersion: 2.5.1\nLicense: BSD-3-Clause\nProject-URL: Source, https://example.org/torch\n\n",
        );
        put(&site, "torch-2.5.1.dist-info/LICENSE", "BSD text");
        // The licence in the package's own folder, named by top_level.txt.
        put(
            &site,
            "onnxruntime_x-1.0.dist-info/METADATA",
            "Name: onnxruntime-x\nVersion: 1.0\nLicense: MIT License\n\n",
        );
        put(&site, "onnxruntime_x-1.0.dist-info/top_level.txt", "onnxruntime\n");
        put(&site, "onnxruntime/LICENSE", "Microsoft Corporation");
        put(&site, "onnxruntime/ThirdPartyNotices.txt", "Third party notices");
        put(&site, "onnxruntime/license.py", "not a licence");
        // Deeper down, found through RECORD; a path that climbs out is not followed.
        put(&site, "deep-2.dist-info/METADATA", "Name: Deep\nVersion: 2\nLicense-Expression: Apache-2.0\n\n");
        put(&site, "deep-2.dist-info/RECORD", "deep/vendor/COPYING,sha256=x,1\n../../../../outside/LICENSE,,\n");
        put(&site, "deep/vendor/COPYING", "Vendored copying");
        put(root.path(), "separator/outside/LICENSE", "must not be read");
        // The whole licence in the header, and one that says nothing.
        put(
            &site,
            "wordy-1.dist-info/METADATA",
            "Name: wordy\nVersion: 1\nLicense: Permission is granted,\n        to everyone.\n\n",
        );
        put(&site, "bare-1.dist-info/METADATA", "Name: bare\nVersion: 1\n\n");
        put(&site, "broken-1.dist-info/METADATA", "Version: 1\n");
        put(&dir, "python/cpython-3.11/lib/LICENSE.txt", "PYTHON SOFTWARE FOUNDATION LICENSE VERSION 2");

        assert!(installed(&dir).is_empty(), "nothing is listed until the install is finished");
        put(
            &dir,
            "installed.json",
            r#"{"version":"4.0.1","model":"htdemucs","uv":"0.13.5","python":"3.11","accel":"cpu","installed":1}"#,
        );
        let all = installed(&dir);
        let names: Vec<String> = all.iter().map(|p| format!("{} {} {}", p.name, p.version, p.license)).collect();
        assert_eq!(
            names,
            [
                "uv 0.13.5 MIT OR Apache-2.0",
                "Python 3.11 PSF-2.0",
                "bare 1 See its license text",
                "Deep 2 Apache-2.0",
                "demucs 4.0.1 MIT License",
                "onnxruntime-x 1.0 MIT License",
                "torch 2.5.1 BSD-3-Clause",
                "wordy 1 See its license text",
                "Demucs htdemucs model 4.0.1 MIT",
            ]
        );
        let text = |name: &str| all.iter().find(|p| p.name == name).unwrap().text.clone();
        assert_eq!(text("bare"), "");
        assert_eq!(text("Deep"), "Vendored copying");
        assert_eq!(text("demucs"), "MIT License, Meta Platforms");
        assert_eq!(text("onnxruntime-x"), "Microsoft Corporation\n\nThird party notices");
        assert_eq!(text("torch"), "BSD text");
        assert_eq!(text("wordy"), "Permission is granted,\nto everyone.");
        assert_eq!(all[4].url, "https://example.org/demucs");
        assert_eq!(all[6].url, "https://example.org/torch");
        assert!(text("Demucs htdemucs model").contains("Meta Platforms"));
        assert!(!all.iter().any(|p| p.text.contains("must not be read") || p.text.contains("not a licence")));
    }
}
