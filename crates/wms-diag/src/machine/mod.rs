// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What this machine is and how it is doing: names, memory, processors, disks, file systems.
//!
//! * [`info`]: the machine information a support report needs (SYS-220).
//! * [`live`]: live readings, taken when asked, with speeds worked out from counters (SYS-218).
//! * [`fsinfo`]: which file system holds a folder and whether it is a network share (SYS-219).
//! * [`exec`]: running a small command-line tool with a time limit.

pub mod exec;
pub mod fsinfo;
pub mod info;
pub mod live;

pub use fsinfo::{FsInfo, FsKind, fs_info};
pub use info::{DiskSpace, Info, disk_at, disk_usage, free_bytes, read_info};
pub use live::{Reader, Sample};
