// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package p2p

import (
	"context"
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"errors"
	"github.com/wittywilla/wittymediaserver/internal/i18n"
	"sort"
	"strings"
	"sync"
	"time"

	"github.com/ipfs/go-cid"
	"github.com/libp2p/go-libp2p/core/network"
	"github.com/libp2p/go-libp2p/core/peer"
	"github.com/libp2p/go-libp2p/core/peerstore"
	"github.com/libp2p/go-libp2p/core/protocol"
	"github.com/multiformats/go-multihash"
	msmux "github.com/multiformats/go-multistream"
	"golang.org/x/crypto/argon2"
	"golang.org/x/crypto/scrypt"
)

// Joining by a code is an invite the other way round, for a device with no
// keyboard and no camera: a TV away from home. An invite link is long, and a
// TV has no way to take one in. So the TV makes up a short code and shows it;
// someone signed in types it into the server (POST /api/v1/p2p/join); and the
// two find each other through the address book:
//
//  1. Both turn the code into two keys with Argon2id: one to look each other
//     up by, one to prove they know the code.
//  2. The server announces itself in the address book under the first key
//     (a provider record, as community relays do under theirs). The TV asks
//     the address book who is under that key, and so learns the server's
//     connection ID and where it is.
//  3. The TV connects and each proves to the other, with the second key and
//     both their IDs, that it knows the code, without sending it. Only then
//     does the server put the TV's key on its list, exactly as for an invite.
//
// What a stranger can do: the address book's own computers see the first
// key, and anyone can announce themselves under it. Neither gets them past
// step 3: a made-up server can't prove it knows the code, and the TV sends
// such a one nothing but a random number. Guessing the code from what is
// seen costs an Argon2id run per guess (40 bits of code, tens of milliseconds
// and megabytes each: centuries), and the code is good for fifteen minutes
// and once. Guessing at the server itself is held to a few tries.

// ProtoJoin is how a device that shows a code gets onto the server's list.
const ProtoJoin protocol.ID = "/wittymedia/join/1.0.0"

// joinAlphabet has no I, L, O or U: nothing that reads as a digit, or as
// another letter, across a room.
const joinAlphabet = "0123456789ABCDEFGHJKMNPQRSTVWXYZ"

// JoinCodeLen is how many symbols a code has: 40 bits.
const JoinCodeLen = 8

// NewJoinCode makes the code a device shows, as it is typed: "K7QM-2XHD".
func NewJoinCode() (string, error) {
	raw := make([]byte, JoinCodeLen)
	if _, err := rand.Read(raw); err != nil {
		return "", err
	}
	var b strings.Builder
	for i, v := range raw {
		if i == JoinCodeLen/2 {
			b.WriteByte('-')
		}
		b.WriteByte(joinAlphabet[int(v)%len(joinAlphabet)]) // 32 symbols: no bias
	}
	return b.String(), nil
}

// CleanJoinCode reads a code as a person typed it: either case, with or
// without the dash or spaces, and the letters that look like digits taken for
// them. An error means it can't be one.
func CleanJoinCode(typed string) (string, error) {
	var b strings.Builder
	for _, r := range strings.ToUpper(typed) {
		switch r {
		case ' ', '-', '\t':
			continue
		case 'O':
			r = '0'
		case 'I', 'L':
			r = '1'
		}
		if r > 127 || !strings.ContainsRune(joinAlphabet, r) {
			return "", errors.New("that isn't a code a device shows: it has eight letters and digits")
		}
		b.WriteRune(r)
	}
	if b.Len() != JoinCodeLen {
		return "", errors.New("that isn't a code a device shows: it has eight letters and digits")
	}
	return b.String(), nil
}

// FormatJoinCode writes a clean code as it is shown.
func FormatJoinCode(code string) string {
	if len(code) != JoinCodeLen {
		return code
	}
	return code[:JoinCodeLen/2] + "-" + code[JoinCodeLen/2:]
}

// joinKeys are what a code becomes.
type joinKeys struct {
	find  []byte // what the two look each other up by; the address book sees it
	proof []byte // what proves knowing the code; never sent
}

// deriveJoin costs about 32 MB and some tens of milliseconds, once at each
// end, and the same for every guess anyone makes.
func deriveJoin(code string) joinKeys {
	out := argon2.IDKey([]byte(code), []byte("wittymedia-join-v1"), 2, 32<<10, 1, 64)
	return joinKeys{find: out[:32], proof: out[32:]}
}

// DeriveWebJoin is what a code becomes when it is typed on a device and taken
// over the server's web port (internal/server, api_connect.go): the lookup key,
// which the device sends, and the key that proves knowing the code, which it
// never does. scrypt and not Argon2id, as joinKeys are, because the apps must
// compute it too, and the desktop app's Electron has no Argon2: N=2^15, r=8
// costs 32 MiB and a few hundred milliseconds, at each end and for every guess.
func DeriveWebJoin(code string) (find, proof []byte, err error) {
	clean, err := CleanJoinCode(code)
	if err != nil {
		return nil, nil, err
	}
	out, err := scrypt.Key([]byte(clean), []byte("wittymedia-web-join-v1"), 1<<15, 8, 1, 64)
	if err != nil {
		return nil, nil, err
	}
	return out[:32], out[32:], nil
}

// WebJoinProof is joinProof for a code taken over the server's web port, where
// there are no libp2p IDs to bind to: the server's identity key (the one apps
// pin, from /api/identity) stands for the server, and the device's own random
// number for the device. Its own label, so a proof made for one way can't be
// used for the other.
func WebJoinProof(key []byte, role string, deviceNonce, serverNonce []byte, identityKey string) []byte {
	m := hmac.New(sha256.New, key)
	for _, part := range [][]byte{[]byte("wittymedia web join 1"), []byte(role), deviceNonce, serverNonce, []byte(identityKey)} {
		var n [2]byte
		n[0], n[1] = byte(len(part)>>8), byte(len(part))
		m.Write(n[:])
		m.Write(part)
	}
	return m.Sum(nil)
}

func joinCID(find []byte) cid.Cid {
	h, _ := multihash.Sum(append([]byte("wittymedia-join-v1\n"), find...), multihash.SHA2_256, -1)
	return cid.NewCidV1(cid.Raw, h)
}

// joinProof binds the code to this one conversation: both random numbers and
// both ends' IDs, which libp2p has already proved. A proof heard on one
// connection is no use on another.
func joinProof(key []byte, role string, deviceNonce, serverNonce []byte, server, device peer.ID) []byte {
	m := hmac.New(sha256.New, key)
	for _, part := range [][]byte{[]byte("wittymedia join 1"), []byte(role), deviceNonce, serverNonce, []byte(server), []byte(device)} {
		var n [2]byte
		n[0], n[1] = byte(len(part)>>8), byte(len(part))
		m.Write(n[:])
		m.Write(part)
	}
	return m.Sum(nil)
}

// On the wire: the same framing as enrolment, four messages.
type joinHello struct {
	V        int    `json:"v"`
	Find     string `json:"find"`  // the lookup key, in hex: which code this is about
	Nonce    string `json:"nonce"` // 16 random bytes, base64
	Name     string `json:"name"`
	Platform string `json:"platform"`
	// Device and DeviceSig: shown from the code's own enrol key (JoinEnrolSeed),
	// through the server's own relay, on behalf of the device's own key, as an
	// invite can be (enrolkey.go). Empty when the key that shows the code is
	// the one to list.
	Device    string `json:"device,omitempty"`
	DeviceSig string `json:"deviceSig,omitempty"`
}

type joinChallenge struct {
	OK     bool   `json:"ok"`
	Reason string `json:"reason,omitempty"`
	Error  string `json:"error,omitempty"`
	Nonce  string `json:"nonce,omitempty"`
	Proof  string `json:"proof,omitempty"` // the server's, first: it has to show it knows the code before the device shows anything
}

type joinAnswer struct {
	Proof string `json:"proof"`
}

const (
	joinNonceLen = 16
	// JoinTTL is how long a code typed into the server waits for its device.
	JoinTTL = 15 * time.Minute
	// maxJoins is how many codes can be waiting at once.
	maxJoins     = 16
	maxJoinWrong = 3
)

// ErrJoinNeedsDHT: without the address book there is nowhere for a device
// that knows only a code to look the server up.
var ErrJoinNeedsDHT = errors.New("joining by a code needs the address book, which is turned off on this server")

// ErrJoinBusy: too many codes are waiting.
var ErrJoinBusy = errors.New("too many codes are waiting for their devices")

type pendingJoin struct {
	proof   []byte
	secret  string // the invite this code stands for
	expires time.Time
	wrong   int
}

type joins struct {
	mu   sync.Mutex
	open map[string]*pendingJoin // by the lookup key, in hex
}

// A code from away reaches a server whose only way in is its own WittyRelay
// the way an invite does (enrolkey.go): the relay admits only keys the server
// lists, and the device's key isn't one until the code is shown. So a code
// waiting on the server has a key of its own too, made from its lookup key
// (never from the code), which the server lists with its relays while the
// code waits. The device shows the code from that key, naming its own key,
// signed. The lookup key is in the public address book, so whoever reads it
// there can reach the server through its relay for as long as the code waits:
// to be asked for a proof of the code they can't give, under the same limits
// on tries as anyone else.

// JoinEnrolSeed is a waiting code's own key, made from its lookup key.
func JoinEnrolSeed(find []byte) []byte {
	sum := sha256.Sum256(append([]byte("wittymedia relay join v1\n"), find...))
	return sum[:]
}

// joinEnrolID is that key's ID, as the server lists it with its relays.
func joinEnrolID(find []byte) string {
	id, _ := IDFromSeed(JoinEnrolSeed(find))
	return id
}

// joinEnrolIDs are the keys of the codes waiting here, for this node's relays.
func (n *Node) joinEnrolIDs() []string {
	n.joins.mu.Lock()
	defer n.joins.mu.Unlock()
	now := time.Now()
	var ids []string
	for name, v := range n.joins.open {
		if now.Before(v.expires) {
			if find, err := hex.DecodeString(name); err == nil {
				ids = append(ids, joinEnrolID(find))
			}
		}
	}
	return ids
}

// OfferJoin makes the server findable by a device showing this code, for
// JoinTTL. secret is an invite's: what the code is worth is exactly what that
// invite is worth, and whatever ends the invite ends the code. It returns as
// soon as the code is waiting; telling the address book goes on behind.
func (n *Node) OfferJoin(code, secret string) error {
	find, proof, err := JoinKeysOf(code)
	if err != nil {
		return err
	}
	return n.OfferJoinKeys(find, proof, secret, time.Now().Add(JoinTTL))
}

// JoinKeysOf is what a code typed into the server is kept as: its lookup key
// (hex) and the key its proofs are made with. The code itself isn't needed
// again, and isn't kept.
func JoinKeysOf(code string) (find string, proof []byte, err error) {
	clean, err := CleanJoinCode(code)
	if err != nil {
		return "", nil, err
	}
	keys := deriveJoin(clean)
	return hex.EncodeToString(keys.find), keys.proof, nil
}

// OfferJoinKeys is OfferJoin for a code already turned into its keys, waiting
// until expires: how a code typed in before a restart is offered again.
func (n *Node) OfferJoinKeys(find string, proof []byte, secret string, expires time.Time) error {
	if n.host.DHT == nil {
		return ErrJoinNeedsDHT
	}
	findBytes, err := hex.DecodeString(find)
	if err != nil || len(findBytes) == 0 || len(proof) == 0 {
		return errors.New("not a code's keys")
	}
	keys := joinKeys{find: findBytes, proof: proof}
	name := find
	now := time.Now()
	if !now.Before(expires) {
		return nil
	}
	n.joins.mu.Lock()
	if n.joins.open == nil {
		n.joins.open = map[string]*pendingJoin{}
	}
	for k, v := range n.joins.open {
		if now.After(v.expires) {
			delete(n.joins.open, k)
		}
	}
	if _, again := n.joins.open[name]; !again && len(n.joins.open) >= maxJoins {
		n.joins.mu.Unlock()
		return ErrJoinBusy
	}
	n.joins.open[name] = &pendingJoin{proof: keys.proof, secret: secret, expires: expires}
	n.joins.mu.Unlock()
	n.DevicesChanged() // the code's own key goes on the list its relays hear
	time.AfterFunc(time.Until(expires)+time.Second, n.DevicesChanged)

	n.wg.Add(1)
	Spawn("p2p join announce", func() {
		defer n.wg.Done()
		// The address book takes a while to be told, and a node that has only
		// just started may not have found it yet. A try that hangs (a lookup
		// stuck on slow peers saves nothing until it finishes) is cut short and
		// made again at once: a code typed in a second after a start was found
		// only after 108 s while one 90 s try hung (#728). Tries go on while the
		// code is still waiting.
		// A node that hasn't found the address book yet fails a try at once
		// ("failed to find any peer in table"), so the gap grows rather than
		// spending the tries in a minute: the code is told for as long as it
		// waits. The log hears of the first failure and then one a minute.
		var saidAt time.Time
		for wait := time.Duration(0); ; wait = min(max(2*wait, joinProvideGap), joinProvideGapMax) {
			select {
			case <-n.ctx.Done():
				return
			case <-time.After(wait):
			}
			if !n.joinWaiting(name) {
				return
			}
			n.host.WakeDHT(n.ctx)
			ctx, cancel := context.WithTimeout(n.ctx, joinProvideTry)
			err := n.host.DHT.Provide(ctx, joinCID(keys.find), true)
			cancel()
			if err == nil {
				n.keepJoinAnnounced(name, keys)
				return
			}
			if time.Since(saidAt) >= time.Minute {
				saidAt = time.Now()
				n.log.Info("could not tell the address book about a code that is waiting; trying again", "err", err)
			}
		}
	})
	return nil
}

// How a waiting code is told to the address book: each try has joinProvideTry,
// and the next starts joinProvideGap after one that failed, doubling up to
// joinProvideGapMax, until the code is no longer waiting.
var (
	joinProvideTry    = 30 * time.Second
	joinProvideGap    = 3 * time.Second
	joinProvideGapMax = 15 * time.Second
)

// joinReannounceEvery is how often a waiting code looks whether this server's
// relayed addresses changed since it was announced.
var joinReannounceEvery = 10 * time.Second

// keepJoinAnnounced tells the address book about a waiting code again whenever
// this server's relayed addresses change (#683): a code typed in just after a
// start was announced with none, as no relay held a place for the server yet,
// and a device behind its own router has no other way to reach it.
func (n *Node) keepJoinAnnounced(name string, keys joinKeys) {
	last := relayedKey(n.Addrs())
	for {
		select {
		case <-n.ctx.Done():
			return
		case <-time.After(joinReannounceEvery):
		}
		if !n.joinWaiting(name) {
			return
		}
		now := relayedKey(n.Addrs())
		if now == last {
			continue
		}
		ctx, cancel := context.WithTimeout(n.ctx, 90*time.Second)
		err := n.host.DHT.Provide(ctx, joinCID(keys.find), true)
		cancel()
		if err == nil {
			last = now
			n.log.Info("told the address book again about a code that is waiting: this server's relays changed")
		}
	}
}

// relayedKey is the relayed addresses in a list, as one string.
func relayedKey(addrs []string) string {
	var out []string
	for _, a := range addrs {
		if strings.Contains(a, "/p2p-circuit") {
			out = append(out, a)
		}
	}
	sort.Strings(out)
	return strings.Join(out, " ")
}

// TakesCodes says a device showing a code could find this server: the address
// book is on.
func (n *Node) TakesCodes() bool { return n.host.DHT != nil }

// JoinWaiting says a code (by its lookup key, as JoinKeysOf gives it) is still
// waiting for its device here: not taken, not given up after wrong guesses.
func (n *Node) JoinWaiting(find string) bool { return n.joinWaiting(find) }

func (n *Node) joinWaiting(name string) bool {
	n.joins.mu.Lock()
	defer n.joins.mu.Unlock()
	v := n.joins.open[name]
	return v != nil && time.Now().Before(v.expires)
}

// handleJoin answers a device that says it shows a code. Nothing is done for
// it, and nothing about the code is said to it beyond the server's own proof,
// until its proof has been checked.
func (n *Node) handleJoin(s network.Stream) {
	defer s.Close()
	_ = s.SetDeadline(time.Now().Add(n.talkWait(joinWait)))
	device := s.Conn().RemotePeer()
	addr := n.remoteOf(s, false)
	refuse := func(reason, msg string) { _ = writeMessage(s, joinChallenge{Reason: reason, Error: msg}) }
	// The same counters as invites: a stranger gets no more tries by asking another way.
	if !n.allowTry(device.String(), addr.IP) {
		n.noteRefused(s, "too many tries at a code")
		n.tries.note(refusal(device.String(), "", "code", "too-many-tries", ""))
		refuse("too-many-tries", "Too many tries. Wait a minute and try again.")
		return
	}
	var hello joinHello
	if err := readMessage(s, &hello); err != nil || hello.V != 1 {
		refuse("wrong", i18n.T("That isn't a code this server understands."))
		return
	}
	deviceNonce, err := base64.StdEncoding.DecodeString(hello.Nonce)
	if err != nil || len(deviceNonce) != joinNonceLen {
		refuse("wrong", i18n.T("That isn't a code this server understands."))
		return
	}
	// Shown from the code's own key, on behalf of the device's: only with its signature.
	listID, err := checkJoinFor(hello, device.String(), n.host.ID().String())
	if err != nil {
		refuse("wrong", i18n.T("That code was shown on behalf of a device it couldn't speak for."))
		return
	}
	n.joins.mu.Lock()
	waiting := n.joins.open[hello.Find]
	var proofKey []byte
	if waiting != nil && time.Now().Before(waiting.expires) {
		proofKey = waiting.proof
	}
	n.joins.mu.Unlock()
	if proofKey == nil || n.cfg.Enrol == nil {
		n.tries.note(refusal(device.String(), hello.Name, "code", "wrong", ""))
		refuse("wrong", i18n.T("No such code is waiting on this server."))
		return
	}
	serverNonce := make([]byte, joinNonceLen)
	if _, err := rand.Read(serverNonce); err != nil {
		refuse("refused", i18n.T("The server couldn't answer."))
		return
	}
	me := n.host.ID()
	if err := writeMessage(s, joinChallenge{OK: true, Nonce: base64.StdEncoding.EncodeToString(serverNonce),
		Proof: base64.StdEncoding.EncodeToString(joinProof(proofKey, "server", deviceNonce, serverNonce, me, device))}); err != nil {
		return
	}
	var answer joinAnswer
	if err := readMessage(s, &answer); err != nil {
		return
	}
	got, _ := base64.StdEncoding.DecodeString(answer.Proof)
	n.joins.mu.Lock()
	waiting = n.joins.open[hello.Find]
	good := waiting != nil && time.Now().Before(waiting.expires) && hmac.Equal(got, joinProof(waiting.proof, "device", deviceNonce, serverNonce, me, device))
	secret, gaveUp := "", false
	switch {
	case good:
		secret = waiting.secret
		delete(n.joins.open, hello.Find) // once
	case waiting != nil:
		// Someone who found the lookup key and is guessing at the code: the
		// code is given up after a few, and its device shows another.
		if waiting.wrong++; waiting.wrong >= maxJoinWrong {
			delete(n.joins.open, hello.Find)
			gaveUp = true
		}
	}
	n.joins.mu.Unlock()
	if good || gaveUp {
		n.DevicesChanged() // a code taken or given up: its own key leaves the list its relays hear
	}
	if !good {
		n.noteRefused(s, "a wrong proof for a code")
		n.tries.note(refusal(device.String(), hello.Name, "code", "wrong", ""))
		_ = writeMessage(s, EnrolResponse{Reason: "wrong", Error: "That code isn't right."})
		return
	}
	ctx, cancel := context.WithTimeout(n.ctx, 10*time.Second)
	defer cancel()
	res := n.cfg.Enrol(ctx, listID, EnrolRequest{V: 1, Secret: secret, Name: hello.Name, Platform: hello.Platform, FromJoin: true}, addr.IP)
	if res.OK {
		res.Addrs = n.Addrs()
	}
	n.noteEnrolled(device.String(), hello.Name, "code", res)
	_ = writeMessage(s, res)
}

// ---------------------------------------------------------------- the device's side

// JoinConfig is what a device that shows a code looks for its server with.
type JoinConfig struct {
	Seed     []byte // this device's key
	Code     string // as NewJoinCode made it
	Name     string // what to call the device in the server's list
	Platform string
	// Layers: the address book can't be left out, as it is how the server is
	// found; relays and hole punching are how a server behind a router is reached.
	Layers       Layers
	StaticRelays []string

	// For tests: see HostConfig. Every is how long to wait between looks.
	Bootstrap []peer.AddrInfo
	Local     bool
	Listen    []string
	Every     time.Duration
}

// JoinResult is the server found, and its answer.
type JoinResult struct {
	ServerID string `json:"serverId"`
	EnrolResponse
}

// Join waits until a server has been told this device's code, finds it, and
// has this device's key put on its list. It returns when that has happened,
// when the server refused, or when ctx ends (give it the code's fifteen
// minutes). The node it runs is its own and is gone when it returns: what
// comes back is what a connection is then started with.
func Join(ctx context.Context, cfg JoinConfig) (JoinResult, error) {
	code, err := CleanJoinCode(cfg.Code)
	if err != nil {
		return JoinResult{}, err
	}
	layers := cfg.Layers
	layers.DHT, layers.PortMap, layers.IPv6 = true, false, false
	h, err := NewHost(HostConfig{Seed: cfg.Seed, Layers: layers, StaticRelays: cfg.StaticRelays, Bootstrap: cfg.Bootstrap, Local: cfg.Local, Listen: cfg.Listen})
	if err != nil {
		return JoinResult{}, err
	}
	defer h.Close()
	keys := deriveJoin(code)
	key := joinCID(keys.find)
	// The code's own key, for a server found but not reached with this device's own: one whose only way in
	// is its own relay, which admits this device only once it is listed. Made when first wanted.
	var eh *Host
	defer func() {
		if eh != nil {
			_ = eh.Close()
		}
	}()
	viaRelay := func(fctx context.Context, found peer.AddrInfo) (JoinResult, joinVerdict) {
		if eh == nil {
			el := layers
			el.DHT = false // it only goes where the device's own node found the server
			var err error
			if eh, err = NewHost(HostConfig{Seed: JoinEnrolSeed(keys.find), Layers: el, StaticRelays: cfg.StaticRelays, Local: cfg.Local, Listen: cfg.Listen}); err != nil {
				eh = nil
				return JoinResult{}, joinLater
			}
		}
		found.Addrs = append(found.Addrs, h.Peerstore().Addrs(found.ID)...)
		return joinWith(fctx, eh, found, keys, cfg, cfg.Seed)
	}
	every := cfg.Every
	if every <= 0 {
		every = 4 * time.Second
	}
	// A node that announced itself under the key and couldn't prove it knows
	// the code is not asked twice.
	liars := map[peer.ID]bool{h.ID(): true}
	for {
		h.WakeDHT(ctx) // a TV that has only just started knows nobody yet either
		fctx, cancel := context.WithTimeout(ctx, 30*time.Second)
		for found := range h.DHT.FindProvidersAsync(fctx, key, 8) {
			if liars[found.ID] {
				continue
			}
			res, verdict := joinWith(fctx, h, found, keys, cfg, nil)
			if verdict == joinLater {
				res, verdict = viaRelay(fctx, found)
			}
			switch verdict {
			case joinDone:
				cancel()
				return res, nil
			case joinNotIt:
				liars[found.ID] = true
			case joinLater:
			}
		}
		cancel()
		select {
		case <-ctx.Done():
			return JoinResult{}, errors.New("no server took the code in time")
		case <-time.After(every):
		}
		if every < 10*time.Second {
			every += time.Second
		}
	}
}

type joinVerdict int

const (
	joinDone  joinVerdict = iota // the server answered: yes, or a no that is final
	joinNotIt                    // whoever this is, it doesn't know the code
	joinLater                    // couldn't be reached or asked just now
)

// joinWith asks one server whether it waits for this code. asDevice is the
// device's own seed when h is the code's own key, speaking for it.
func joinWith(ctx context.Context, h *Host, found peer.AddrInfo, keys joinKeys, cfg JoinConfig, asDevice []byte) (JoinResult, joinVerdict) {
	cctx, cancel := context.WithTimeout(ctx, 25*time.Second)
	defer cancel()
	if len(found.Addrs) == 0 && h.DHT != nil {
		if ai, err := h.DHT.FindPeer(cctx, found.ID); err == nil {
			found.Addrs = ai.Addrs
		}
	}
	if len(found.Addrs) == 0 && len(h.Peerstore().Addrs(found.ID)) == 0 {
		// Nowhere to try: the code's own key has no address book (it goes only where the device's own node
		// found the server), and none came with the server. Try again on the next round.
		return JoinResult{}, joinLater
	}
	h.Peerstore().AddAddrs(found.ID, found.Addrs, peerstore.TempAddrTTL)
	// A server behind its router is reached through a relay: a limited connection, which is all a code's
	// four small messages need (#683). Without this, libp2p refuses to hand one over.
	if err := h.Connect(network.WithAllowLimitedConn(cctx, "wittymedia"), peer.AddrInfo{ID: found.ID}); err != nil {
		return JoinResult{}, joinLater
	}
	s, err := h.NewStream(network.WithAllowLimitedConn(cctx, "wittymedia"), found.ID, ProtoJoin)
	if errors.Is(err, msmux.ErrNotSupported[protocol.ID]{}) {
		return JoinResult{}, joinNotIt // not a WittyMediaServer that takes codes
	}
	if err != nil {
		// The connection went as the stream was asked for: the server's router closing what reached it
		// directly, say, which a relay will carry instead. Not a reason never to ask it again.
		return JoinResult{}, joinLater
	}
	defer s.Close()
	_ = s.SetDeadline(time.Now().Add(20 * time.Second))
	deviceNonce := make([]byte, joinNonceLen)
	if _, err := rand.Read(deviceNonce); err != nil {
		return JoinResult{}, joinLater
	}
	hello := joinHello{V: 1, Find: hex.EncodeToString(keys.find), Nonce: base64.StdEncoding.EncodeToString(deviceNonce),
		Name: cfg.Name, Platform: cfg.Platform}
	if asDevice != nil {
		own, err := IDFromSeed(asDevice)
		if err != nil {
			return JoinResult{}, joinLater
		}
		sig, err := SignEnrolFor(asDevice, found.ID.String(), h.ID().String())
		if err != nil {
			return JoinResult{}, joinLater
		}
		hello.Device, hello.DeviceSig = own, sig
	}
	if err := writeMessage(s, hello); err != nil {
		return JoinResult{}, joinLater
	}
	var challenge joinChallenge
	if err := readMessage(s, &challenge); err != nil {
		return JoinResult{}, joinLater
	}
	if !challenge.OK {
		if challenge.Reason == "too-many-tries" {
			return JoinResult{}, joinLater
		}
		return JoinResult{}, joinNotIt
	}
	serverNonce, err1 := base64.StdEncoding.DecodeString(challenge.Nonce)
	theirs, err2 := base64.StdEncoding.DecodeString(challenge.Proof)
	if err1 != nil || err2 != nil || len(serverNonce) != joinNonceLen ||
		!hmac.Equal(theirs, joinProof(keys.proof, "server", deviceNonce, serverNonce, found.ID, h.ID())) {
		// It announced itself under the code's key without knowing the code.
		// It is told nothing more.
		_ = s.Reset()
		return JoinResult{}, joinNotIt
	}
	if err := writeMessage(s, joinAnswer{Proof: base64.StdEncoding.EncodeToString(joinProof(keys.proof, "device", deviceNonce, serverNonce, found.ID, h.ID()))}); err != nil {
		return JoinResult{}, joinLater
	}
	var res EnrolResponse
	if err := readMessage(s, &res); err != nil {
		return JoinResult{}, joinLater
	}
	// The server that knows the code has spoken: its yes or its no is the answer.
	if len(res.Addrs) == 0 {
		res.Addrs = addrStrings(h.Peerstore().Addrs(found.ID))
	}
	return JoinResult{ServerID: found.ID.String(), EnrolResponse: res}, joinDone
}
