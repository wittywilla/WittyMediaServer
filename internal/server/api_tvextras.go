// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"net/http"
	"time"
)

// GET /api/time: the server's clock, in milliseconds. Players time a few of these to work out
// how far their own clock is off, so everyone on a channel can keep to the same moment (live
// sync). TVs' clocks are often wrong.
func (s *Server) handleServerTime(w http.ResponseWriter, r *http.Request) {
	w.Header().Set("Cache-Control", "no-store")
	writeJSON(w, 200, map[string]int64{"now": time.Now().UnixMilli()})
}
