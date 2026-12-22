// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package modules

import (
	"context"
	"crypto/rand"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"net/http"
	"net/http/httputil"
	"net/url"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/bufpool"
	"github.com/wittywilla/wittymodule"
	"github.com/wittywilla/wittymodule/service"
)

// A service is a module that stays running while it's in use, for what one call at a time down a
// pipe can't do: a game has calls that overlap and connections a browser makes straight to it. It
// listens on this machine only, with a secret for each start. It starts on first use, and leaves
// a while after the last use, unless it says it's still busy.

const (
	// serviceStart is how long a service has to say where it is.
	serviceStart = 30 * time.Second
	// serviceLook is how often a running service's process is checked on as it's used.
	serviceLook = 5 * time.Second
	// serviceIdle is how long a service stays with nothing to do.
	serviceIdle = 5 * time.Minute
	// serviceWatch is how often that's looked at.
	serviceWatch = time.Minute
)

// serviceClient has no proxy and no time limit of its own: what's at the other end is on this
// machine, and each call has its own deadline.
var serviceClient = &http.Client{Transport: &http.Transport{
	Proxy:               nil,
	DialContext:         (&net.Dialer{Timeout: 5 * time.Second}).DialContext,
	MaxIdleConnsPerHost: 4,
	IdleConnTimeout:     time.Minute,
}}

// runningService is a service in use.
type runningService struct {
	a       *Attached
	conn    *service.Conn
	version string

	mu     sync.Mutex
	last   time.Time // the last time it was asked for
	looked time.Time // the last time its process was checked
	notify map[string]func(json.RawMessage)
	// calls is how many calls the server has under way to it (Using): a service answering one,
	// however long it takes, isn't idle.
	calls int // guarded by the manager's svcMu
}

// Using marks a call to a module's service under way, for as long as it takes (a scan call that
// groups a whole library): the service isn't stopped as idle meanwhile, whatever it says when
// asked whether it's busy. The func it returns ends it. A service not running yet is started by
// the call itself, and is marked once it is.
func (m *Manager) Using(id string) (done func()) {
	m.svcMu.Lock()
	defer m.svcMu.Unlock()
	s := m.services[id]
	if s == nil {
		return func() {}
	}
	s.calls++
	return func() {
		m.svcMu.Lock()
		defer m.svcMu.Unlock()
		s.calls--
		s.last = time.Now()
	}
}

// ServiceConn finds a module's service, starting it if need be. It is what service.Dial is set to.
func (m *Manager) ServiceConn(id string) (*service.Conn, error) {
	m.svcMu.Lock()
	defer m.svcMu.Unlock()
	now := time.Now()
	s := m.services[id]
	if s != nil && s.version != m.VersionInUse(id) {
		s.a.Close() // a new version, or none: the next call uses what's in use now
		delete(m.services, id)
		s = nil
	}
	if s != nil && now.Sub(s.looked) > serviceLook {
		s.looked = now
		// The helper protocol's pipe says whether the process is still there.
		if _, err := s.a.Call(service.MethodStart, nil, nil); err != nil {
			s.a.Close()
			delete(m.services, id)
			s = nil
		}
	}
	if s == nil {
		a := m.Attach(id, serviceStart)
		if a == nil {
			return nil, m.missing(id)
		}
		// Started only here, with where its host API is: a call never starts it again bare,
		// which would leave it with no host API (it answers "older than module API 5").
		a.p.once = true
		if serviceReachesHost[id] && !a.p.strict {
			// It listens on this machine and calls the host API back, which a sandbox without a
			// network refuses; its helpers, which read the discs, still have none.
			a.p.network = true
		}
		var started service.Started
		ns := &runningService{a: a, version: a.Version(), looked: now, notify: map[string]func(json.RawMessage){}}
		a.OnNotify(ns.heard)
		var params any
		if m.hostURL != "" {
			// Where its host API is, and a secret for this start (module API 5).
			tok := newHostToken()
			m.hostMu.Lock()
			for t, owner := range m.hostTokens {
				if owner == id {
					delete(m.hostTokens, t) // the last start's secret is no use now
				}
			}
			m.hostTokens[tok] = id
			m.hostMu.Unlock()
			params = service.StartParams{Host: m.hostURL, HostToken: tok, Offers: Offers()}
		}
		if _, err := a.Call(service.MethodStart, params, &started); err != nil {
			a.Close()
			return nil, err
		}
		u, err := url.Parse(started.URL)
		if err != nil || u.Scheme != "http" || !loopback(u.Hostname()) {
			a.Close()
			err := errors.New("its service isn't on this machine")
			a.failedNow(err)
			return nil, err
		}
		// A version of API 5 is set up once, at its first start: its own data, a move from
		// what the server kept before. It isn't used until that went through.
		if err := m.integrate(id, a); err != nil {
			a.Close()
			a.failedNow(err)
			return nil, err
		}
		ns.conn = &service.Conn{Base: u, Token: started.Token, Client: serviceClient}
		s = ns
		m.services[id] = s
		service.RunStarted(id, ns.conn)
		if !m.svcWatching {
			m.svcWatching = true
			go m.watchServices()
		}
	}
	s.last = now
	return s.conn, nil
}

func loopback(host string) bool {
	ip := net.ParseIP(host)
	return ip != nil && ip.IsLoopback()
}

// heard passes on what a service says unasked, to whoever asked to hear it.
func (s *runningService) heard(method string, params json.RawMessage) {
	s.mu.Lock()
	fn := s.notify[method]
	s.mu.Unlock()
	if fn != nil {
		fn(params)
	}
}

// OnServiceNotify hears one kind of thing a module's running service says unasked. It lasts
// until the service next starts. fn must not block.
func (m *Manager) OnServiceNotify(id, method string, fn func(json.RawMessage)) error {
	if _, err := m.ServiceConn(id); err != nil {
		return err
	}
	m.svcMu.Lock()
	s := m.services[id]
	m.svcMu.Unlock()
	if s == nil {
		return m.missing(id)
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	s.notify[method] = fn
	return nil
}

// watchServices stops what has nothing to do, unless it says it's busy.
func (m *Manager) watchServices() {
	t := time.NewTicker(serviceWatch)
	defer t.Stop()
	for range t.C {
		m.svcMu.Lock()
		if len(m.services) == 0 {
			m.svcWatching = false
			m.svcMu.Unlock()
			return
		}
		idle := m.idleServices(time.Now())
		m.svcMu.Unlock()
		for id, s := range idle {
			if busy(s.conn) {
				continue
			}
			m.svcMu.Lock()
			if m.services[id] == s && s.calls == 0 && time.Since(s.last) > serviceIdle {
				delete(m.services, id)
				s.a.Close()
			}
			m.svcMu.Unlock()
		}
	}
}

// idleServices are the services with nothing to do: none of the server's calls under way, and
// not asked for in serviceIdle. svcMu is held.
func (m *Manager) idleServices(now time.Time) map[string]*runningService {
	idle := map[string]*runningService{}
	for id, s := range m.services {
		if s.calls == 0 && now.Sub(s.last) > serviceIdle {
			idle[id] = s
		}
	}
	return idle
}

// busy asks a service. One that can't say counts as busy, since stopping it could end a game.
func busy(c *service.Conn) bool {
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	var b bool
	if err := c.Call(ctx, service.CallBusy, nil, nil, nil, []any{&b}); err != nil {
		var ce *service.CallError
		if errors.As(err, &ce) && ce.Code == "unknown-method" {
			return false
		}
		return true
	}
	return b
}

// ServiceProxy passes a request through to a module's service, connections that stay open
// included. The server has already decided this person may make it.
func (m *Manager) ServiceProxy(id string, w http.ResponseWriter, r *http.Request, path string) error {
	c, err := m.ServiceConn(id)
	if err != nil {
		return err
	}
	ProxyToService(c, w, r, path, func(err error) {
		m.log.Warn("modules: passing a request to a service", "module", id, "err", err)
	})
	return nil
}

// Headers a module's service is told who is asking by. Only the server sets them: whatever a
// browser sent under these names, or any other X-Witty- name, never reaches a module.
const (
	HeaderUser  = "X-Witty-User"  // the signed-in account's id
	HeaderAdmin = "X-Witty-Admin" // "1" for an administrator
)

type identityKey struct{}

type identity struct {
	user  int64
	admin bool
}

// WithIdentity has a request passed to a module say who is asking. The server calls it after
// its own sign-in check; nothing a client sends can stand in for it.
func WithIdentity(ctx context.Context, user int64, admin bool) context.Context {
	return context.WithValue(ctx, identityKey{}, identity{user, admin})
}

// stripWitty removes every X-Witty- header: the service token and identity are the server's
// alone to set.
func stripWitty(h http.Header) {
	for k := range h {
		if strings.HasPrefix(http.CanonicalHeaderKey(k), "X-Witty-") {
			delete(h, k)
		}
	}
}

// ProxyToService passes a request through to path on a running service, WebSocket upgrades
// included. Inbound X-Witty- headers are always dropped; the token, and the identity from
// WithIdentity if any, are set afresh. onErr hears a failure to reach it; modify, if given,
// may change the service's answer before it is sent on.
func ProxyToService(c *service.Conn, w http.ResponseWriter, r *http.Request, path string, onErr func(error), modify ...func(*http.Response) error) {
	var m func(*http.Response) error
	if len(modify) > 0 {
		m = modify[0]
	}
	ProxyToServiceWith(c, w, r, path, nil, onErr, m)
}

// ProxyToServiceWith is ProxyToService with more of the server's own X-Witty- headers, set
// after every one the browser sent is dropped (a module route's item and features).
func ProxyToServiceWith(c *service.Conn, w http.ResponseWriter, r *http.Request, path string, extra http.Header, onErr func(error), modify func(*http.Response) error) {
	p := &httputil.ReverseProxy{
		BufferPool: bufpool.Copy, // a game's picture and sound go through here all the while it is played
		Rewrite: func(pr *httputil.ProxyRequest) {
			pr.Out.URL.Scheme, pr.Out.URL.Host = c.Base.Scheme, c.Base.Host
			pr.Out.URL.Path, pr.Out.URL.RawPath = path, ""
			pr.Out.Host = c.Base.Host
			stripWitty(pr.Out.Header)
			pr.Out.Header.Set(service.TokenHeader, c.Token)
			if id, ok := pr.In.Context().Value(identityKey{}).(identity); ok && id.user > 0 {
				pr.Out.Header.Set(HeaderUser, strconv.FormatInt(id.user, 10))
				if id.admin {
					pr.Out.Header.Set(HeaderAdmin, "1")
				}
			}
			for k, vs := range extra {
				if strings.HasPrefix(http.CanonicalHeaderKey(k), "X-Witty-") && k != service.TokenHeader {
					pr.Out.Header[http.CanonicalHeaderKey(k)] = vs
				}
			}
		},
		Transport:     serviceClient.Transport,
		FlushInterval: -1,
		ErrorHandler: func(w http.ResponseWriter, _ *http.Request, err error) {
			if onErr != nil {
				onErr(err)
			}
			http.Error(w, "the module isn't answering", http.StatusBadGateway)
		},
	}
	if c.Client != nil && c.Client.Transport != nil {
		p.Transport = c.Client.Transport
	}
	if modify != nil {
		p.ModifyResponse = modify
	}
	p.ServeHTTP(w, r)
}

// closeServices stops every service, as the server stops.
// stopService ends a module's running service, if it has one, and waits for its process to go.
// On Windows a running program's file can't be deleted or replaced, so whatever removes or
// replaces a version's folder stops it first. A later call starts it again. Never call it with
// m.mu held: svcMu comes first.
func (m *Manager) stopService(id string) {
	m.svcMu.Lock()
	defer m.svcMu.Unlock()
	if s := m.services[id]; s != nil {
		delete(m.services, id)
		s.a.Close()
	}
}

func (m *Manager) closeServices() {
	m.svcMu.Lock()
	defer m.svcMu.Unlock()
	for id, s := range m.services {
		delete(m.services, id)
		s.a.Close()
	}
}

const tunerID = "wittytuner"

// The permissions each kind of module may be given, if its signed manifest asks. Everything else
// gets none, so a file that takes over a parser has nowhere to send anything and nothing to run.
// Only modules this project publishes are listed: a fork or anyone else's gets none of these.
var mayHave = map[string]map[string]bool{
	tunerID:       {wittymodule.PermissionNetwork: true, wittymodule.PermissionPrograms: true, wittymodule.PermissionDevices: true, wittymodule.PermissionData: true},
	"wittydvd":    {wittymodule.PermissionData: true},
	"wittybluray": {wittymodule.PermissionPrograms: true, wittymodule.PermissionData: true},
	"wittyplay":   {wittymodule.PermissionNetwork: true, wittymodule.PermissionPrograms: true, wittymodule.PermissionDevices: true, wittymodule.PermissionData: true},
	"wittycouch":  {wittymodule.PermissionNetwork: true, wittymodule.PermissionPrograms: true, wittymodule.PermissionData: true},
	"wittyrigs":   {wittymodule.PermissionNetwork: true, wittymodule.PermissionPrograms: true, wittymodule.PermissionData: true},
	// WittyPhotos' service reaches nothing but the server: the network is what lets it listen
	// for the server on this machine (the sandbox allows no socket without it).
	"wittyphotos": {wittymodule.PermissionNetwork: true, wittymodule.PermissionData: true},
}

// serviceReachesHost are the modules whose service, and only their service, may reach the
// network: the disc modules, whose helpers read untrusted disc images with no network at all, and
// whose services only listen on this machine and ask the host API (module API 5). No system's
// sandbox here can allow this machine's own address alone, so the service process has the
// network a module with that permission has; it reads no disc.
var serviceReachesHost = map[string]bool{"wittydvd": true, "wittybluray": true, "wittycd": true}

// Call asks a module's helper one thing. Without a version in use, it says which is missing.
func (m *Manager) Call(id, method string, params, out any) ([]byte, error) {
	b, err, handled := m.call(id, method, params, out)
	if !handled {
		return nil, m.missing(id)
	}
	return b, err
}

// UseServices connects the service package to this manager, which stubs reach modules through.
func (m *Manager) UseServices() {
	service.Dial = m.ServiceConn
	service.Proxy = m.ServiceProxy
	service.Subscribe = m.OnServiceNotify
	service.Running = func(id string) bool {
		m.svcMu.Lock()
		defer m.svcMu.Unlock()
		return m.services[id] != nil
	}
}

// Capability is a fact from the manifest of the version in use.
func (m *Manager) Capability(id, name string) []string {
	m.mu.Lock()
	defer m.mu.Unlock()
	if e := m.mods[id]; e != nil {
		return e.man.Capabilities[name]
	}
	return nil
}

// SetHost says where this server's host API listens (module API 5): services started from
// now on are told it, with a secret of their own.
func (m *Manager) SetHost(url string) {
	m.svcMu.Lock()
	m.hostURL = url
	m.svcMu.Unlock()
	m.hostMu.Lock()
	defer m.hostMu.Unlock()
	if m.hostTokens == nil {
		m.hostTokens = map[string]string{}
	}
}

// HostModule is the module a host API secret was given to, if any.
func (m *Manager) HostModule(token string) (string, bool) {
	if token == "" {
		return "", false
	}
	m.hostMu.Lock()
	defer m.hostMu.Unlock()
	for t, id := range m.hostTokens {
		if subtle.ConstantTimeCompare([]byte(t), []byte(token)) == 1 {
			return id, true
		}
	}
	return "", false
}

func newHostToken() string {
	b := make([]byte, 32)
	if _, err := rand.Read(b); err != nil {
		panic(err)
	}
	return hex.EncodeToString(b)
}

// Libraries are the kinds of library a module's version in use says it serves: what it may
// ask the host API about.
func (m *Manager) Libraries(id string) []string {
	m.mu.Lock()
	defer m.mu.Unlock()
	if e := m.mods[id]; e != nil && e.man != nil && e.dir != "" {
		return append([]string(nil), e.man.Libraries...)
	}
	return nil
}

// Requires are the modules a module's version in use is built on (module.json requires).
func (m *Manager) Requires(id string) []string {
	m.mu.Lock()
	defer m.mu.Unlock()
	if e := m.mods[id]; e != nil && e.man != nil && e.dir != "" {
		return append([]string(nil), e.man.Requires...)
	}
	return nil
}

// integrate makes the lifecycle call a version in use hasn't had yet: install for the first
// version of API 5, upgrade when the version changed. A module that asks for neither is
// simply noted as set up.
func (m *Manager) integrate(id string, a *Attached) error {
	m.mu.Lock()
	e := m.mods[id]
	if e == nil || e.man == nil || e.dir == "" {
		m.mu.Unlock()
		return nil
	}
	in, ver, prev, dir := e.integ, e.man.Version, e.state.Integrated, e.dir
	m.mu.Unlock()
	if in == nil {
		return nil
	}
	// Set up by version and by what its integration.json says: a build of the same version that
	// keeps data it didn't before (a developer's) is set up too.
	mark := ver
	if b, err := os.ReadFile(filepath.Join(dir, wittymodule.IntegrationFile)); err == nil {
		sum := sha256.Sum256(b)
		mark = ver + "#" + hex.EncodeToString(sum[:6])
	}
	if prev == mark {
		return nil
	}
	from, _, _ := strings.Cut(prev, "#")
	call := ""
	if l := in.Lifecycle; l != nil {
		switch {
		case prev == "" && l.Install:
			call = wittymodule.CallInstall
		case prev != "" && l.Upgrade:
			call = wittymodule.CallUpgrade
		}
	}
	if call != "" {
		if _, err := a.Call(call, wittymodule.LifecycleArgs{From: from, To: ver}, nil); err != nil {
			m.log.Warn("modules: a version's setup failed", "cat", "modules", "module", id, "version", ver, "call", call, "err", err)
			return fmt.Errorf("setting up %s %s failed: %w", id, ver, err)
		}
		m.log.Info("modules: a version was set up", "cat", "modules", "module", id, "version", ver, "call", call, "from", prev)
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	if e.man != nil && e.man.Version == ver {
		e.state.Integrated = mark
		return m.saveState()
	}
	return nil
}

// Uninstall tells a module of API 5 it is being taken off this server, and whether to keep its
// data, before it goes. A module that doesn't answer the call, or isn't running, is let go:
// its data folder stays unless the server removes it.
func (m *Manager) Uninstall(id string, keepData bool) error {
	in := m.Integration(id)
	if in == nil || in.Lifecycle == nil || in.Lifecycle.Uninstall == "" {
		return nil
	}
	if _, err := m.ServiceConn(id); err != nil {
		return nil // not running and can't be started: nothing to tell
	}
	m.svcMu.Lock()
	s := m.services[id]
	m.svcMu.Unlock()
	if s == nil {
		return nil
	}
	_, err := s.a.Call(wittymodule.CallUninstall, wittymodule.LifecycleArgs{KeepData: keepData}, nil)
	m.stopService(id) // it is going: its program mustn't keep its folder (Windows locks it)
	return err
}

// serviceCall makes a helper-protocol call to a module's running service, starting it if need be:
// for a module of API 5, whose service has its data and its host API. handled is false when there
// is no service to ask.
func (m *Manager) serviceCall(id, method string, params, out any) (blob []byte, err error, handled bool) {
	for try := 0; ; try++ {
		if _, err := m.ServiceConn(id); err != nil {
			return nil, nil, false
		}
		m.svcMu.Lock()
		s := m.services[id]
		m.svcMu.Unlock()
		if s == nil {
			return nil, nil, false
		}
		blob, err = s.a.Call(method, params, out)
		var ce *wittymodule.CallError
		if err == nil || errors.As(err, &ce) {
			return blob, err, true
		}
		// It ended (during this call, or before it): the next start is a whole one, with its
		// host API. A call that never reached it is asked again of the new one, once.
		m.dropService(id, s)
		if !errors.Is(err, errHelperGone) || try > 0 {
			return blob, err, true
		}
	}
}

// dropService forgets a service whose process has ended, if it is still the one in use, so the
// next ServiceConn starts it the whole way.
func (m *Manager) dropService(id string, s *runningService) {
	m.svcMu.Lock()
	defer m.svcMu.Unlock()
	if m.services[id] == s {
		s.a.Close()
		delete(m.services, id)
	}
}

// VersionInUse is the version of one module in use, or "".
func (m *Manager) VersionInUse(id string) string {
	m.mu.Lock()
	defer m.mu.Unlock()
	if e := m.mods[id]; e != nil && e.dir != "" {
		return e.man.Version
	}
	return ""
}

// failedNow counts something wrong this job saw the helper do against the version.
func (a *Attached) failedNow(err error) { a.m.failed(a.id, a.e, a.version, &misbehaved{err}) }
