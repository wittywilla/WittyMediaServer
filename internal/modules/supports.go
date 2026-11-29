// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package modules

import "github.com/wittywilla/wittymodule"

// supports checks a manifest against this server exactly as it says: its module API (API 6 only)
// and its range, read as written. A version made for an older server doesn't fit, and nothing
// widens its range: it needs an update.
func supports(man *wittymodule.Manifest, server string) error {
	return man.Supports(server, MinAPI, API)
}

// madeForOlder: a version made for an older server than this one, by its module API or by a range
// that stops before this server. It is turned off until it is updated (its data stays), it is never
// offered, and no override runs it.
func madeForOlder(man *wittymodule.Manifest, server string) bool {
	if man == nil || !wittymodule.Valid(server) {
		return false
	}
	if man.API < MinAPI {
		return true
	}
	return wittymodule.Valid(man.MinServer) && wittymodule.Compare(man.MinServer, server) <= 0 && !wittymodule.Supported(server, man.MaxServer)
}
