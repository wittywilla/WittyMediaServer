// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Starts the modules of the tests in the box, in the place of the server's own program.

fn main() {
    wms_sandbox::run_if_asked();
}
