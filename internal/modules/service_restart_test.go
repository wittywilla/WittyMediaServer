// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package modules

import (
	"errors"
	"strings"
	"testing"
	"time"

	"github.com/wittywilla/wittymodule"
)

// A module's service that dies in the middle of a page's call is started again the whole way,
// with where its host API is: before, the call path started a bare process that answered every
// source with "this server has no host API".
func TestAServiceKilledMidCallIsStartedTheWholeWayAgain(t *testing.T) {
	w := newWorld(t)
	w.publish("0.4.0", manifestJSON("0.4.0", "0.4.0", "0.5.x", API, "service", "slow-items"))
	m := w.manager()
	defer m.Close()
	m.SetHost("http://127.0.0.1:9")
	check(t, m)
	installWait(t, m)
	req := map[string]any{"source": map[string]any{"type": "wittyphotos.picks"}, "limit": 12}
	ask := func() (string, error) {
		var got struct {
			Items []struct{ Title string } `json:"items"`
		}
		_, err, handled := m.serviceCall("wittyphotos", "sdui.items", req, &got)
		if !handled {
			return "", errors.New("the module isn't running")
		}
		if err != nil || len(got.Items) == 0 {
			return "", err
		}
		return got.Items[0].Title, nil
	}
	if title, err := ask(); err != nil || !strings.HasPrefix(title, "host http://127.0.0.1:9") {
		t.Fatalf("first: %q %v", title, err)
	}
	// Killed while it answers.
	m.svcMu.Lock()
	s := m.services["wittyphotos"]
	m.svcMu.Unlock()
	if s == nil {
		t.Fatal("no service running")
	}
	s.a.p.mu.Lock()
	proc := s.a.p.cmd.Process
	s.a.p.mu.Unlock()
	time.AfterFunc(300*time.Millisecond, func() { _ = proc.Kill() })
	if _, err := ask(); err == nil {
		t.Fatal("a call whose helper was killed under it should fail")
	}
	// The next one starts it again, the whole way.
	for i := range 3 {
		title, err := ask()
		if err != nil || !strings.HasPrefix(title, "host http://127.0.0.1:9") {
			t.Fatalf("after the restart (%d): %q %v", i, title, err)
		}
	}
}

// A service whose process has gone is not started again bare by a call or by the check that it's
// there: errHelperGone, and the owner starts it.
func TestAGoneServiceHelperIsNotStartedBare(t *testing.T) {
	p := &proc{once: true, ran: true}
	if _, err := p.Call("sdui.items", nil, nil); err != errHelperGone {
		t.Fatalf("a call: %v", err)
	}
	if _, err := p.Stream("stream", nil, nil); err != errHelperGone {
		t.Fatalf("a stream: %v", err)
	}
}

// A helper that dies says why on stderr, and that reaches the log, however it ended: before,
// Wait could close the pipe before its last lines were read.
func TestAHelpersLastWordsAreLogged(t *testing.T) {
	logs := &syncBuffer{}
	w := newWorld(t)
	w.logs = logs
	w.publish("0.2.0", manifestJSON("0.2.0", "0.4.0", "0.5.x", MinAPI, "say-and-crash"))
	m := w.manager()
	defer m.Close()
	check(t, m)
	installWait(t, m)
	a := m.Attach("wittyphotos", 0)
	if a == nil {
		t.Fatal("no helper")
	}
	defer a.Close()
	_, err := a.Call("read", nil, nil)
	if err == nil || !strings.Contains(err.Error(), "title table is shorter") {
		t.Errorf("the call's error doesn't say why: %v", err)
	}
	if got := logs.String(); !strings.Contains(got, "title table is shorter") || !strings.Contains(got, "process ended") {
		t.Errorf("the log doesn't say why it ended:\n%s", got)
	}
}

// The published wittymodule a server is built with must never be ahead of the API this
// server says it speaks, or a module built for it would be taken that this server doesn't know.
func TestServerAPIIsAtLeastWittyModules(t *testing.T) {
	if wittymodule.API > API {
		t.Fatalf("wittymodule speaks %d and this server %d: raise API here, with what it adds", wittymodule.API, API)
	}
}

func settled(t *testing.T, m *Manager) Status {
	t.Helper()
	for deadline := time.Now().Add(2 * time.Minute); time.Now().Before(deadline); time.Sleep(10 * time.Millisecond) {
		if s := one(t, m); s.Phase == PhaseIdle || s.Phase == PhaseFailed {
			return s
		}
	}
	t.Fatal("never finished")
	return Status{}
}

// A helper that answers one call and leaves isn't failing: the next call starts a new one
// and nothing is counted against the version.
func TestAHelperThatLeavesAfterACallIsStartedAgain(t *testing.T) {
	w := newWorld(t)
	w.publish("0.4.0", manifestJSON("0.4.0", "0.4.0", "0.5.x", API, "one-call"))
	m := w.manager()
	defer m.Close()
	check(t, m)
	if s := installWait(t, m); s.Version != "0.4.0" {
		t.Fatalf("%+v", s)
	}
	for i := range 4 {
		if err := picture(m); err != nil {
			t.Fatalf("call %d: %v", i, err)
		}
		time.Sleep(300 * time.Millisecond) // it has left by now
	}
	if s := one(t, m); s.LastFail != "" || s.Version != "0.4.0" {
		t.Fatalf("counted as failing: %+v", s)
	}
}

// A module taken off while its helper runs loses its downloaded versions all the same, and can be
// added and installed again: the helper is stopped first, since Windows won't delete a running
// program, and a version folder left behind would make the next install of it fail.
func TestRemovingAModuleWhoseHelperRuns(t *testing.T) {
	w := newWorld(t)
	w.publish("0.4.0", manifestJSON("0.4.0", "0.4.0", "0.5.x", API))
	m := w.manager()
	defer m.Close()
	check(t, m)
	if s := installWait(t, m); s.Version != "0.4.0" {
		t.Fatalf("%+v", s)
	}
	if err := picture(m); err != nil { // its helper runs from now on
		t.Fatal(err)
	}
	if err := m.RemoveModule("wittyphotos", nil); err != nil {
		t.Fatal(err)
	}
	if w.installed("0.4.0") {
		t.Fatal("its version's folder is still there")
	}
	if err := m.AddModule("wittyphotos"); err != nil {
		t.Fatal(err)
	}
	check(t, m)
	if s := installWait(t, m); s.Version != "0.4.0" || s.Error != "" {
		t.Fatalf("installing it again: %+v", s)
	}
	if err := picture(m); err != nil {
		t.Fatalf("after installing it again: %v", err)
	}
}

// picture asks the fake helper for its picture, which starts it if it isn't running.
func picture(m *Manager) error {
	blob, err, handled := m.call("wittyphotos", "sdui.image", map[string]string{"name": "g.png"}, nil)
	switch {
	case !handled:
		return errors.New("the module isn't running")
	case err == nil && len(blob) == 0:
		return errors.New("no picture")
	}
	return err
}
