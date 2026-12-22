// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"testing"

	"github.com/wittywilla/wittymediaserver/internal/modules/modtest"
)

func TestModuleReportsAreLimited(t *testing.T) {
	modtest.Need(t, "wittyplay")
	ts := newTestServer(t)
	ts.Modules = installedBundle(t, `export default 1`, `a{}`)
	_, tok := ts.user(t, "reader", "adult", false, "")
	limited := false
	for range 500 {
		w := ts.do(t, "POST", "/api/modules/wittycomics/failed", tok, map[string]string{"version": "0.2.0", "reason": "x"})
		if w.Code == 429 {
			limited = w.Header().Get("Retry-After") != ""
			break
		}
	}
	if !limited {
		t.Error("reports are never limited")
	}
}
