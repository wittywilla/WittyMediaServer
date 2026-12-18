// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `wittymediaserver-tray`: the app a person opens. See the `wittymediaserver_tray` library.

use std::process::ExitCode;

#[cfg(feature = "gui")]
fn main() -> ExitCode {
    wittymediaserver_tray::app::main()
}

#[cfg(not(feature = "gui"))]
fn main() -> ExitCode {
    eprintln!("This build of wittymediaserver-tray has no window code. Build it with `--features gui`.");
    ExitCode::from(2)
}
