// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package p2p

import (
	"context"
	"errors"
	"fmt"
	"slices"
	"sort"
	"strings"
	"time"

	"github.com/libp2p/go-libp2p"
	"github.com/libp2p/go-libp2p/core/network"
	"github.com/libp2p/go-libp2p/core/peer"
	"github.com/libp2p/go-libp2p/core/peerstore"
	"github.com/libp2p/go-libp2p/core/protocol"
	"github.com/libp2p/go-libp2p/p2p/protocol/circuitv2/client"
	ma "github.com/multiformats/go-multiaddr"
)

// WittyRelay is a relay anyone can run in Docker (its own project) for the
// times no direct connection can be made: both ends behind strict routers,
// a network that lets no UDP out, a provider's shared address on each side.
// It is libp2p's circuit relay v2, the same relays this node already uses,
// with three things added that a relay run for strangers needs:
//
//   - A server registers before it may hold a place: it proves its ID (libp2p
//     does that on every connection) and, if the relay's operator wants, shows
//     a key the operator gave out.
//   - With the registration the server says which devices may reach it
//     through the relay. That list is the server's word, renewed every few
//     minutes and forgotten by the relay a quarter of an hour after it last
//     heard it, so a device removed on the server loses the relay soon too.
//     A device that isn't on its server's list can't use the relay at all.
//   - Limits, said before use (ProtoRelayInfo): speed per connection and in
//     all, data and time per connection, picture size.
//
// What is relayed stays encrypted between the device and the server: the
// relay passes on bytes it can't read, as every relay here does.

// ProtoRelayRegister is how a server registers with a WittyRelay: one
// RegisterRequest, one RegisterResponse, in enrolment's framing.
const ProtoRelayRegister protocol.ID = "/wittyrelay/register/1.0.0"

// RegisterRequest is what a server tells a WittyRelay.
type RegisterRequest struct {
	V   int    `json:"v"`
	Key string `json:"key,omitempty"` // the access key the relay's operator gave, if it needs one
	// Name is the server's name, for the relay's operator to recognise it.
	Name string `json:"name,omitempty"`
	// Devices are the IDs that may reach this server through the relay.
	Devices []string `json:"devices"`
}

// RegisterResponse is the relay's answer.
type RegisterResponse struct {
	OK bool `json:"ok"`
	// Reason: key (wrong or missing key) | full | busy | bad | off.
	Reason string `json:"reason,omitempty"`
	Error  string `json:"error,omitempty"`
	// TTLSec is how long the registration holds without being renewed.
	TTLSec int        `json:"ttlSec,omitempty"`
	Offer  RelayOffer `json:"offer"`
	// RetryAfterSec, with busy, is when the relay will take a registration from this server again
	// (WittyRelay 0.3.0). Without it, a server waits a little over a minute.
	RetryAfterSec int `json:"retryAfterSec,omitempty"`
}

// MaxRegisterDevices is the most devices one registration lists: the most a
// server keeps (512), with room to spare.
const MaxRegisterDevices = 1024

// maxRegisterMessage: a registration with every device listed is about 54 kB.
const maxRegisterMessage = 64 << 10

// OwnRelay is a WittyRelay the owner pointed this server at.
type OwnRelay struct {
	Addr string // a multiaddr ending /p2p/<the relay's ID>
	Key  string
}

// OwnRelayStatus says how registering with one is going.
type OwnRelayStatus struct {
	Addr  string `json:"addr"`
	ID    string `json:"id"`
	State string `json:"state"` // ok | refused | unreachable | wait
	Error string `json:"error,omitempty"`
	// Offer is what it said it allows, and Allows the same in words.
	Offer   *RelayOffer `json:"offer,omitempty"`
	Allows  string      `json:"allows,omitempty"`
	Renewed int64       `json:"renewed,omitempty"`
}

// ParseRelayAddr reads a relay's address as the owner pastes it: a multiaddr
// ending in /p2p/<ID>, or the same with "wittyrelay://" before it, which is
// how a WittyRelay prints it, so that it reads as an address.
func ParseRelayAddr(s string) (peer.AddrInfo, error) {
	s = strings.TrimSpace(s)
	s = strings.TrimPrefix(s, "wittyrelay://")
	if len(s) > 300 {
		return peer.AddrInfo{}, errors.New("that is too long to be a relay's address")
	}
	a, err := ma.NewMultiaddr(s)
	if err != nil {
		return peer.AddrInfo{}, errors.New("that isn't a relay's address: it looks like /dns4/relay.example.com/udp/4001/quic-v1/p2p/12D3KooW…")
	}
	ai, err := peer.AddrInfoFromP2pAddr(a)
	if err != nil || len(ai.Addrs) == 0 {
		return peer.AddrInfo{}, errors.New("that address doesn't end in /p2p/ and the relay's ID")
	}
	if _, err := CheckID(ai.ID.String()); err != nil {
		return peer.AddrInfo{}, errors.New("that address doesn't end in a relay's ID")
	}
	return *ai, nil
}

// registerEvery is how often a registration is renewed; the relay forgets
// one after registerTTL by default.
const registerEvery = 5 * time.Minute

// registerRetry is how soon a registration the relay didn't take is tried again, when it doesn't say:
// just over its one-minute window for registrations.
const registerRetry = 65 * time.Second

// unreachableFirst is how soon a relay that couldn't be reached is tried again the first time; each
// try after that waits twice as long, up to registerEvery. A relay that is restarting is back in
// seconds; one that is gone costs a dial every few minutes, never a stream of them.
const unreachableFirst = 10 * time.Second

// dropSettle is how long a relay whose connection just dropped is given before it is asked again:
// a relay restarting closes every connection a moment before it listens again.
const dropSettle = 2 * time.Second

// Register tells a WittyRelay about this server once and returns its answer.
func (h *Host) Register(ctx context.Context, relay peer.AddrInfo, req RegisterRequest) (RegisterResponse, error) {
	ctx, cancel := context.WithTimeout(ctx, 30*time.Second)
	defer cancel()
	h.Peerstore().AddAddrs(relay.ID, relay.Addrs, peerstore.PermanentAddrTTL)
	if err := h.Connect(ctx, relay); err != nil {
		return RegisterResponse{}, fmt.Errorf("the relay couldn't be reached: %w", plainDialError(err))
	}
	s, err := h.NewStream(ctx, relay.ID, ProtoRelayRegister)
	if err != nil {
		return RegisterResponse{}, errors.New("that is a relay, but not a WittyRelay (it doesn't take registrations)")
	}
	defer s.Close()
	_ = s.SetDeadline(time.Now().Add(20 * time.Second))
	req.V = 1
	if len(req.Devices) > MaxRegisterDevices {
		req.Devices = req.Devices[:MaxRegisterDevices]
	}
	if err := writeFrame(s, req, maxRegisterMessage); err != nil {
		return RegisterResponse{}, err
	}
	var res RegisterResponse
	if err := readFrame(s, &res, maxEnrolMessage); err != nil {
		return RegisterResponse{}, errors.New("the relay didn't answer")
	}
	res.Offer = res.Offer.Clean()
	if res.OK {
		h.offersMu.Lock()
		if h.offers == nil {
			h.offers = map[peer.ID]keptOffer{}
		}
		h.offers[relay.ID] = keptOffer{offer: res.Offer, at: time.Now()}
		h.offersMu.Unlock()
	}
	return res, nil
}

// registerSettle is how long a change to the list of devices waits for more
// before the relays are told: making an invite, using it and adding the device
// come within a second of each other, and a relay allows only so many
// registrations a minute from one address. Someone waiting on the answer
// (RegisterNow) doesn't wait for it.
const registerSettle = 1500 * time.Millisecond

// relayReg is how registering with one of the owner's WittyRelays is going. Each relay has a loop of its
// own (keepRegisteredWith), so one that is slow or gone holds up neither the others nor an invite that
// waits on RegisterNow.
type relayReg struct {
	changed chan struct{} // the list of devices changed, or the connection to the relay dropped
	asked   chan struct{} // someone waits on RegisterNow: cut the settle short
	started uint64        // passes begun, for RegisterNow's waiters
	reason  string        // why the last pass failed: key, off, bad, full, busy, unreachable, setting; "" when it took
	wait    time.Duration // the wait an unreachable relay is on, doubled with each failure
	tried   bool          // it has had a pass: once each has, or one took, the node's search for relays may start
}

func newRelayReg() *relayReg {
	return &relayReg{changed: make(chan struct{}, 1), asked: make(chan struct{}, 1)}
}

// regWaiter is a RegisterNow waiting for the relays it needs to finish a pass begun after it asked.
type regWaiter struct {
	after []uint64 // each relay's passes begun when it asked
	need  []bool   // the relays it waits for
	ok    bool     // every relay it waited for has taken the list so far
	done  chan bool
}

// keepRegistered registers with each of the owner's WittyRelays now and
// every few minutes, and soon after the list of devices changes: it starts a
// loop for each relay and passes on to them what the node hears.
func (n *Node) keepRegistered() {
	defer n.wg.Done()
	if len(n.cfg.OwnRelays) == 0 {
		close(n.registered)
		return
	}
	// A relay that restarts forgets this server's registration and its place: hear the connection drop,
	// rather than finding out at the next renewal minutes later, while devices away from home can't get in.
	ids := map[peer.ID]bool{}
	for _, r := range n.cfg.OwnRelays {
		if ai, err := ParseRelayAddr(r.Addr); err == nil {
			ids[ai.ID] = true
		}
	}
	n.host.Network().Notify(&network.NotifyBundle{DisconnectedF: func(_ network.Network, c network.Conn) {
		if p := c.RemotePeer(); ids[p] {
			Spawn("p2p wittyrelay drop", func() { n.relayDropped(p) })
		}
	}})
	n.wg.Add(len(n.regs))
	for i, r := range n.cfg.OwnRelays {
		Spawn("p2p wittyrelay", func() { n.keepRegisteredWith(i, r) })
	}
	for {
		select {
		case <-n.ctx.Done():
			n.answerAll(false)
			return
		case <-n.devicesChanged:
			for _, g := range n.regs {
				poke(g.changed)
			}
		case <-n.regAsked:
			for _, g := range n.regs {
				poke(g.asked)
			}
		}
	}
}

// keepRegisteredWith is one relay's loop.
func (n *Node) keepRegisteredWith(i int, r OwnRelay) {
	defer n.wg.Done()
	g := n.regs[i]
	renew := true
	var next time.Time
	for {
		n.regMu.Lock()
		g.started++
		pass := g.started
		reason := g.reason
		n.regMu.Unlock()
		select { // an ask this pass answers: not one for the next settle to cut short
		case <-g.asked:
		default:
		}
		var res regResult
		switch {
		case !renew && (reason == "key" || reason == "off" || reason == "bad" || reason == "setting"):
			// The relay can't take this server until something changes on one side or the other: a new
			// list of devices changes nothing, and each try would use up the relay's patience. The
			// renewal still asks, in case its operator fixes it on theirs.
			res = regResult{reason: reason, wait: -1}
		case !renew && reason == "busy" && time.Now().Before(next):
			res = regResult{reason: reason, wait: -1} // it said when; asking sooner only gets "busy" again
		default:
			res = n.registerOnce(i, r, renew)
		}
		if n.ctx.Err() != nil {
			return
		}
		if wait := n.passDone(i, pass, res); wait >= 0 {
			next = time.Now().Add(wait)
		}
		select {
		case <-n.ctx.Done():
			return
		case <-time.After(time.Until(next)):
			renew = true
		case <-g.changed:
			renew = false
			if !n.regWanted() {
				select {
				case <-n.ctx.Done():
					return
				case <-time.After(registerSettle):
				case <-g.asked:
				}
			}
		}
	}
}

// regResult is how one pass at one relay went.
type regResult struct {
	ok     bool
	reason string        // as relayReg.reason
	wait   time.Duration // when to renew or try again; -1: keep the wait already set
	// retryAfter is how long a busy relay asked for.
	retryAfter time.Duration
}

// passDone records a pass, answers the RegisterNow calls it settles, and says when the relay is next
// asked (-1: when it was already going to be).
func (n *Node) passDone(i int, pass uint64, res regResult) time.Duration {
	n.regMu.Lock()
	defer n.regMu.Unlock()
	g := n.regs[i]
	wait := res.wait
	if wait != -1 {
		g.reason = res.reason
		wait = n.nextTry(g, res)
	}
	if !g.tried {
		g.tried = true
		n.regTried++
	}
	if res.ok || n.regTried == len(n.regs) {
		n.registeredOnce.Do(func() { close(n.registered) })
	}
	keep := n.regWaiters[:0]
	for _, w := range n.regWaiters {
		if w.need[i] && pass > w.after[i] {
			w.need[i] = false
			w.ok = w.ok && res.ok
		}
		if slices.Contains(w.need, true) {
			keep = append(keep, w)
			continue
		}
		w.done <- w.ok
	}
	n.regWaiters = keep
	return wait
}

// nextTry is how long a relay waits for its next registration after res.
func (n *Node) nextTry(g *relayReg, res regResult) time.Duration {
	if res.reason != "unreachable" {
		g.wait = 0
	}
	switch res.reason {
	case "":
		return registerEvery
	case "busy":
		// A relay that said busy keeps the list it had: an invite opened just now isn't on it. Try again
		// when it says, or soon, not in minutes.
		return retryWait(res.retryAfter)
	case "unreachable":
		if g.wait == 0 {
			g.wait = unreachableFirst
		} else {
			g.wait = min(g.wait*2, registerEvery)
		}
		return g.wait
	case "full", "place":
		return registerRetry
	default: // key, off, bad, setting: only someone changing something helps
		return registerEvery
	}
}

// retryWait is how long to wait after a busy answer that asked for after: what it asked, within reason.
func retryWait(after time.Duration) time.Duration {
	if after <= 0 {
		return registerRetry
	}
	return min(max(after, 5*time.Second), 10*time.Minute)
}

// answerAll answers every RegisterNow still waiting.
func (n *Node) answerAll(ok bool) {
	n.regMu.Lock()
	defer n.regMu.Unlock()
	for _, w := range n.regWaiters {
		w.done <- ok
	}
	n.regWaiters = nil
}

// regWanted says someone is waiting on RegisterNow.
func (n *Node) regWanted() bool {
	n.regMu.Lock()
	defer n.regMu.Unlock()
	return len(n.regWaiters) > 0
}

// relayDropped hears that a connection closed. When it was the last one to one of the owner's
// WittyRelays, that relay may have restarted and forgotten this server, so it is asked again.
func (n *Node) relayDropped(p peer.ID) {
	if n.ctx.Err() != nil || n.host.Network().Connectedness(p) == network.Connected {
		return
	}
	for i, r := range n.cfg.OwnRelays {
		ai, err := ParseRelayAddr(r.Addr)
		if err != nil || ai.ID != p {
			continue
		}
		n.mu.Lock()
		delete(n.sentDevices, i)
		delete(n.ownCircuits, i)
		was := OwnRelayStatus{}
		if i < len(n.ownRelays) {
			was = n.ownRelays[i]
		}
		if was.State == "ok" {
			n.ownRelays[i].State, n.ownRelays[i].Error = "wait", "the connection to it dropped; registering again"
		}
		n.mu.Unlock()
		if was.State != "ok" {
			continue // its own loop is already trying, at the pace its last answer set
		}
		n.log.Info("peer-to-peer: lost the connection to your WittyRelay; registering again", "relay", ShortID(p.String()))
		n.regMu.Lock()
		g := n.regs[i]
		n.regMu.Unlock()
		Spawn("p2p wittyrelay drop", func() {
			select {
			case <-n.ctx.Done():
			case <-time.After(dropSettle):
				poke(g.changed)
			}
		})
	}
}

// RegisterNow tells the owner's WittyRelays the list of devices as it is now,
// and waits until they have heard it or ctx ends. It says whether every one of
// them it waited for took it; with none, there is nothing to wait for and it says
// yes. An invite that was just used asks this before it answers the device,
// which then comes through the relay with its own key at once (#683).
//
// A relay that doesn't hold this server's registration now (its last try
// failed, it hasn't answered yet, or its connection just dropped) is told too,
// but isn't waited for while another one works: it would hold the invite up
// for as long as a dial takes to give up, and the device comes in through the
// one that works. When none works, it waits for them all.
func (n *Node) RegisterNow(ctx context.Context) bool {
	if len(n.cfg.OwnRelays) == 0 {
		return true
	}
	n.regMu.Lock()
	w := regWaiter{after: make([]uint64, len(n.regs)), need: make([]bool, len(n.regs)), ok: true, done: make(chan bool, 1)}
	n.mu.Lock()
	working := false
	for i := range n.regs {
		w.need[i] = i < len(n.ownRelays) && n.ownRelays[i].State == "ok"
		working = working || w.need[i]
	}
	n.mu.Unlock()
	for i, g := range n.regs {
		w.after[i] = g.started
		w.need[i] = w.need[i] || !working
	}
	n.regWaiters = append(n.regWaiters, w)
	n.regMu.Unlock()
	poke(n.devicesChanged)
	poke(n.regAsked)
	select {
	case ok := <-w.done:
		return ok
	case <-ctx.Done():
		n.regMu.Lock()
		for i, x := range n.regWaiters {
			if x.done == w.done {
				n.regWaiters = append(n.regWaiters[:i], n.regWaiters[i+1:]...)
				break
			}
		}
		n.regMu.Unlock()
		return false
	}
}

// devicesKey is a list of devices as one string, to tell whether it changed.
func devicesKey(ids []string) string {
	s := append([]string(nil), ids...)
	sort.Strings(s)
	return strings.Join(s, ",")
}

// registerOnce registers with one relay, and says how it went.
func (n *Node) registerOnce(i int, r OwnRelay, renew bool) regResult {
	st := OwnRelayStatus{Addr: r.Addr, State: "unreachable"}
	ai, err := ParseRelayAddr(r.Addr)
	if err != nil {
		st.State, st.Error = "refused", err.Error()
		n.setOwnRelay(i, st)
		return regResult{reason: "setting"} // a setting that can't work: trying sooner changes nothing
	}
	st.ID = ai.ID.String()
	var devices []string
	if n.cfg.DeviceIDs != nil {
		devices = n.cfg.DeviceIDs()
	}
	// And the codes waiting here: a device away from home shows one through the relay (join.go).
	devices = append(devices, n.joinEnrolIDs()...)
	key := devicesKey(devices)
	if !renew && n.ownRelay(i).State == "ok" {
		n.mu.Lock()
		same := n.sentDevices[i] == key
		n.mu.Unlock()
		if same {
			// The relay has this very list already: a registration would only use up its patience.
			return regResult{ok: true, wait: -1}
		}
	}
	res, err := n.host.Register(n.ctx, ai, RegisterRequest{Key: r.Key, Name: n.cfg.Name, Devices: devices})
	if n.ctx.Err() != nil {
		return regResult{}
	}
	n.count.registrations.Add(1)
	if err != nil || !res.OK {
		n.count.registrationsBad.Add(1)
	}
	out := regResult{reason: "unreachable"}
	switch {
	case err != nil:
		st.Error = err.Error()
	case !res.OK:
		st.State, st.Error = "refused", res.Error
		if st.Error == "" {
			st.Error = "the relay said no (" + res.Reason + ")"
		}
		out.reason = res.Reason
		if out.reason == "" || out.reason == "unreachable" {
			out.reason = "bad"
		}
		out.retryAfter = time.Duration(res.RetryAfterSec) * time.Second
	default:
		st.State, st.Renewed = "ok", time.Now().Unix()
		out = regResult{ok: true}
		n.mu.Lock()
		if n.sentDevices == nil {
			n.sentDevices = map[int]string{}
		}
		n.sentDevices[i] = key
		n.mu.Unlock()
		o := res.Offer
		st.Offer, st.Allows = &o, o.Words()
		// A place on it, asked for here rather than left to libp2p's search
		// for relays, which only starts once other computers have told this
		// one it can't be reached: with few of them about (the address book
		// off, a quiet network) that may never happen, and the owner's relay
		// would go unused. Renewed with every registration.
		if err := n.reserve(i, ai); err != nil {
			st.State, st.Error = "refused", "registered, but the relay gave no place: "+err.Error()
			out = regResult{reason: "place"}
		}
	}
	if st.State != "ok" {
		n.mu.Lock()
		delete(n.ownCircuits, i)
		delete(n.sentDevices, i)
		n.mu.Unlock()
	}
	prev := n.ownRelay(i)
	if prev.State != st.State || prev.Error != st.Error {
		if st.State == "ok" {
			n.log.Info("peer-to-peer: registered with your WittyRelay", "relay", ShortID(st.ID), "devices", len(devices), "allows", st.Allows)
		} else {
			n.log.Warn("peer-to-peer: couldn't register with your WittyRelay", "relay", ShortID(st.ID), "state", st.State, "err", st.Error)
		}
	}
	n.setOwnRelay(i, st)
	return out
}

// reserve holds a place on a relay and keeps this server's addresses
// through it, to announce.
func (n *Node) reserve(i int, ai peer.AddrInfo) error {
	ctx, cancel := context.WithTimeout(n.ctx, 30*time.Second)
	defer cancel()
	res, err := client.Reserve(ctx, n.host, ai)
	if err != nil {
		return err
	}
	addrs := res.Addrs
	if len(addrs) == 0 {
		addrs = ai.Addrs
	}
	var circuits []ma.Multiaddr
	for _, a := range addrs {
		if _, err := a.ValueForProtocol(ma.P_P2P); err != nil {
			a = a.Encapsulate(ma.StringCast("/p2p/" + ai.ID.String()))
		}
		circuits = append(circuits, a.Encapsulate(ma.StringCast("/p2p-circuit")))
	}
	n.mu.Lock()
	if n.ownCircuits == nil {
		n.ownCircuits = map[int][]ma.Multiaddr{}
	}
	n.ownCircuits[i] = circuits
	n.mu.Unlock()
	n.host.ConnManager().Protect(ai.ID, "wittyrelay")
	return nil
}

func (n *Node) ownRelay(i int) OwnRelayStatus {
	n.mu.Lock()
	defer n.mu.Unlock()
	if i < len(n.ownRelays) {
		return n.ownRelays[i]
	}
	return OwnRelayStatus{}
}

func (n *Node) setOwnRelay(i int, st OwnRelayStatus) {
	n.mu.Lock()
	defer n.mu.Unlock()
	if i < len(n.ownRelays) {
		n.ownRelays[i] = st
	}
}

// DevicesChanged tells the node the list of devices changed, so its
// WittyRelays hear the new list now rather than at the next renewal.
func (n *Node) DevicesChanged() { poke(n.devicesChanged) }

// RelayStreamLimit is the rate a stream through this relay is paced to: the
// owner's own limit or the relay's, whichever is lower (0: none).
func (n *Node) RelayStreamLimit(relay string) int64 {
	limit := n.cfg.RelayBitrate
	if o, ok := n.RelayOffer(relay); ok && o.Kbps > 0 {
		if r := int64(o.Kbps) * 1000; limit == 0 || r < limit {
			limit = r
		}
	}
	return limit
}

// ---------------------------------------------------------------- framing

// writeFrame and readFrame are enrolment's framing with a size of their own.
func writeFrame(s network.Stream, v any, limit int) error {
	return writeMessageN(s, v, limit)
}

func readFrame(s network.Stream, v any, limit int) error {
	return readMessageN(s, v, limit)
}

// CheckRelay asks a relay what it allows, from a node of its own with a key
// made for the purpose, before the owner chooses to use it. Nothing is
// registered and nobody else is contacted. opts are for tests.
func CheckRelay(ctx context.Context, addr string, opts ...libp2p.Option) (RelayOffer, error) {
	ai, err := ParseRelayAddr(addr)
	if err != nil {
		return RelayOffer{}, err
	}
	seed, err := NewSeed()
	if err != nil {
		return RelayOffer{}, err
	}
	h, err := NewHost(HostConfig{Seed: seed, Listen: []string{}, Options: opts})
	if err != nil {
		return RelayOffer{}, err
	}
	defer h.Close()
	ctx, cancel := context.WithTimeout(ctx, 20*time.Second)
	defer cancel()
	if err := h.Connect(ctx, ai); err != nil {
		return RelayOffer{}, fmt.Errorf("the relay couldn't be reached: %w", plainDialError(err))
	}
	o, err := h.FetchRelayOffer(ctx, ai.ID)
	if err != nil {
		return RelayOffer{}, errors.New("something answered at that address, but it isn't a WittyRelay (it didn't say what it allows)")
	}
	if got, _ := h.Peerstore().SupportsProtocols(ai.ID, ProtoRelayRegister); len(got) == 0 {
		return o, errors.New("that relay says what it allows, but takes no registrations: it is another server's community relay, not a WittyRelay")
	}
	return o, nil
}
