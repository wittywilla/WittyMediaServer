// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"fmt"
	"net/http"
	"strings"
	"sync"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/auth"
	"github.com/wittywilla/wittymediaserver/internal/ffmpeg"
	"github.com/wittywilla/wittymediaserver/internal/remote"
)

// Who a request comes from, and what the server does about that: the first
// thing every request meets. All of it reads one prepared snapshot of the
// settings, so it costs no database lookups.

// netState is the part of the remote access settings requests need, rebuilt
// whenever they change.
type netState struct {
	policy     *remote.Policy
	on         bool // outside connections are allowed
	forced     bool // ... because the config file or command line says so
	cfg        remoteSettings
	publicURL  string // where the server is reached from outside ("" = unknown)
	publicHost string
	capBits    int64  // stream limit away from home, in bits per second
	capTag     string // names those limits in stream IDs
}

// NetPolicy is the owner's current choices about networks.
func (s *Server) NetPolicy() *remote.Policy { return s.state().policy }

func (s *Server) state() *netState {
	if st := s.netState.Load(); st != nil {
		return st
	}
	return &netState{}
}

// clientFrom is the request's sender, as identify decided. A request that did
// not pass through it believes no forwarded header.
func clientFrom(r *http.Request) remote.Client {
	if c, ok := r.Context().Value(clientKey).(remote.Client); ok {
		return c
	}
	return (*remote.Policy)(nil).Resolve(r)
}

func (s *Server) identify(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		c := s.state().policy.Resolve(r)
		if !c.Where.AtHome() && !c.P2P {
			// A peer-to-peer connection says nothing about whether the address
			// and certificate in Settings work, which is what this records.
			s.outside.note(c)
		}
		next.ServeHTTP(w, r.WithContext(context.WithValue(r.Context(), clientKey, c)))
	})
}

// gate keeps everything away from home out until the owner turned remote
// access on, whatever the router or the firewall happens to let through. Once
// on, the internet is only welcome over HTTPS: a password must never cross it
// in the clear. (A VPN encrypts by itself.)
func (s *Server) gate(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		c := clientFrom(r)
		if c.Where.AtHome() {
			next.ServeHTTP(w, r)
			return
		}
		st := s.state()
		// A peer-to-peer connection only exists while its own switch is on, and
		// is let in by the device list, so it doesn't need the other switch.
		// Everything else about being away from home still applies to it.
		if !st.on && !(c.P2P && s.p2pOn()) {
			s.refuse(w, r, "This server is only available on its home network.")
			return
		}
		if plainAway(r) {
			// The owner may accept the risk, knowingly: see Settings, Remote Access.
			// Sessions that cross like this are marked (notePlainSession).
			allowed := st.cfg.AllowPlainAway
			if allowed {
				s.outside.notePlainAllowed()
			} else {
				s.outside.notePlain()
			}
			if (r.Method == http.MethodGet || r.Method == http.MethodHead) && strings.HasPrefix(st.publicURL, "https://") {
				// Not RequestURI: for a request line without a leading slash that gives
				// the text as it came, and "https://here" + "@elsewhere/" is elsewhere.
				to := st.publicURL + r.URL.EscapedPath()
				if r.URL.RawQuery != "" {
					to += "?" + r.URL.RawQuery
				}
				http.Redirect(w, r, to, http.StatusPermanentRedirect)
				return
			}
			if !allowed {
				s.refuse(w, r, "This server only accepts encrypted connections from outside its home network.")
				return
			}
		}
		next.ServeHTTP(w, r)
	})
}

// plainAway: the request came from the internet without encryption. The word of a proxy the
// owner hasn't named is good enough here when that proxy is at home or on this machine: the
// stretch from it to this server doesn't cross the internet. A connection that itself comes
// from the internet is what it is, whatever its headers claim.
func plainAway(r *http.Request) bool {
	c := clientFrom(r)
	if c.Where != remote.Internet || c.Secure {
		return false
	}
	return !(c.Unverified && remote.SecureHint(r) && (&remote.Policy{}).Classify(c.Peer).AtHome())
}

// notePlainSession marks a session whose token just crossed the internet
// unencrypted, which also cuts its life to a day, and logs the first time.
func (s *Server) notePlainSession(r *http.Request, token string) {
	if token == "" || auth.IsStreamToken(token) || !plainAway(r) {
		return
	}
	if s.Auth.MarkPlainAway(r.Context(), token) {
		s.Log.WarnContext(r.Context(), "a sign-in crossed the internet unencrypted, because unencrypted connections from away are allowed: anyone on the way may have it. It ends within a day, or end it now in Settings, Remote Access",
			"cat", "remote", "from", clientFrom(r).IP.String(), "session", auth.SessionID(token))
	}
}

// noteP2PSession ties a sign-in used over a peer-to-peer connection to the
// device it came from: taking that device off the list signs it out too.
func (s *Server) noteP2PSession(r *http.Request, token string) {
	if token == "" || auth.IsStreamToken(token) {
		return
	}
	if c := clientFrom(r); c.P2P && c.P2PDevice != "" {
		s.Auth.MarkP2PDevice(r.Context(), token, c.P2PDevice)
	}
}

func (s *Server) refuse(w http.ResponseWriter, r *http.Request, msg string) {
	if strings.HasPrefix(r.URL.Path, "/api/") {
		writeErr(w, 403, msg)
		return
	}
	w.Header().Set("Content-Type", "text/plain; charset=utf-8")
	w.Header().Set("Cache-Control", "no-store")
	w.WriteHeader(403)
	_, _ = w.Write([]byte(msg + "\n"))
}

// touchSession keeps the list of signed-in devices up to date.
func (s *Server) touchSession(r *http.Request, token string) {
	if token == "" || auth.IsStreamToken(token) { // not a signed-in device
		return
	}
	c := clientFrom(r)
	p := r.URL.Path
	streaming := strings.HasPrefix(p, "/api/hls/") || strings.HasSuffix(p, "/file") || strings.HasSuffix(p, "/stream")
	s.Auth.Touch(r.Context(), token, c.IP.String(), c.Where.String(), viaName(c, r), streaming)
	s.notePlainSession(r, token)
	s.noteP2PSession(r, token)
}

func viaName(c remote.Client, r *http.Request) string {
	switch {
	case c.P2P && c.P2PRelayed:
		return "p2p-relay"
	case c.P2P:
		return "p2p"
	case c.Proxied || c.Unverified:
		return "proxy"
	case r.TLS != nil:
		return "https"
	}
	return "http"
}

// ---------------------------------------------------------------- limits on streams

// remoteCaps returns the limits for a viewer away from home (none at home).
//
// Through a relay the relay's own limits count too: the picture size it asks
// streams to keep to, and a data rate that fits through its speed limit and
// this server's (relayKbps), so that a film is made small enough to play
// smoothly rather than sent as it is and stalled by the relay's pacing.
func (s *Server) remoteCaps(r *http.Request) (maxHeight int, rate string) {
	c := clientFrom(r)
	if c.Where.AtHome() {
		return 0, ""
	}
	st := s.state()
	maxHeight, rate = st.cfg.MaxHeight, st.cfg.MaxBitrate
	if c.P2P && c.P2PRelayed {
		h, bps := s.p2pRelayCaps(c.P2PRelay)
		if h > 0 && (maxHeight == 0 || h < maxHeight) {
			maxHeight = h
		}
		if cur := ffmpeg.ParseRate(rate); bps > 0 && (cur <= 0 || bps < cur) {
			rate = fmt.Sprintf("%dk", bps/1000)
		}
	}
	return maxHeight, rate
}

// fitsCap: a file can be sent as it is without going over the limit.
func (s *Server) fitsCap(r *http.Request, size int64, seconds float64) bool {
	_, rate := s.remoteCaps(r)
	limit := ffmpeg.ParseRate(rate)
	if limit <= 0 {
		return true
	}
	return seconds > 0 && size > 0 && float64(size)*8/seconds <= float64(limit)
}

// capWriter enforces the limit on what is actually sent, so a file can't be
// fetched faster than the limit by asking for it directly. A little room stays
// above the limit: streams made to the limit can't go over it anyway, and
// players need to get ahead of what they show.
func (s *Server) capWriter(w http.ResponseWriter, r *http.Request) http.ResponseWriter {
	_, rate := s.remoteCaps(r)
	if limit := ffmpeg.ParseRate(rate); limit > 0 {
		return remote.Throttle(r.Context(), w, limit+limit/4)
	}
	return w
}

// capTag names a viewer's limits for disc stream IDs (nothing for no limits).
func (s *Server) capTag(r *http.Request) string {
	if h, rate := s.remoteCaps(r); h > 0 || rate != "" {
		return s.state().capTag
	}
	return ""
}

// ---------------------------------------------------------------- what was seen from outside

// outsideSeen remembers the latest connections from away from home, the
// evidence behind the status in Settings. Memory only: addresses are not kept.
type outsideSeen struct {
	mu        sync.Mutex
	internet  time.Time
	vpn       time.Time
	proxied   time.Time
	plain     time.Time // refused for being unencrypted
	plainOK   time.Time // let in unencrypted, by the owner's choice
	unverPeer string    // a machine that passes on requests without being trusted
	unverAt   time.Time
}

func (o *outsideSeen) note(c remote.Client) {
	now := time.Now()
	o.mu.Lock()
	defer o.mu.Unlock()
	switch {
	case c.Where == remote.VPN:
		o.vpn = now
	case c.Where == remote.Internet && c.Secure && !c.Unverified:
		// Only this is evidence that the way in works: a plain or forged
		// request proves nothing, and can even be sent from inside the home.
		o.internet = now
	}
	if c.Proxied {
		o.proxied = now
	}
	// Only a machine on the home network can be a proxy worth suggesting: on
	// the internet, anyone can send these headers to have their address shown
	// to the owner as something to trust.
	if c.Unverified && (&remote.Policy{}).Classify(c.Peer).AtHome() {
		o.unverPeer, o.unverAt = c.Peer.String(), now
	}
}

func (o *outsideSeen) notePlain() {
	o.mu.Lock()
	o.plain = time.Now()
	o.mu.Unlock()
}

func (o *outsideSeen) notePlainAllowed() {
	o.mu.Lock()
	o.plainOK = time.Now()
	o.mu.Unlock()
}

func unixOr0(t time.Time) int64 {
	if t.IsZero() {
		return 0
	}
	return t.Unix()
}
