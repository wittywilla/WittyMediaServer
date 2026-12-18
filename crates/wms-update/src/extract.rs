// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Unpacking a release package, safely.
//!
//! A package is a `.tar.gz`, or a zip, which may follow a program as in the Windows setup. Links, absolute paths and
//! paths that climb out of the folder are refused, whatever the archive says. At most 5000 entries and a total size
//! are accepted.

use std::{
    fs::OpenOptions,
    io::{Read, Seek},
    path::Path,
};

use crate::{
    Error,
    paths::{is_local, skip_path},
};

/// The most entries a package may hold.
pub const MAX_ENTRIES: usize = 5000;

struct Extractor<'a> {
    dest: &'a Path,
    top: Option<String>,
    left: u64,
    count: usize,
}

/// Unpacks a release package into `dest`, without its top-level folder, and writes at most `max_total` bytes.
/// Anything a package must never bring (see [`skip_path`]) is left out.
pub fn extract(archive: &Path, dest: &Path, max_total: u64) -> Result<(), Error> {
    std::fs::create_dir_all(dest)?;
    let mut x = Extractor { dest, top: None, left: max_total, count: 0 };
    let name = archive.to_string_lossy();
    if name.ends_with(".tar.gz") || name.ends_with(".tgz") { x.tar_gz(archive) } else { x.zip(archive) }
}

fn unsafe_name(name: &str) -> Error {
    Error::Message(format!("The package has an unsafe name in it: {name:?}"))
}

impl Extractor<'_> {
    /// Turns an archive name into a path inside the package, or `""` for the top-level folder itself.
    fn rel(&mut self, name: &str) -> Result<String, Error> {
        if name.contains(['\\', ':', '\0']) {
            return Err(unsafe_name(name));
        }
        let trimmed = name.strip_prefix("./").unwrap_or(name).trim_end_matches('/');
        let mut parts: Vec<&str> = Vec::new();
        for part in trimmed.split('/') {
            match part {
                "" | "." => {}
                ".." => return Err(unsafe_name(name)),
                p => parts.push(p),
            }
        }
        if name.starts_with('/') || parts.is_empty() {
            return Err(unsafe_name(name));
        }
        let top = parts[0].to_owned();
        match &self.top {
            None => self.top = Some(top),
            Some(t) if *t == top => {}
            Some(_) => return Err(Error::say("The package has more than one top-level folder.")),
        }
        let rest = parts[1..].join("/");
        if !rest.is_empty() && !is_local(Path::new(&rest)) {
            return Err(unsafe_name(name));
        }
        Ok(rest)
    }

    fn count_one(&mut self) -> Result<(), Error> {
        self.count += 1;
        if self.count > MAX_ENTRIES {
            return Err(Error::say("The package has too many files."));
        }
        Ok(())
    }

    fn write(&mut self, rel: &str, executable: bool, reader: &mut dyn Read) -> Result<(), Error> {
        if rel.is_empty() {
            return Err(Error::say("The package has a file outside its folder."));
        }
        if skip_path(rel) {
            return Ok(());
        }
        let path = self.dest.join(rel);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(if executable { 0o755 } else { 0o644 });
        }
        #[cfg(not(unix))]
        let _ = executable;
        let mut file = options.open(&path)?;
        let written = std::io::copy(&mut reader.take(self.left.saturating_add(1)), &mut file)?;
        if written > self.left {
            return Err(Error::say("The package is larger than expected."));
        }
        self.left -= written;
        Ok(())
    }

    fn zip(&mut self, archive: &Path) -> Result<(), Error> {
        let file = std::fs::File::open(archive)?;
        let mut zip =
            zip::ZipArchive::new(file).map_err(|e| Error::Message(format!("The package can't be read: {e}")))?;
        self.zip_entries(&mut zip)
    }

    fn zip_entries<R: Read + Seek>(&mut self, zip: &mut zip::ZipArchive<R>) -> Result<(), Error> {
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| Error::Message(format!("The package can't be read: {e}")))?;
            self.count_one()?;
            let name =
                entry.name().map_err(|e| Error::Message(format!("The package can't be read: {e}")))?.into_owned();
            let rel = self.rel(&name)?;
            if entry.is_dir() {
                continue;
            }
            // 0o120000 is a link, and anything but a plain file is refused.
            if let Some(mode) = entry.unix_mode()
                && mode & 0o170000 != 0o100000
                && mode & 0o170000 != 0
            {
                return Err(Error::Message(format!("The package holds a link or special file: {name:?}")));
            }
            let executable = entry.unix_mode().is_some_and(|m| m & 0o111 != 0);
            self.write(&rel, executable, &mut entry)?;
        }
        Ok(())
    }

    fn tar_gz(&mut self, archive: &Path) -> Result<(), Error> {
        let file = std::fs::File::open(archive)?;
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
        for entry in tar.entries()? {
            let mut entry = entry?;
            self.count_one()?;
            let name = entry.path()?.to_string_lossy().into_owned();
            let rel = self.rel(&name)?;
            let kind = entry.header().entry_type();
            if kind.is_dir() {
                continue;
            }
            if !kind.is_file() {
                return Err(Error::Message(format!("The package holds a link or special file: {name:?}")));
            }
            let executable = entry.header().mode().unwrap_or(0) & 0o111 != 0;
            self.write(&rel, executable, &mut entry)?;
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::Write;

    use super::*;

    /// A `.tar.gz` of `(name, body, mode)` files, with `link` entries as (name, target).
    pub(crate) fn make_tar_gz(path: &Path, files: &[(&str, &[u8], u32)], links: &[(&str, &str)]) {
        let gz = flate2::write::GzEncoder::new(std::fs::File::create(path).expect("file"), flate2::Compression::fast());
        let mut tar = tar::Builder::new(gz);
        for (name, body, mode) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(body.len() as u64);
            header.set_mode(*mode);
            header.set_cksum();
            // Written by hand so a bad name gets into the archive as it would from a hostile one.
            tar_append(&mut tar, &mut header, name, body);
        }
        for (name, target) in links {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_size(0);
            header.set_mode(0o777);
            header.set_link_name(target).expect("link");
            header.set_cksum();
            tar_append(&mut tar, &mut header, name, b"");
        }
        tar.into_inner().expect("tar").finish().expect("gz");
    }

    fn tar_append<W: Write>(tar: &mut tar::Builder<W>, header: &mut tar::Header, name: &str, body: &[u8]) {
        let bytes = name.as_bytes();
        header.as_old_mut().name[..bytes.len()].copy_from_slice(bytes);
        header.set_cksum();
        tar.append(header, body).expect("append");
    }

    pub(crate) fn make_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(&mut out);
        let options = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
        for (name, body) in files {
            zip.start_file(*name, options).expect("start");
            zip.write_all(body).expect("write");
        }
        zip.finish().expect("finish");
        out.into_inner()
    }

    #[test]
    fn a_tar_package_unpacks_without_its_top_folder_and_skips_data() {
        let dir = tempfile::tempdir().expect("folder");
        let archive = dir.path().join("p.tar.gz");
        make_tar_gz(
            &archive,
            &[
                ("p/bin/wittymediaserver", b"exe", 0o755),
                ("p/docs/a.txt", b"a", 0o644),
                ("p/data/keep.db", b"x", 0o644),
                ("p/config.toml", b"x", 0o644),
            ],
            &[],
        );
        let out = dir.path().join("out");
        extract(&archive, &out, 1 << 20).expect("extract");
        assert_eq!(std::fs::read(out.join("bin/wittymediaserver")).expect("exe"), b"exe");
        assert!(out.join("docs/a.txt").exists());
        assert!(!out.join("data").exists() && !out.join("config.toml").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(out.join("bin/wittymediaserver")).expect("meta").permissions().mode() & 0o111,
                0o111
            );
            assert_eq!(std::fs::metadata(out.join("docs/a.txt")).expect("meta").permissions().mode() & 0o111, 0);
        }
    }

    #[test]
    fn names_that_climb_out_are_refused_in_both_formats() {
        let dir = tempfile::tempdir().expect("folder");
        for (i, bad) in ["p/../../evil", "/abs/evil", "p/a\\..\\evil", "p/c:evil"].iter().enumerate() {
            let archive = dir.path().join(format!("t{i}.tar.gz"));
            make_tar_gz(&archive, &[("p/ok", b"x", 0o644), (bad, b"x", 0o644)], &[]);
            assert!(extract(&archive, &dir.path().join(format!("o{i}")), 1 << 20).is_err(), "tar {bad}");
            let zipped = dir.path().join(format!("z{i}.zip"));
            std::fs::write(&zipped, make_zip(&[("p/ok", b"x"), (bad, b"x")])).expect("write");
            assert!(extract(&zipped, &dir.path().join(format!("zo{i}")), 1 << 20).is_err(), "zip {bad}");
        }
        assert!(!dir.path().join("evil").exists());
    }

    #[test]
    fn links_two_folders_and_big_packages_are_refused() {
        let dir = tempfile::tempdir().expect("folder");
        let a = dir.path().join("link.tar.gz");
        make_tar_gz(&a, &[("p/ok", b"x", 0o644)], &[("p/l", "/etc/passwd")]);
        assert!(extract(&a, &dir.path().join("a"), 1 << 20).is_err());
        let b = dir.path().join("two.tar.gz");
        make_tar_gz(&b, &[("p/ok", b"x", 0o644), ("q/ok", b"x", 0o644)], &[]);
        assert!(extract(&b, &dir.path().join("b"), 1 << 20).is_err());
        let c = dir.path().join("big.tar.gz");
        make_tar_gz(&c, &[("p/ok", &[0u8; 5000], 0o644)], &[]);
        assert!(extract(&c, &dir.path().join("c"), 4000).is_err());
        let many: Vec<(String, Vec<u8>)> = (0..MAX_ENTRIES + 1).map(|i| (format!("p/f{i}"), vec![b'x'])).collect();
        let refs: Vec<(&str, &[u8], u32)> = many.iter().map(|(n, b)| (n.as_str(), b.as_slice(), 0o644)).collect();
        let d = dir.path().join("many.tar.gz");
        make_tar_gz(&d, &refs, &[]);
        assert!(extract(&d, &dir.path().join("d"), 1 << 20).is_err());
    }

    #[test]
    fn a_zip_after_a_program_unpacks() {
        let dir = tempfile::tempdir().expect("folder");
        let mut bytes = vec![b'M', b'Z'];
        bytes.extend_from_slice(&[0u8; 4096]);
        bytes.extend(make_zip(&[("p/bin/wittymediaserver.exe", b"exe"), ("p/readme.txt", b"hi")]));
        let file = dir.path().join("setup.exe.zip");
        std::fs::write(&file, bytes).expect("write");
        let out = dir.path().join("out");
        extract(&file, &out, 1 << 20).expect("extract");
        assert_eq!(std::fs::read(out.join("bin/wittymediaserver.exe")).expect("exe"), b"exe");
    }
}
