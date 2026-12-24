// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which of the two a "matroska,webm" file is. FFmpeg gives both names to both, but a browser that plays WebM
//! doesn't play other Matroska files.

use std::io::Read;
use std::path::Path;

use crate::info::MediaInfo;

/// The type an EBML file says it is ("webm", "matroska"), from its first bytes.
fn doc_type(start: &[u8]) -> Option<&[u8]> {
    if !start.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return None;
    }
    let at = start.windows(2).position(|w| w == [0x42, 0x82])?;
    // Its length is one byte with the top bit set.
    let len = usize::from(start.get(at + 2)? ^ 0x80);
    start.get(at + 3..at + 3 + len)
}

/// Names a "matroska,webm" file as the one it is: WebM by its DocType or, when that isn't known, by its ending.
pub fn settle(info: &mut MediaInfo, path: &Path) {
    if info.container != "matroska,webm" {
        return;
    }
    let mut start = [0u8; 64];
    // Only a plain file is opened: opening a pipe would wait for ever.
    let read = std::fs::metadata(path).is_ok_and(|m| m.is_file())
        && std::fs::File::open(path).and_then(|mut f| f.read(&mut start)).is_ok();
    let webm = match read.then(|| doc_type(&start)).flatten() {
        Some(said) => said == b"webm",
        None => path.extension().is_some_and(|e| e.eq_ignore_ascii_case("webm")),
    };
    info.container = if webm { "webm" } else { "matroska" }.to_owned();
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn settled(path: &Path) -> String {
        let mut info = MediaInfo { container: "matroska,webm".into(), ..MediaInfo::default() };
        settle(&mut info, path);
        info.container
    }

    #[test]
    fn a_file_is_webm_by_its_doc_type_and_else_by_its_ending() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str, doc: &str| {
            let path = dir.path().join(name);
            let mut bytes = vec![0x1A, 0x45, 0xDF, 0xA3, 0x9F, 0x42, 0x82, 0x80 | doc.len() as u8];
            bytes.extend(doc.as_bytes());
            std::fs::write(&path, bytes).unwrap();
            path
        };
        assert_eq!(settled(&file("a.webm", "matroska")), "matroska");
        assert_eq!(settled(&file("b.mkv", "webm")), "webm");
        assert_eq!(settled(&dir.path().join("gone.webm")), "webm");
        assert_eq!(settled(&dir.path().join("gone.mkv")), "matroska");
    }
}
