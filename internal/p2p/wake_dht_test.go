// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package p2p

import (
	"context"
	"testing"
	"time"

	"github.com/libp2p/go-libp2p"
	dht "github.com/libp2p/go-libp2p-kad-dht"
	"github.com/libp2p/go-libp2p/core/peer"
)

// startBookAt is an address book with the given key at the given address.
func startBookAt(t *testing.T, seed byte, addr string) (peer.AddrInfo, func()) {
	t.Helper()
	key, err := keyFromSeed(testSeed(seed))
	if err != nil {
		t.Fatal(err)
	}
	h, err := libp2p.New(libp2p.Identity(key), libp2p.ListenAddrStrings(addr), libp2p.DisableMetrics())
	if err != nil {
		t.Fatal(err)
	}
	d, err := dht.New(h, dht.Mode(dht.ModeServer), dht.ProtocolPrefix("/wittytest"))
	if err != nil {
		t.Fatal(err)
	}
	stop := func() { d.Close(); h.Close() }
	t.Cleanup(stop)
	return peer.AddrInfo{ID: h.ID(), Addrs: h.Addrs()}, stop
}

// A server or TV whose address book couldn't be reached when it started (the network wasn't up yet,
// the bootstrap nodes were slow) has an empty table, and the address book library tries again only two
// minutes later: until then a waiting code can't be announced or looked up (#728, the pairing lab's
// "no server took the code in time"). WakeDHT fills it as soon as the book can be reached.
func TestAnAddressBookThatWasDownAtTheStartIsWokenUp(t *testing.T) {
	book, stop := startBookAt(t, 40, "/ip4/127.0.0.1/tcp/0")
	stop() // down when the node starts

	h, err := NewHost(HostConfig{Seed: testSeed(41), Layers: Layers{DHT: true}, Local: true,
		Bootstrap: []peer.AddrInfo{book}, Listen: []string{"/ip4/127.0.0.1/tcp/0"}})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { h.Close() })
	time.Sleep(time.Second) // its first try finds nobody

	startBookAt(t, 40, book.Addrs[0].String()) // up again, at the same address
	time.Sleep(3 * time.Second)
	if n := h.DHT.RoutingTable().Size(); n != 0 {
		t.Logf("the table filled by itself (%d): the library may have changed", n)
	}

	deadline := time.Now().Add(15 * time.Second)
	for h.DHT.RoutingTable().Size() == 0 {
		if time.Now().After(deadline) {
			t.Fatal("the address book's table is still empty 15 s after it was woken")
		}
		h.WakeDHT(context.Background())
		time.Sleep(200 * time.Millisecond)
	}
}
