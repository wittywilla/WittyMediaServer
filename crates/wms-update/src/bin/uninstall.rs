// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `wittymediaserver-uninstall`: removes WittyMediaServer from this computer. It takes the same options as
//! `wittymediaserver --uninstall`, and asks in plain words at the terminal when an answer is missing. `--dry-run`
//! prints the plan; `--unattended` and the worker form run without asking.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let stdin = std::io::stdin();
    let code = wms_update::uninstall::run_cli(&args, &mut stdin.lock(), &mut std::io::stdout());
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
