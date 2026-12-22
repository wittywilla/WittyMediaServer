// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `e2e-bluray-maker <folder>`: writes WittyBluray's small synthetic film disc (a film in reels, decoy playlists and
//! extras, no picture or sound) as `<folder>/BDMV`.

fn main() -> std::process::ExitCode {
    let Some(root) = std::env::args_os().nth(1) else {
        eprintln!("usage: e2e-bluray-maker <folder>");
        return std::process::ExitCode::from(2);
    };
    let (disc, _film) = witty_bluray::synth::small_disc(1);
    disc.write_folder_at(std::path::Path::new(&root));
    std::process::ExitCode::SUCCESS
}
