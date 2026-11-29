// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package p2p

import (
	"net"
	"strconv"
	"testing"
	"time"
)

// A device whose remembered addresses are stale (the server moved, or its router changed the port)
// and that knows the owner's WittyRelay reaches the server within the first stage of connecting,
// through the relay, rather than once the stale addresses have given up, and the address book has
// been searched (#811). The stale address here takes the connection and then says nothing, so a
// dial to it lasts until its time runs out.
func TestAKnownRelayIsTriedWithStaleAddresses(t *testing.T) {
	const key = "the-key-0123456789"
	_, relay := newFakeWittyRelay(t, key)
	devs := newDevList(testID(t, 2))
	n := startNode(t, 1, devs, ownRelay(relay, key, devs))
	waitOwnRelay(t, n, "ok")

	ln, err := net.Listen("tcp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { ln.Close() })
	go func() {
		for {
			c, err := ln.Accept()
			if err != nil {
				return
			}
			defer c.Close()
		}
	}()
	stale := "/ip4/127.0.0.1/tcp/" + strconv.Itoa(ln.Addr().(*net.TCPAddr).Port)

	start := time.Now()
	c := startClient(t, 2, n, func(c *ClientConfig) {
		c.Hints = []string{stale}
		c.StaticRelays = []string{relay}
		c.Layers.Relay = true
		c.Local = false // no finding it on this network: only what it remembers, and the relay
	})
	s := waitPathWith(t, c, func(s State) bool { return s.Connected() })
	// libp2p gives a TCP address that never finishes its handshake 5 s, so a relay tried only after the
	// stale address gives up connects after 5 s at the soonest (measured: 5.2 s before #811, 0.2 s with it).
	if d := time.Since(start); d >= 4*time.Second {
		t.Fatalf("connected only after %v: the relay waited for the stale addresses to give up (path %q)", d, s.Path)
	}
	if code, body, err := get(t, c, "/hello"); err != nil || code != 200 {
		t.Fatalf("%d %q %v", code, body, err)
	}
}
