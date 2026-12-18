// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Lists the built web app (`web/dist-app`, or the folder in `WITTY_WEB_DIST`), so its files end up in the program.
//! Without one, the server is built without pages: its API doesn't need them, and its tests don't either.

use std::{
    env,
    fmt::Write,
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    path::{Path, PathBuf},
};

fn main() -> io::Result<()> {
    let own = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    let given = env::var_os("WITTY_WEB_DIST").map(PathBuf::from);
    let folder = given.clone().unwrap_or_else(|| own.join("../../web/dist-app"));
    println!("cargo:rerun-if-env-changed=WITTY_WEB_DIST");
    println!("cargo:rerun-if-changed={}", folder.display());
    let mut files = Vec::new();
    if folder.join("index.html").is_file() {
        walk(&folder.canonicalize()?, "", &mut files)?;
    } else if given.is_some() {
        return Err(io::Error::other(format!("WITTY_WEB_DIST: there's no index.html in {}", folder.display())));
    }
    files.sort();
    // Each file is a named static, so size tools count its bytes as this crate's (scripts/rust/areas.py).
    let (mut statics, mut list) = (String::new(), String::new());
    for (n, (name, path)) in files.iter().enumerate() {
        let bytes = fs::read(path)?;
        let mut hash = DefaultHasher::new();
        bytes.hash(&mut hash);
        let (name, gzip) = name.strip_suffix(".gz").map_or((name.as_str(), false), |n| (n, true));
        let tag = format!("\"{:016x}\"", hash.finish());
        writeln!(statics, "static F{n}: [u8; {}] = *include_bytes!({path:?});", bytes.len())
            .map_err(io::Error::other)?;
        writeln!(list, "File {{ name: {name:?}, gzip: {gzip}, tag: {tag:?}, bytes: &F{n} }},")
            .map_err(io::Error::other)?;
    }
    let code = format!("{{\n{statics}&[\n{list}]\n}}");
    fs::write(Path::new(&env::var_os("OUT_DIR").unwrap_or_default()).join("files.rs"), code)
}

fn walk(folder: &Path, under: &str, files: &mut Vec<(String, PathBuf)>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        if entry.file_type()?.is_dir() {
            walk(&entry.path(), &format!("{under}{name}/"), files)?;
        } else {
            files.push((format!("{under}{name}"), entry.path()));
        }
    }
    Ok(())
}
