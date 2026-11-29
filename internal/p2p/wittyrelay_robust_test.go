// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package p2p

import (
	"context"
	"crypto/rand"
	"net"
	"strconv"
	"testing"
	"time"

	"github.com/libp2p/go-libp2p"
	"github.com/libp2p/go-libp2p/core/crypto"
)

// The owner's WittyRelay is optional. These tests say it is as dependable as the rest when it's
// there, and that nothing else waits on it or fails because of it when it isn't working.

// ownRelays is ownRelay for several relays.
func ownRelays(devs *devList, relays ...OwnRelay) nodeOpt {
	return func(c *NodeConfig) {
		ownRelay("", "", devs)(c)
		list := make([]OwnRelay, len(relays))
		for i, r := range relays {
			list[i] = OwnRelay{Addr: "wittyrelay://" + r.Addr, Key: r.Key}
		}
		c.OwnRelays = list
	}
}

// waitRelay waits for the i'th of the node's own relays to be in state.
func waitRelay(t *testing.T, n *Node, i int, state string) OwnRelayStatus {
	t.Helper()
	deadline := time.Now().Add(patience)
	for {
		st := n.Status()
		if i < len(st.OwnRelays) && st.OwnRelays[i].State == state {
			return st.OwnRelays[i]
		}
		if time.Now().After(deadline) {
			t.Fatalf("WittyRelay %d never became %q: %+v", i, state, st.OwnRelays)
		}
		time.Sleep(50 * time.Millisecond)
	}
}

func (f *fakeWittyRelay) counts() (regs, tries int) {
	f.mu.Lock()
	defer f.mu.Unlock()
	return f.regs, f.tries
}

// blackHole is an address that takes a connection and then says nothing, like a relay whose
// computer is up but whose program has hung, or a firewall that swallows what it doesn't like. A
// dial to it gives up only when its time runs out.
func blackHole(t *testing.T) string {
	t.Helper()
	ln, err := net.Listen("tcp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { ln.Close() })
	go func() {
		var held []net.Conn
		defer func() {
			for _, c := range held {
				c.Close()
			}
		}()
		for {
			c, err := ln.Accept()
			if err != nil {
				return
			}
			held = append(held, c)
		}
	}()
	return "/ip4/127.0.0.1/tcp/" + strconv.Itoa(ln.Addr().(*net.TCPAddr).Port) + "/p2p/" + testID(t, 9)
}

// A relay that doesn't answer holds up neither the owner's other relay, nor a device that an
// invite has just put on the list, nor the node's search for public relays.
func TestADeadRelayHoldsNobodyUp(t *testing.T) {
	const key = "the-key-0123456789"
	f, good := newFakeWittyRelay(t, key)
	devs := newDevList(testID(t, 2))
	n := startNode(t, 1, devs, ownRelays(devs, OwnRelay{Addr: blackHole(t)}, OwnRelay{Addr: good, Key: key}))

	waitRelay(t, n, 1, "ok")
	// The dead one is still being dialled (that gives up after 30 s), and nobody waits for it.
	if st := n.Status().OwnRelays[0]; st.State != "wait" {
		t.Fatalf("the relay that never answers: %+v", st)
	}
	select {
	case <-n.registered:
	default:
		t.Fatal("the search for public relays still waits for the relay that doesn't answer")
	}

	devs.set(testID(t, 3), true)
	ctx, cancel := context.WithTimeout(context.Background(), patience)
	defer cancel()
	if !n.RegisterNow(ctx) {
		t.Fatal("RegisterNow said no, though the relay that works took the list")
	}
	if !f.devices(n.Host().ID())[mustPeer(t, 3)] {
		t.Fatal("RegisterNow returned before the working relay had the new device")
	}
	if st := n.Status().OwnRelays[0]; st.State != "wait" {
		t.Fatalf("RegisterNow waited for the dead relay to give up: %+v", st)
	}

	// Once the dial gives up, the status says so.
	waitRelay(t, n, 0, "unreachable")
}

// A relay that restarts forgets every registration and place. The server hears the connection
// drop and registers again straight away, not at the next renewal five minutes later.
func TestARestartedRelayHearsFromTheServerAgain(t *testing.T) {
	const key = "the-key-0123456789"
	priv, _, err := crypto.GenerateEd25519Key(rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	f1, relay := newFakeWittyRelayWith(t, key, libp2p.Identity(priv), libp2p.ListenAddrStrings("/ip4/127.0.0.1/tcp/0"))
	listen := f1.Addrs()[0].String()
	devs := newDevList(testID(t, 2))
	n := startNode(t, 1, devs, ownRelay(relay, key, devs))
	waitOwnRelay(t, n, "ok")
	start := time.Now()

	f1.Close()
	var f2 *fakeWittyRelay
	for try := 0; ; try++ { // the same ID at the same address, knowing nothing
		if f2, _, err = tryFakeWittyRelay(t, key, libp2p.Identity(priv), libp2p.ListenAddrStrings(listen)); err == nil {
			break
		}
		if try == 50 {
			t.Fatalf("the relay couldn't listen at its address again: %v", err)
		}
		time.Sleep(100 * time.Millisecond)
	}

	deadline := time.Now().Add(patience)
	for !f2.devices(n.Host().ID())[mustPeer(t, 2)] {
		if time.Now().After(deadline) {
			t.Fatalf("the restarted relay never heard from the server again: %+v", n.Status().OwnRelays)
		}
		time.Sleep(50 * time.Millisecond)
	}
	if d := time.Since(start); d >= registerEvery {
		t.Fatalf("registered again only at the renewal: %v", d)
	}
	waitOwnRelay(t, n, "ok")
	deadline = time.Now().Add(patience)
	for {
		n.mu.Lock()
		held := len(n.ownCircuits[0])
		n.mu.Unlock()
		if held > 0 {
			break
		}
		if time.Now().After(deadline) {
			t.Fatal("registered again, but holds no place on the restarted relay")
		}
		time.Sleep(50 * time.Millisecond)
	}
}

// A relay that says busy says when to come back (WittyRelay 0.3.0's retryAfterSec). The server
// comes back then, not a minute later, and not sooner either when the list changes meanwhile.
func TestABusyRelaySaysWhenToComeBack(t *testing.T) {
	const key = "the-key-0123456789"
	f, relay := newFakeWittyRelay(t, key)
	f.busy, f.retryAfter = 1, 6
	devs := newDevList(testID(t, 2))
	n := startNode(t, 1, devs, ownRelay(relay, key, devs))
	waitOwnRelay(t, n, "refused")
	refused := time.Now()

	devs.set(testID(t, 3), true)
	n.DevicesChanged()
	time.Sleep(registerSettle + 500*time.Millisecond)
	if _, tries := f.counts(); tries != 1 && time.Since(refused) < 6*time.Second {
		t.Fatalf("asked a busy relay again before it said to: %d tries", tries)
	}

	waitOwnRelay(t, n, "ok")
	if d := time.Since(refused); d > 40*time.Second {
		t.Fatalf("came back to the busy relay after %v; it said 6 s", d)
	}
	if !f.devices(n.Host().ID())[mustPeer(t, 3)] {
		t.Fatal("the list the relay took lacks the device listed while it was busy")
	}
}

// Only a person can put a wrong access key right, so it isn't tried on every change of the list,
// which only uses up the relay's patience. The owner's other relay carries on, and RegisterNow
// answers from it.
func TestAWrongAccessKeyIsNotTriedOverAndOver(t *testing.T) {
	bad, badAddr := newFakeWittyRelay(t, "the-key-0123456789")
	good, goodAddr := newFakeWittyRelay(t, "another-key-0123456789")
	devs := newDevList(testID(t, 2))
	n := startNode(t, 1, devs, ownRelays(devs,
		OwnRelay{Addr: badAddr, Key: "not-the-key-0000000"}, OwnRelay{Addr: goodAddr, Key: "another-key-0123456789"}))
	waitRelay(t, n, 0, "refused")
	waitRelay(t, n, 1, "ok")
	_, before := bad.counts()

	for id := byte(3); id < 6; id++ {
		devs.set(testID(t, id), true)
		ctx, cancel := context.WithTimeout(context.Background(), patience)
		ok := n.RegisterNow(ctx)
		cancel()
		if !ok {
			t.Fatal("RegisterNow said no, though the other relay took the list")
		}
		if !good.devices(n.Host().ID())[mustPeer(t, id)] {
			t.Fatal("the relay with the right key didn't get the new device")
		}
	}
	n.DevicesChanged()
	time.Sleep(registerSettle + time.Second)
	if _, after := bad.counts(); after != before {
		t.Fatalf("the relay that refused the key was asked %d more times", after-before)
	}
	if st := n.Status().OwnRelays[0]; st.State != "refused" || st.Error == "" {
		t.Fatalf("%+v", st)
	}
}

func TestRegistrationWaits(t *testing.T) {
	for _, c := range []struct{ after, want time.Duration }{
		{0, registerRetry}, {-time.Second, registerRetry}, {time.Second, 5 * time.Second},
		{30 * time.Second, 30 * time.Second}, {time.Hour, 10 * time.Minute},
	} {
		if got := retryWait(c.after); got != c.want {
			t.Errorf("retryWait(%v) = %v, want %v", c.after, got, c.want)
		}
	}
	var n Node
	g := newRelayReg()
	var got []time.Duration
	for range 7 {
		got = append(got, n.nextTry(g, regResult{reason: "unreachable"}))
	}
	want := []time.Duration{10 * time.Second, 20 * time.Second, 40 * time.Second, 80 * time.Second, 160 * time.Second, registerEvery, registerEvery}
	for i := range want {
		if got[i] != want[i] {
			t.Fatalf("unreachable, try after try: %v", got)
		}
	}
	if d := n.nextTry(g, regResult{ok: true}); d != registerEvery || g.wait != 0 {
		t.Fatalf("after it took: %v, wait %v", d, g.wait)
	}
	if d := n.nextTry(g, regResult{reason: "unreachable"}); d != unreachableFirst {
		t.Fatalf("unreachable again after it took: %v", d)
	}
	if d := n.nextTry(g, regResult{reason: "key"}); d != registerEvery {
		t.Fatalf("a wrong key: %v", d)
	}
}
