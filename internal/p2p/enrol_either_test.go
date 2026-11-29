// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package p2p

import (
	"context"
	"net/netip"
	"sync"
	"testing"
	"time"
)

// A device with an invite to a server whose only way in is the owner's WittyRelay: its own key isn't
// listed there until the invite is used, so it shows the invite through the relay. With the relay
// known, that starts after EnrolRelayAfter, not after the 20 s spent waiting for a connection that
// can't come (p2p-netsim's invite-relayed took 26 s that way).
func TestAnInviteGoesThroughAKnownRelaySoon(t *testing.T) {
	const secret = "the-invite-secret-0002"
	_, relay := newFakeWittyRelay(t, "the-key-0123456789")
	devs := newDevList()
	var mu sync.Mutex
	open := true
	var n *Node
	n = startNode(t, 1, devs, ownRelay(relay, "the-key-0123456789", devs), func(c *NodeConfig) {
		listed := c.DeviceIDs
		c.DeviceIDs = func() []string {
			ids := listed()
			mu.Lock()
			defer mu.Unlock()
			if open {
				id, _ := EnrolID(secret)
				ids = append(ids, id)
			}
			return ids
		}
		c.Enrol = func(ctx context.Context, id string, req EnrolRequest, _ netip.Addr) EnrolResponse {
			listID, err := CheckEnrolFor(req, id, n.ID())
			mu.Lock()
			ok := open && req.Secret == secret
			if err == nil && ok {
				open = false
			}
			mu.Unlock()
			if err != nil || !ok {
				return EnrolResponse{Reason: "wrong", Error: "no"}
			}
			devs.set(listID, true)
			n.RegisterNow(ctx)
			return EnrolResponse{OK: true, Code: "123456", RelayReady: true}
		}
	})
	waitOwnRelay(t, n, "ok")
	time.Sleep(registerSettle + time.Second) // the open invite's enrol key reaches the relay

	cfg := ClientConfig{Seed: testSeed(5), ServerID: n.ID(), Local: false, UpgradeWait: 400 * time.Millisecond,
		Listen: []string{"/ip4/127.0.0.1/udp/0/quic-v1", "/ip4/127.0.0.1/tcp/0"}, Hints: []string{viaRelay(relay)}}
	cfg.Layers.Relay = true
	dev, err := NewClient(cfg)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(dev.Close)

	ctx, cancel := context.WithTimeout(context.Background(), patience)
	defer cancel()
	start := time.Now()
	res, viaRelay, err := EnrolEitherWay(ctx, dev, cfg, secret, "Laptop", "desktop")
	took := time.Since(start)
	if err != nil || !res.OK || !viaRelay {
		t.Fatalf("enrolling: %+v via relay %v, %v", res, viaRelay, err)
	}
	if took >= EnrolDirectWait/2 {
		t.Fatalf("the invite went through the relay only after %v", took)
	}
	t.Logf("enrolled through the relay in %v", took)
	if !devs.Allowed(testID(t, 5)) {
		t.Fatal("the device's own key isn't listed")
	}
}

func TestKnowsRelay(t *testing.T) {
	var c ClientConfig
	if knowsRelay(c) {
		t.Fatal("nothing given")
	}
	c.Hints = []string{"/ip4/203.0.113.1/tcp/4001/p2p/12D3KooWB7SLbVHF6ht9SmaZC5xWmrpT3mKT74bD3ubdem3rQaXr/p2p-circuit"}
	if knowsRelay(c) {
		t.Fatal("relays off")
	}
	c.Layers.Relay = true
	if !knowsRelay(c) {
		t.Fatal("a relayed hint")
	}
	c.Hints = []string{"/ip4/203.0.113.1/udp/4100/quic-v1"}
	if knowsRelay(c) {
		t.Fatal("a direct hint only")
	}
	c.StaticRelays = []string{"/ip4/203.0.113.2/tcp/4001/p2p/12D3KooWB7SLbVHF6ht9SmaZC5xWmrpT3mKT74bD3ubdem3rQaXr"}
	if !knowsRelay(c) {
		t.Fatal("a relay named in the invite")
	}
}
