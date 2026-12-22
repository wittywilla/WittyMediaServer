// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Looking after the server: the doctor, WittyDiagnoser, hardware checks, live statistics, pacing on small machines,
//! the legal pages and the commands that go with them.

pub mod appcontrol;
pub mod diagnoser;
pub mod doctor;
pub mod drive_health;
pub mod gpu;
pub mod hardware;
pub mod legal;
pub mod licenses;
pub mod logs_cmd;
pub mod machine;
pub mod metrics;
pub mod pace;
pub mod profiling;
pub mod service;
pub mod storage;
