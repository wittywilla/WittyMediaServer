// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `e2e-disc-maker <folder>`: writes WittyDVD's synthetic one-film disc as `<folder>/VIDEO_TS`.

fn main() -> std::process::ExitCode {
    let Some(root) = std::env::args_os().nth(1) else {
        eprintln!("usage: e2e-disc-maker <folder>");
        return std::process::ExitCode::from(2);
    };
    match witty_dvd::testkit::simple_movie().write_folder_at(std::path::Path::new(&root)) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("can't write the disc: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
