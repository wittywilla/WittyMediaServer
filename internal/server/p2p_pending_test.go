// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"encoding/hex"
	"net/netip"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/libp2p/go-libp2p/core/peer"

	"github.com/wittywilla/wittymediaserver/internal/auth"
	"github.com/wittywilla/wittymediaserver/internal/backup"
	"github.com/wittywilla/wittymediaserver/internal/p2p"
)

// restartPairing forgets every open invite and code in memory, as stopping the
// server does, and starts again from what was saved.
func restartPairing(t *testing.T, ts *testServer) {
	t.Helper()
	ts.p2p.invites.mu.Lock()
	ts.p2p.invites.open = nil
	ts.p2p.invites.mu.Unlock()
	ts.connect.mu.Lock()
	ts.connect.open = nil
	ts.connect.mu.Unlock()
	ts.p2pForgetSavedJoins()
	ts.p2p.pending.jmu.Lock()
	ts.p2p.pending.codesBefore = nil
	ts.p2p.pending.jmu.Unlock()
	ts.p2pLoadPending(context.Background())
}

var testFrom = netip.MustParseAddr("198.51.100.7")

// Invite links outlive a restart (#683, #692): one shown before it puts a
// device on the list after it, and its enrol key is on the relay list again.
// Codes don't: a code, or the keys made from it, is never written down. A
// device typing one is told the server restarted, and the person who showed it
// is told so too, for their screen to show a new one. What is saved holds no
// secret, no code and no working sign-in.
func TestInvitesOutliveARestartAndCodesSaySo(t *testing.T) {
	var relayList func() []string
	ts, admin := p2pServer(t, func(c *p2p.NodeConfig) { relayList = c.DeviceIDs })
	_, kate := ts.user(t, "kate", "adult", false, "")

	w := ts.do(t, "POST", "/api/p2p/invite", admin, map[string]any{"password": "correct-horse-1"})
	if w.Code != 200 {
		t.Fatalf("%d %s", w.Code, w.Body)
	}
	inv, _ := p2p.ParseInvite(decode[map[string]any](t, w)["link"].(string))
	enrolID, _ := p2p.EnrolID(inv.Secret)
	o := makeOffer(t, ts, kate, nil)
	link, _ := p2p.ParseInvite(o.Link)
	d := newCodeDevice(t, o.Code)
	if st := decode[map[string]any](t, ts.do(t, "GET", "/api/connect/offer", kate, nil)); st["open"] != true || st["restarted"] != false {
		t.Fatalf("an open code: %v", st)
	}

	saved := ts.DB.GetSetting(context.Background(), p2pPendingKey, "")
	cleanCode, _ := p2p.CleanJoinCode(o.Code)
	findHex, _, _ := p2p.JoinKeysOf(o.Code)
	for _, secret := range []string{inv.Secret, link.Secret, o.Code, cleanCode, hex.EncodeToString(d.find), hex.EncodeToString(d.proof), findHex, admin, kate} {
		if secret != "" && strings.Contains(saved, secret) {
			t.Fatalf("what is saved for a restart holds a secret, a code, a code's key or a sign-in: %q in %s", secret, saved)
		}
	}

	restartPairing(t, ts)
	if !slices.Contains(relayList(), enrolID) || !slices.Contains(relayList(), func() string { id, _ := p2p.EnrolID(link.Secret); return id }()) {
		t.Fatal("after a restart, the open invites' enrol keys aren't on the relay list")
	}
	// The code is gone, and says why: to the device typing it, and to the person who showed it.
	code, a := d.hello(t, ts)
	if code != 404 || a.Reason != "restarted" || a.Proof != "" {
		t.Fatalf("a code from before a restart: %d %+v", code, a)
	}
	if st := decode[map[string]any](t, ts.do(t, "GET", "/api/connect/offer", kate, nil)); st["open"] != false || st["restarted"] != true {
		t.Fatalf("the person whose code a restart ended: %v", st)
	}
	if st := decode[map[string]any](t, ts.do(t, "GET", "/api/connect/offer", admin, nil)); st["restarted"] != false {
		t.Fatalf("someone who had no code open: %v", st)
	}
	// The invite made before the restart, used after it.
	got, err := p2pApp(t, ts, 4).Enrol(context.Background(), inv.Secret, "Phone", "Android")
	if err != nil || !got.OK || len(got.Code) != 6 {
		t.Fatalf("an invite made before a restart, used after it: %+v %v", got, err)
	}
	// The link beside the ended code still works: its QR code still on the screen is good until it runs out.
	if r := ts.p2pEnrol(context.Background(), testP2PID(t, 7), p2p.EnrolRequest{V: 1, Secret: link.Secret}, testFrom); !r.OK {
		t.Fatalf("the link beside a code a restart ended: %+v", r)
	}
	// Used invites stay used across a restart, for any other device.
	restartPairing(t, ts)
	if r := ts.p2pEnrol(context.Background(), testP2PID(t, 8), p2p.EnrolRequest{V: 1, Secret: inv.Secret}, testFrom); r.OK || r.Reason != "used" {
		t.Fatalf("a used invite after a restart: %+v", r)
	}
	// A new code after the restart: the screen is told it is open again.
	makeOffer(t, ts, kate, nil)
	if st := decode[map[string]any](t, ts.do(t, "GET", "/api/connect/offer", kate, nil)); st["open"] != true || st["restarted"] != false {
		t.Fatalf("a new code after the restart: %v", st)
	}

	// The link beside a code that was used is used after a restart too: one way in.
	o = makeOffer(t, ts, kate, nil)
	link, _ = p2p.ParseInvite(o.Link)
	d = newCodeDevice(t, o.Code)
	_, a = d.hello(t, ts)
	if code, out := d.answer(t, ts, a, d.proof); code != 200 {
		t.Fatalf("the code: %d %v", code, out)
	}
	restartPairing(t, ts)
	if r := ts.p2pEnrol(context.Background(), testP2PID(t, 9), p2p.EnrolRequest{V: 1, Secret: link.Secret}, testFrom); r.OK || r.Reason != "used" {
		t.Fatalf("the link beside a used code, after a restart: %+v", r)
	}

	// Signing out still ends an invite, after a restart too.
	o = makeOffer(t, ts, kate, nil)
	link, _ = p2p.ParseInvite(o.Link)
	restartPairing(t, ts)
	ts.Auth.Logout(context.Background(), kate)
	if r := ts.p2pEnrol(context.Background(), testP2PID(t, 10), p2p.EnrolRequest{V: 1, Secret: link.Secret}, testFrom); r.OK {
		t.Fatalf("an invite whose maker signed out, after a restart: %+v", r)
	}
}

// The device an invite put on the list may show it again (its answer was lost
// on the way) and is answered again, a few times; any other device is told it
// was used.
func TestAnInviteAnswersItsOwnDeviceAgain(t *testing.T) {
	ts, admin := p2pServer(t, nil)
	w := ts.do(t, "POST", "/api/p2p/invite", admin, map[string]any{"password": "correct-horse-1"})
	inv, _ := p2p.ParseInvite(decode[map[string]any](t, w)["link"].(string))
	dev := testP2PID(t, 4)
	for i := 0; i <= p2pMaxReshows; i++ {
		r := ts.p2pEnrol(context.Background(), dev, p2p.EnrolRequest{V: 1, Secret: inv.Secret, Name: "Phone"}, testFrom)
		if !r.OK || len(r.Code) != 6 {
			t.Fatalf("showing it the %d time: %+v", i+1, r)
		}
	}
	if r := ts.p2pEnrol(context.Background(), dev, p2p.EnrolRequest{V: 1, Secret: inv.Secret}, testFrom); r.OK {
		t.Fatal("an invite answered its device without end")
	}
	if r := ts.p2pEnrol(context.Background(), testP2PID(t, 5), p2p.EnrolRequest{V: 1, Secret: inv.Secret}, testFrom); r.OK || r.Reason != "used" {
		t.Fatalf("another device with a used invite: %+v", r)
	}
	if n := len(ts.p2p.devices.list()); n != 1 {
		t.Fatalf("%d devices listed", n)
	}
}

// What could still refuse a device is asked before the invite is used: a
// refused device leaves it good for the next.
func TestAnInviteIsSpentOnlyOnADeviceItTakes(t *testing.T) {
	ts, admin := p2pServer(t, nil)
	_, kate := ts.user(t, "kate", "adult", false, "")
	katesID := userIDOf(t, ts, kate)
	taken := testP2PID(t, 6)
	if _, err := ts.p2pAddDevice(context.Background(), katesID, taken, "Kate's phone", "android", "signed-in"); err != nil {
		t.Fatal(err)
	}
	w := ts.do(t, "POST", "/api/p2p/invite", admin, map[string]any{"password": "correct-horse-1"})
	inv, _ := p2p.ParseInvite(decode[map[string]any](t, w)["link"].(string))
	// Kate's device can't go on the owner's list...
	if r := ts.p2pEnrol(context.Background(), taken, p2p.EnrolRequest{V: 1, Secret: inv.Secret}, testFrom); r.OK || r.Reason != "refused" {
		t.Fatalf("a device on another account's list: %+v", r)
	}
	// ... and the invite is still good for one that can.
	if r := ts.p2pEnrol(context.Background(), testP2PID(t, 7), p2p.EnrolRequest{V: 1, Secret: inv.Secret}, testFrom); !r.OK {
		t.Fatalf("the invite after a device it couldn't take: %+v", r)
	}
}

// Two devices joining by two invites from the same person each keep the
// sign-in code they were given: the second doesn't end the first's.
func TestTwoDevicesKeepTheirSignInCodes(t *testing.T) {
	ts, admin := p2pServer(t, nil)
	var codes []string
	for i, seed := range []byte{4, 5} {
		w := ts.do(t, "POST", "/api/p2p/invite", admin, map[string]any{"password": "correct-horse-1"})
		inv, _ := p2p.ParseInvite(decode[map[string]any](t, w)["link"].(string))
		r := ts.p2pEnrol(context.Background(), testP2PID(t, seed), p2p.EnrolRequest{V: 1, Secret: inv.Secret}, testFrom)
		if !r.OK || r.Code == "" {
			t.Fatalf("device %d: %+v", i, r)
		}
		codes = append(codes, r.Code)
	}
	for i, c := range codes {
		if w := ts.do(t, "POST", "/api/pair/redeem", "", map[string]any{"code": c, "device": "Phone"}); w.Code != 200 {
			t.Fatalf("device %d's sign-in code: %d %s", i, w.Code, w.Body)
		}
	}
}

// A code a TV showed, typed into the server, still finds it after peer-to-peer
// connections start again (a change of settings): the new node is offered it
// from memory. It is never written down.
func TestP2PJoinCodeOutlivesANodeRestart(t *testing.T) {
	book := p2pBook(t)
	ts, _ := p2pServer(t, func(c *p2p.NodeConfig) {
		c.Layers.DHT = true
		c.Bootstrap = []peer.AddrInfo{book}
	})
	_, kate := ts.user(t, "kate", "adult", false, "")
	code, _ := p2p.NewJoinCode()
	if w := ts.do(t, "POST", "/api/p2p/join", kate, map[string]any{"code": code}); w.Code != 200 {
		t.Fatalf("%d %s", w.Code, w.Body)
	}
	find, _, _ := p2p.JoinKeysOf(code)
	if saved := ts.DB.GetSetting(context.Background(), p2pPendingKey, ""); strings.Contains(saved, find) || strings.Contains(saved, code) {
		t.Fatalf("a code typed in was written down: %s", saved)
	}
	ts.StopP2P()
	ts.StartP2P(context.Background(), ts.h)
	node := ts.p2pNode()
	if node == nil {
		t.Fatal("no node after starting again")
	}
	if !node.JoinWaiting(find) {
		t.Fatal("the new node isn't waiting for the code typed in before it started")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 90*time.Second)
	defer cancel()
	res, err := p2p.Join(ctx, p2p.JoinConfig{Seed: p2pSeedFor(2), Code: code, Name: "Living room", Platform: "tvOS", Local: true,
		Bootstrap: []peer.AddrInfo{book}, Listen: p2pLoopback, Every: 100 * time.Millisecond})
	if err != nil || !res.OK || res.ServerID != node.ID() || len(res.Code) != 6 {
		t.Fatalf("the TV joining after the node started again: %+v %v", res, err)
	}
}

// An invite and a Connect a device code carry the last 8 characters of the server's connection ID, to
// compare by eye with what a device says it is looking for (#710).
func TestAnInviteShowsTheServersIDEnding(t *testing.T) {
	ts, admin := p2pServer(t, nil)
	id := ts.p2pNode().ID()
	w := ts.do(t, "POST", "/api/p2p/invite", admin, map[string]any{"password": "correct-horse-1"})
	if got := decode[map[string]any](t, w)["idEnding"]; got != id[len(id)-8:] {
		t.Fatalf("invite: %v, the ID is %s", got, id)
	}
	w = ts.do(t, "POST", "/api/connect/offer", admin, map[string]any{"password": "correct-horse-1"})
	if got := decode[map[string]any](t, w)["idEnding"]; got != id[len(id)-8:] {
		t.Fatalf("Connect a device: %v, the ID is %s", got, id)
	}
}

// Removing an account ends the invites and Connect a device codes made for it. Account IDs are used
// again, so one left open would sign its device in to the next account made, here an administrator.
func TestARemovedAccountsInvitesEndWithIt(t *testing.T) {
	ts, admin := p2pServer(t, nil)
	kid, _ := ts.user(t, "kid", "kids", false, "")
	w := ts.do(t, "POST", "/api/p2p/invite", admin, map[string]any{"userId": kid.ID, "password": "correct-horse-1"})
	if w.Code != 200 {
		t.Fatalf("invite for the profile: %d %s", w.Code, w.Body)
	}
	inv, _ := p2p.ParseInvite(decode[map[string]any](t, w)["link"].(string))
	w = ts.do(t, "POST", "/api/connect/offer", admin, map[string]any{"userId": kid.ID, "password": "correct-horse-1"})
	if w.Code != 200 {
		t.Fatalf("Connect a device for the profile: %d %s", w.Code, w.Body)
	}
	offer := decode[map[string]any](t, w)

	if w := ts.do(t, "DELETE", "/api/users/"+itoa64(kid.ID), admin, map[string]any{"current": "correct-horse-1"}); w.Code != 200 {
		t.Fatalf("removing the profile: %d %s", w.Code, w.Body)
	}
	next, _ := ts.user(t, "eve", "adult", true, "")
	t.Logf("the removed profile was %d, the next account is %d", kid.ID, next.ID)
	// Nor does it come back from what is saved for a restart.
	restartPairing(t, ts)

	if r := ts.p2pEnrol(context.Background(), testP2PID(t, 21), p2p.EnrolRequest{V: 1, Secret: inv.Secret}, testFrom); r.OK {
		t.Fatalf("a removed account's invite still put a device on the list: %+v", r)
	}
	if code, _ := newCodeDevice(t, offer["code"].(string)).hello(t, ts); code != 404 {
		t.Fatalf("a removed account's code still answers: %d", code)
	}
	if n := len(ts.p2p.devices.list()); n != 0 {
		t.Fatalf("%d devices listed", n)
	}
}

// Who an invite signs its device in as is asked again when it is used, not only when it was made:
// within its fifteen minutes the profile may have become an adult's or an administrator's, or its
// maker may have lost the right to manage Kids profiles.
func TestAnInviteAsksAgainWhoItIsFor(t *testing.T) {
	ts, _ := p2pServer(t, nil)
	ctx := context.Background()
	_, kate := ts.user(t, "kate", "adult", false, "")
	kid, _ := ts.user(t, "kid", "kids", false, "")
	seed := byte(40)
	invite := func() string {
		t.Helper()
		w := ts.do(t, "POST", "/api/p2p/invite", kate, map[string]any{"userId": kid.ID, "password": "correct-horse-1"})
		if w.Code != 200 {
			t.Fatalf("kate's invite for the Kids profile: %d %s", w.Code, w.Body)
		}
		inv, _ := p2p.ParseInvite(decode[map[string]any](t, w)["link"].(string))
		return inv.Secret
	}
	enrol := func(secret string) p2p.EnrolResponse {
		seed++
		return ts.p2pEnrol(ctx, testP2PID(t, seed), p2p.EnrolRequest{V: 1, Secret: secret}, testFrom)
	}
	set := func(q string, args ...any) {
		t.Helper()
		if _, err := ts.DB.ExecContext(ctx, q, args...); err != nil {
			t.Fatal(err)
		}
	}

	if r := enrol(invite()); !r.OK {
		t.Fatalf("nothing changed: %+v", r)
	}
	for _, c := range []struct {
		what         string
		change, undo func()
	}{
		{"the profile became an adult's",
			func() { set(`UPDATE users SET kind = 'adult' WHERE id = ?`, kid.ID) },
			func() { set(`UPDATE users SET kind = 'kids' WHERE id = ?`, kid.ID) }},
		{"the profile became an administrator's",
			func() { set(`UPDATE users SET is_admin = 1 WHERE id = ?`, kid.ID) },
			func() { set(`UPDATE users SET is_admin = 0 WHERE id = ?`, kid.ID) }},
		{"Kids profiles are managed by administrators only now",
			func() { set(`INSERT OR REPLACE INTO settings(key, value) VALUES('kidsManagedBy', 'admins')`) },
			func() { set(`DELETE FROM settings WHERE key = 'kidsManagedBy'`) }},
	} {
		secret := invite()
		c.change()
		if r := enrol(secret); r.OK {
			t.Errorf("%s, and the invite still signed a device in as it: %+v", c.what, r)
		}
		c.undo()
		// Refused, not spent: put back as it was, it is good again.
		if r := enrol(secret); !r.OK {
			t.Errorf("%s and back: the invite was spent by the refusal: %+v", c.what, r)
		}
	}
}

// A device an invite added that never made a request is waiting, not connected, and after an hour it
// is taken off the list, its relay listing and sign-ins with it (#713). One that connected, and one
// added while signed in at home, stay.
func TestADeviceThatNeverConnectedExpires(t *testing.T) {
	ts, admin := p2pServer(t, nil)
	ctx := context.Background()
	me := userIDOf(t, ts, admin)
	never, came, home := testP2PID(t, 11), testP2PID(t, 12), testP2PID(t, 13)
	for _, d := range []struct{ id, how string }{{never, "invite"}, {came, "invite"}, {home, "signed-in"}} {
		if _, err := ts.p2pAddDevice(ctx, me, d.id, "A phone", "android", d.how); err != nil {
			t.Fatal(err)
		}
	}
	ts.p2p.devices.Seen(came, "direct")

	for _, d := range ts.p2pDeviceViews(ctx, &auth.User{ID: me}, false) {
		if d.ID == never && (!d.Pending || d.Connected) {
			t.Fatalf("a device that never connected: %+v", d)
		}
	}
	if n := ts.p2pExpireWaiting(ctx, time.Now().Add(p2pWaitingTTL-time.Minute)); n != 0 {
		t.Fatalf("%d taken off before the hour was up", n)
	}
	if n := ts.p2pExpireWaiting(ctx, time.Now().Add(p2pWaitingTTL+time.Minute)); n != 1 {
		t.Fatalf("%d taken off after the hour", n)
	}
	if _, ok := ts.p2p.devices.get(never); ok {
		t.Fatal("the device that never connected is still listed")
	}
	var rows int
	if err := ts.DB.QueryRowContext(ctx, `SELECT COUNT(*) FROM p2p_devices WHERE id = ?`, never).Scan(&rows); err != nil || rows != 0 {
		t.Fatalf("still in the database: %d %v", rows, err)
	}
	for _, id := range []string{came, home} {
		if _, ok := ts.p2p.devices.get(id); !ok {
			t.Fatalf("%s was taken off too", p2p.ShortID(id))
		}
	}
}

// A restore that replaces the accounts and keeps this server's settings brings back the saved list of
// open invites (p2pPending is a setting) beside accounts whose numbers may now be other people's. Such
// an invite is still refused: the restore ends every sign-in, and an invite is used only while the
// sign-in that made it lasts. This checks that end to end, with a real backup, restore and start.
func TestARestoreOfAccountsLeavesNoInviteForSomeoneElse(t *testing.T) {
	ts, admin := p2pServer(t, nil)
	ctx := context.Background()
	dir := ts.Cfg.DataDir
	eve, _ := ts.user(t, "eve", "adult", true, "") // number 2 in the backup: an administrator
	f := ts.backupFolders()
	out, _, err := backup.Create(ctx, backup.Options{Folders: f, Output: filepath.Join(t.TempDir(), "accounts.zip"), Parts: []string{backup.PartUsers}, LiveDB: ts.DB.DB,
		Password: "a-backup-password-1", SecretSettings: BackupSecretSettings(), ScrubSettings: BackupScrubSettings(), ServerVersion: "test"})
	if err != nil {
		t.Fatal(err)
	}

	// Since then: eve was removed, and a kids profile took her number, with an invite open for it.
	if w := ts.do(t, "DELETE", "/api/users/"+itoa64(eve.ID), admin, map[string]any{"current": "correct-horse-1"}); w.Code != 200 {
		t.Fatalf("removing eve: %d %s", w.Code, w.Body)
	}
	kid, _ := ts.user(t, "kid", "kids", false, "")
	if kid.ID != eve.ID {
		t.Skipf("the kids profile got number %d, not eve's %d: nothing to mix up", kid.ID, eve.ID)
	}
	w := ts.do(t, "POST", "/api/p2p/invite", admin, map[string]any{"userId": kid.ID, "password": "correct-horse-1"})
	if w.Code != 200 {
		t.Fatalf("invite for the profile: %d %s", w.Code, w.Body)
	}
	inv, _ := p2p.ParseInvite(decode[map[string]any](t, w)["link"].(string))
	if ts.DB.GetSetting(ctx, p2pPendingKey, "") == "" {
		t.Fatal("the open invite wasn't saved")
	}

	// Restore the accounts only, as the next start does it.
	in, err := backup.Inspect(ctx, out, "a-backup-password-1", f, nil)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := in.Stage(ctx, f, backup.StageOptions{Parts: []string{backup.PartUsers}, LiveDB: ts.DB.DB}); err != nil {
		in.Close()
		t.Fatal(err)
	}
	in.Close()
	ts.StopP2P()
	ts.Close()
	ts.DB.Close()
	if r := backup.Apply(f); r == nil || !r.OK {
		t.Fatalf("restoring: %+v", r)
	}

	again := newTestServerAt(t, dir, ts.Tools)
	u, err := again.Auth.User(ctx, eve.ID)
	if err != nil || u.Name != "eve" || !u.IsAdmin {
		t.Fatalf("after the restore, number %d should be eve, an administrator: %+v %v", eve.ID, u, err)
	}
	if again.DB.GetSetting(ctx, p2pPendingKey, "") == "" {
		t.Fatal("the saved invites didn't come through the restore: this test no longer tests anything")
	}
	again.p2pLoadPending(ctx)
	if r := again.p2pEnrol(ctx, testP2PID(t, 31), p2p.EnrolRequest{V: 1, Secret: inv.Secret}, testFrom); r.OK {
		t.Fatalf("an invite made for the kids profile signed a device in as eve: %+v", r)
	}
	if again.p2p.devices.ensure(ctx, again.Server) == nil && len(again.p2p.devices.list()) != 0 {
		t.Fatalf("%d devices listed", len(again.p2p.devices.list()))
	}
}
