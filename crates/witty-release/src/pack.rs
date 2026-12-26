// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Writes a release archive (`.zip` or `.tar.gz`) of a folder, with the folder's name at the top. Programs are known by
//! what is in them (ELF, Mach-O, PE, `#!` scripts), because Windows can't record that a file for another system runs.

use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {source}")]
    File { path: PathBuf, source: std::io::Error },
    #[error("{0} isn't a .zip or .tar.gz.")]
    Kind(PathBuf),
    #[error("{0} has a name that can't go in an archive.")]
    Name(PathBuf),
    #[error("{} name the home folder of whoever built them, and so a person: {}", .0.len(), .0.join(", "))]
    Own(Vec<String>),
    #[error("The zip couldn't be written: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("The archive couldn't be written: {0}")]
    Write(#[from] std::io::Error),
}

struct Entry {
    /// The path inside the archive, with `/`.
    name: String,
    full: PathBuf,
    folder: bool,
    mode: u32,
}

fn file(path: &Path) -> impl FnOnce(std::io::Error) -> Error {
    let path = path.to_owned();
    move |source| Error::File { path, source }
}

fn is_program(path: &Path) -> Result<bool, Error> {
    let mut head = Vec::new();
    File::open(path).map_err(file(path))?.take(4).read_to_end(&mut head).map_err(file(path))?;
    let magics: [&[u8]; 8] = [
        b"\x7fELF",
        b"\xcf\xfa\xed\xfe",
        b"\xce\xfa\xed\xfe",
        b"\xfe\xed\xfa\xcf",
        b"\xfe\xed\xfa\xce",
        b"\xca\xfe\xba\xbe",
        b"MZ",
        b"#!",
    ];
    Ok(magics.iter().any(|m| head.starts_with(m)))
}

fn collect(path: &Path, name: String, out: &mut Vec<Entry>) -> Result<(), Error> {
    // A link is followed: the archive holds what it leads to.
    if std::fs::metadata(path).map_err(file(path))?.is_dir() {
        out.push(Entry { name: format!("{name}/"), full: path.to_owned(), folder: true, mode: 0o755 });
        for entry in std::fs::read_dir(path).map_err(file(path))? {
            let entry = entry.map_err(file(path))?;
            let child = entry.file_name().into_string().map_err(|_| Error::Name(entry.path()))?;
            collect(&entry.path(), format!("{name}/{child}"), out)?;
        }
    } else {
        let mode = if is_program(path)? { 0o755 } else { 0o644 };
        out.push(Entry { name, full: path.to_owned(), folder: false, mode });
    }
    Ok(())
}

/// Refuses what says whose computer it was made on.
fn refuse_own(entries: &[Entry], home: &Path) -> Result<(), Error> {
    let mut own = Vec::new();
    for e in entries.iter().filter(|e| !e.folder) {
        if crate::own::named_in(&std::fs::read(&e.full).map_err(file(&e.full))?, home) {
            own.push(e.name.clone());
        }
    }
    if own.is_empty() { Ok(()) } else { Err(Error::Own(own)) }
}

/// Packs `folder` into `out`, whose name says which kind. It is written beside it first, so there is never half of one.
pub fn pack(folder: &Path, out: &Path) -> Result<(), Error> {
    let lower = out.to_string_lossy().to_lowercase();
    let zip = lower.ends_with(".zip");
    if !zip && !lower.ends_with(".tar.gz") && !lower.ends_with(".tgz") {
        return Err(Error::Kind(out.to_owned()));
    }
    let top = folder
        .canonicalize()
        .map_err(file(folder))?
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| Error::Name(folder.to_owned()))?
        .to_owned();
    let mut entries = Vec::new();
    collect(folder, top, &mut entries)?;
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    if let Some(home) = std::env::home_dir() {
        refuse_own(&entries, &home)?;
    }
    let mut part = out.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let made = File::create(&part).map_err(file(&part))?;
    if zip {
        write_zip(made, &entries)?
    } else {
        write_tar(made, &entries)?
    }
    std::fs::rename(&part, out).map_err(file(out))
}

fn write_zip(to: File, entries: &[Entry]) -> Result<(), Error> {
    let now = jiff::ZonedDateTime::now();
    let time = zip::DateTime::from_date_and_time(
        u16::try_from(now.year()).unwrap_or(1980),
        now.month().unsigned_abs(),
        now.day().unsigned_abs(),
        now.hour().unsigned_abs(),
        now.minute().unsigned_abs(),
        now.second().unsigned_abs(),
    )
    .unwrap_or_default();
    let mut zip = zip::ZipWriter::new(to);
    for entry in entries {
        // Said to come from Unix whatever it is packed on: on Windows the zip would otherwise be marked as DOS's, and
        // whoever unpacks it isn't told which files are programs.
        let options = zip::write::SimpleFileOptions::default()
            .system(zip::System::Unix)
            .last_modified_time(time)
            .unix_permissions(entry.mode);
        if entry.folder {
            zip.add_directory(entry.name.as_str(), options)?;
        } else {
            zip.start_file(entry.name.as_str(), options.compression_method(zip::CompressionMethod::Deflated))?;
            std::io::copy(&mut File::open(&entry.full).map_err(file(&entry.full))?, &mut zip)?;
        }
    }
    zip.finish()?.flush()?;
    Ok(())
}

fn write_tar(to: File, entries: &[Entry]) -> Result<(), Error> {
    let now = u64::try_from(jiff::Timestamp::now().as_second()).unwrap_or(0);
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(to, flate2::Compression::best()));
    for entry in entries {
        let mut header = tar::Header::new_gnu();
        header.set_mode(entry.mode);
        header.set_mtime(now);
        if entry.folder {
            header.set_entry_type(tar::EntryType::Directory);
            header.set_size(0);
            tar.append_data(&mut header, &entry.name, std::io::empty())?;
        } else {
            let source = File::open(&entry.full).map_err(file(&entry.full))?;
            header.set_entry_type(tar::EntryType::Regular);
            header.set_size(source.metadata().map_err(file(&entry.full))?.len());
            tar.append_data(&mut header, &entry.name, source)?;
        }
    }
    tar.into_inner()?.finish()?.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_marked_and_the_folder_is_at_the_top() {
        let dir = tempfile::tempdir().expect("folder");
        let folder = dir.path().join("thing-1.0");
        std::fs::create_dir_all(folder.join("bin")).expect("folder");
        std::fs::write(folder.join("bin/run"), b"\x7fELF...").expect("write");
        std::fs::write(folder.join("note.txt"), "words").expect("write");
        let want = [
            ("thing-1.0/", 0o755),
            ("thing-1.0/bin/", 0o755),
            ("thing-1.0/bin/run", 0o755),
            ("thing-1.0/note.txt", 0o644),
        ];

        let out = dir.path().join("a.tar.gz");
        pack(&folder, &out).expect("packed");
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(File::open(&out).expect("open")));
        let got: Vec<(String, u32)> = tar
            .entries()
            .expect("entries")
            .map(|e| {
                let e = e.expect("entry");
                (e.path().expect("path").to_string_lossy().into_owned(), e.header().mode().expect("mode"))
            })
            .collect();
        assert_eq!(got, want.map(|(n, m)| (n.to_owned(), m)));

        let out = dir.path().join("a.zip");
        pack(&folder, &out).expect("packed");
        let mut zip = zip::ZipArchive::new(File::open(&out).expect("open")).expect("a zip");
        for (name, mode) in want {
            let entry = zip.by_name(name).expect(name);
            assert_eq!(entry.unix_mode().expect("mode") & 0o777, mode, "{name}");
        }
        assert!(pack(&folder, &dir.path().join("a.rar")).is_err());
        assert!(!dir.path().join("a.zip.part").exists());
    }
}
