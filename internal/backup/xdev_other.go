// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//go:build !windows

package backup

import "syscall"

// crossDeviceErrno is what a rename to another file system fails with.
const crossDeviceErrno = syscall.EXDEV
