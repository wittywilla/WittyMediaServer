// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"os"
	"testing"

	"github.com/wittywilla/wittymediaserver/internal/auth"
)

// TestMain makes password hashes cheap for this test program: nearly every test makes accounts,
// and at bcrypt's real cost hashing is most of the package's time, many times more under the race
// detector. internal/auth's own tests keep the real cost (cost_test.go). Tests that make accounts
// directly count as set up (setupDoneByAccounts).
func TestMain(m *testing.M) {
	if os.Getenv(fakeDemucsEnv) != "" {
		fakeDemucsWorker() // this program, started as the installed Demucs by a test (karaoke_worker_test.go)
		return
	}
	auth.QuickHashesForTests()
	// Accounts made without going through setup count as set up, as before database step 44.
	setupDoneByAccounts = true
	// Test nodes listen on this machine only, so the port they are given is tried there too: a
	// socket on every network card makes Windows ask about the test program at each run.
	p2pProbeHost = "127.0.0.1"
	os.Exit(m.Run())
}
