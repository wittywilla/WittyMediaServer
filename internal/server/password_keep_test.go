// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"fmt"
	"testing"

	"github.com/wittywilla/wittymediaserver/internal/auth"
)

// Changing your password signs your other devices out and keeps the one you are on. The one
// kept was the first token the request named, not the one that signed it in: with an old token
// still sent beside a good cookie (an app that kept one, a browser extension), this device was
// signed out too.
func TestPasswordChangeKeepsTheSessionThatMadeIt(t *testing.T) {
	ts := newTestServer(t)
	u, tok := ts.user(t, "kim", auth.KindAdult, false, "")
	body := map[string]string{"password": "another long one 9", "current": "correct-horse-1"}
	w := ts.do(t, "PUT", fmt.Sprintf("/api/users/%d/password", u.ID), "an-old-token-that-signs-nobody-in", body, "Cookie", auth.CookieName+"="+tok)
	if w.Code != 200 {
		t.Fatalf("changing the password: %d %s", w.Code, w.Body)
	}
	if w := ts.do(t, "GET", "/api/me", "", nil, "Cookie", auth.CookieName+"="+tok); w.Code != 200 {
		t.Errorf("the device that changed the password was signed out: %d", w.Code)
	}
}
