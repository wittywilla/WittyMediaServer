// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package p2p

import (
	"context"
	"sync"
	"time"

	"github.com/libp2p/go-libp2p/core/network"
	"github.com/libp2p/go-libp2p/core/peer"
	ma "github.com/multiformats/go-multiaddr"
)

// A device that knows the server's addresses through several relays may land on an ordinary public
// one: libp2p dials them all at once and keeps whichever answers first. A public relay passes on a
// few kilobytes, enough to arrange a direct connection but no page or film, so when there is no
// direct way through (the phone on mobile data, the server behind its router) the device would be
// stuck there although the owner's WittyRelay, which carries whole connections, is among the same
// addresses. An invite link names the owner's relays, so the device knows them; a code (a TV, a
// phone that typed nothing) doesn't, and neither does an address remembered from a code (#728).
//
// So when the path is a public relay, the device asks each other relay in the server's addresses
// whether it carries whole connections. If one does, the circuits through the relays that don't are
// forgotten (they are not kept as hints for next time either) and the connections through them closed
// once nothing uses them, so the next connection goes through the one that does. Hole punching still
// works from there: the server tries one whenever a device arrives through any relay.

// relayAsk is how long one relay has to say whether it carries whole connections.
const relayAsk = 5 * time.Second

// relaySort remembers what the relays in the server's addresses said, for the client's life.
type relaySort struct {
	mu      sync.Mutex
	public  map[peer.ID]bool // relays that pass on only a few kilobytes
	running bool
}

// preferCommunity runs once at a time, when the path is a public relay. It returns when it has looked.
func (c *Client) preferCommunity(on peer.ID) {
	if !c.cfg.Layers.Relay || on == "" {
		return
	}
	c.relays.mu.Lock()
	if c.relays.running {
		c.relays.mu.Unlock()
		return
	}
	c.relays.running = true
	if c.relays.public == nil {
		c.relays.public = map[peer.ID]bool{}
	}
	c.relays.public[on] = true
	c.relays.mu.Unlock()
	defer func() {
		c.relays.mu.Lock()
		c.relays.running = false
		c.relays.mu.Unlock()
	}()

	// The other relays in the server's addresses, each with its own address.
	others := map[peer.ID][]ma.Multiaddr{}
	for _, a := range c.host.Peerstore().Addrs(c.server) {
		ai, ok := relayInfoOf(a)
		if !ok || ai.ID == c.host.ID() || c.isPublicRelay(ai.ID) {
			continue
		}
		others[ai.ID] = append(others[ai.ID], ai.Addrs...)
	}
	if len(others) == 0 {
		return
	}
	var wg sync.WaitGroup
	var mu sync.Mutex
	found := false
	for id, addrs := range others {
		wg.Add(1)
		Spawn("p2p relay check", func() {
			defer wg.Done()
			whole := c.carriesWhole(peer.AddrInfo{ID: id, Addrs: addrs})
			mu.Lock()
			defer mu.Unlock()
			if whole {
				found = true
				return
			}
			c.relays.mu.Lock()
			c.relays.public[id] = true
			c.relays.mu.Unlock()
		})
	}
	wg.Wait()
	if !found || c.ctx.Err() != nil {
		return
	}
	c.log.Info("the server is also reachable through a relay that carries whole connections; moving to it")
	c.forgetPublicCircuits()
	moved := false
	for _, conn := range c.host.Network().ConnsToPeer(c.server) {
		if !c.isPublicRelay(relayOf(conn.RemoteMultiaddr())) || inUse(conn) {
			continue
		}
		_ = conn.Close() // the keeper connects again, through what is left
		moved = true
	}
	if !moved {
		c.keeper.noteChanged()
	}
}

// carriesWhole asks a relay whether it passes on whole connections: one that does answers on ProtoRelay.
func (c *Client) carriesWhole(ai peer.AddrInfo) bool {
	ctx, cancel := context.WithTimeout(c.allow(c.ctx), relayAsk)
	defer cancel()
	if err := c.host.Connect(ctx, ai); err != nil {
		return false
	}
	s, err := c.host.NewStream(ctx, ai.ID, ProtoRelay)
	if err != nil {
		return false
	}
	_ = s.Close()
	return true
}

func (c *Client) isPublicRelay(id peer.ID) bool {
	if id == "" {
		return false
	}
	c.relays.mu.Lock()
	defer c.relays.mu.Unlock()
	return c.relays.public[id]
}

// forgetPublicCircuits drops the server's addresses through the relays found to be public.
func (c *Client) forgetPublicCircuits() {
	ps := c.host.Peerstore()
	for _, a := range ps.Addrs(c.server) {
		if c.isPublicRelay(relayOf(a)) {
			ps.SetAddr(c.server, a, 0) // a TTL of zero removes it
		}
	}
}

// withoutPublicCircuits leaves out addresses through relays already found to be public.
func (c *Client) withoutPublicCircuits(addrs []ma.Multiaddr) []ma.Multiaddr {
	out := addrs[:0:0]
	for _, a := range addrs {
		if !c.isPublicRelay(relayOf(a)) {
			out = append(out, a)
		}
	}
	return out
}

// inUse: a request or an invite is going over this connection right now.
func inUse(conn network.Conn) bool {
	for _, s := range conn.GetStreams() {
		if p := s.Protocol(); p == ProtoHTTP || p == ProtoEnrol {
			return true
		}
	}
	return false
}

// relayInfoOf is the relay in a relayed address, with the relay's own address.
func relayInfoOf(a ma.Multiaddr) (peer.AddrInfo, bool) {
	if !isRelayed(a) {
		return peer.AddrInfo{}, false
	}
	relay, _ := ma.SplitFunc(a, func(c ma.Component) bool { return c.Protocol().Code == ma.P_CIRCUIT })
	if relay == nil {
		return peer.AddrInfo{}, false
	}
	ai, err := peer.AddrInfoFromP2pAddr(relay)
	if err != nil || len(ai.Addrs) == 0 {
		return peer.AddrInfo{}, false
	}
	return *ai, true
}
