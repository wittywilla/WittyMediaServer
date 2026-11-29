// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package backup

import "syscall"

// crossDeviceErrno is what a rename to another drive fails with (ERROR_NOT_SAME_DEVICE).
const crossDeviceErrno = syscall.Errno(17)
