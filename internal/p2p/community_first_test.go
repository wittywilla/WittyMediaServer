// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package p2p

import (
	"log/slog"
	"os"
	"sync/atomic"
	"testing"

	"github.com/libp2p/go-libp2p"
)

// A device that joined by a code has the server's addresses through every relay the server is on, and
// nothing that says which of them is the owner's WittyRelay: an invite names it, a code doesn't. When
// it lands on an ordinary public relay first (that one answered sooner), it moves to the relay that
// carries whole connections, rather than staying where no page or film can pass and saying "only
// through a public relay" (#728, seen in the pairing lab's docker-away code case).
func TestAPublicRelayGivesWayToTheOwnersRelay(t *testing.T) {
	_, public := newRelay(t, false)
	_, own := newRelay(t, true)
	devs := newDevList(testID(t, 2))
	n := startNode(t, 1, devs, func(c *NodeConfig) {
		c.Layers.Relay = true
		c.StaticRelays = []string{public, own}
		c.Options = append(c.Options, libp2p.ForceReachabilityPrivate())
	})
	var onPublic atomic.Bool
	c := startClient(t, 2, n, func(c *ClientConfig) {
		c.OnState = func(s State) {
			if s.Path == PathRelayed && !s.Community {
				onPublic.Store(true)
			}
		}
		// Only the circuits, the public one first, as a join answer can list them. No relay named, no
		// hole punch, nothing on this network: the relays are the only ways.
		c.Hints = []string{viaRelay(public), viaRelay(own)}
		c.Layers.Relay = true
		c.Layers.HolePunch = false
		c.Local = false
		if os.Getenv("WMS_P2P_LOG") != "" {
			c.Log = slog.New(slog.NewTextHandler(os.Stderr, nil))
		}
	})
	// Through the owner's relay, or straight to the server once the relay has passed on its addresses
	// (on one machine that happens): either can carry a page, which the public relay can't.
	s := waitPathWith(t, c, usable)
	if code, body, err := get(t, c, "/hello"); err != nil || code != 200 {
		t.Fatalf("over %+v: %d %q %v", s, code, body, err)
	}
	// Next time it starts with the owner's relay: a public one it landed on is not kept as a hint.
	// (Where the owner's relay answered first, nothing was asked of the public one.)
	if !onPublic.Load() {
		t.Log("the owner's relay answered first this time")
		return
	}
	for _, a := range c.KnownAddrs() {
		if a == viaRelay(public) {
			t.Errorf("the public relay's circuit is still kept: %v", c.KnownAddrs())
		}
	}
}
