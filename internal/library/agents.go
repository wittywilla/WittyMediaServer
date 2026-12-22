// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package library

import (
	"context"
	"crypto/sha1"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/netip"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"sync/atomic"
	"syscall"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/logging"
)

// Custom metadata agents: web services the owner points the server at, for
// catalogues the built-in agents don't cover (a family archive, a club's
// film list, a script of their own). An agent is a URL template; the server
// fills in the item's title, year and type, and reads back JSON in the
// format below. Agents run before the built-in ones and only fill in what
// is still empty, so a sidecar file or an edit always wins.
//
//	{"id": "x1", "title": "…", "year": 2004, "overview": "…", "tagline": "…",
//	 "genres": ["…"], "rating": 7.4, "contentRating": "PG", "studio": "…",
//	 "runtimeMinutes": 93, "poster": "https://…", "backdrop": "https://…"}
//
// The answer may also be a list, or {"results": [...]}: the first entry is used.

// Agent is one custom metadata agent.
type Agent struct {
	ID      string   `json:"id"`
	Name    string   `json:"name"`
	URL     string   `json:"url"`    // with {title}, {year}, {type}
	Header  string   `json:"header"` // optional "Name: value", for an API key
	Kinds   []string `json:"kinds"`  // library types it serves: movies, videos, books
	Enabled bool     `json:"enabled"`
}

// AgentKinds are the library types custom agents can serve.
var AgentKinds = []string{"movies", "discs", "videos", "books"}

var agentIDRe = regexp.MustCompile(`^[a-z0-9][a-z0-9-]{0,39}$`)

// Validate checks an agent before it is saved.
func (a *Agent) Validate() error {
	a.Name, a.URL, a.Header = strings.TrimSpace(a.Name), strings.TrimSpace(a.URL), strings.TrimSpace(a.Header)
	if a.Name == "" || len(a.Name) > 60 {
		return errors.New("give the agent a name of up to 60 characters")
	}
	if !agentIDRe.MatchString(a.ID) {
		return errors.New("bad agent id")
	}
	u, err := url.Parse(strings.NewReplacer("{title}", "x", "{year}", "2000", "{type}", "movie").Replace(a.URL))
	if err != nil || (u.Scheme != "http" && u.Scheme != "https") || u.Host == "" {
		return errors.New("the address must start with http:// or https://")
	}
	if !strings.Contains(a.URL, "{title}") {
		return errors.New("the address needs {title} where the title goes")
	}
	if a.Header != "" && !strings.Contains(a.Header, ":") {
		return errors.New(`the header must look like "Name: value"`)
	}
	ok := a.Kinds[:0]
	for _, k := range a.Kinds {
		for _, v := range AgentKinds {
			if k == v {
				ok = append(ok, k)
			}
		}
	}
	a.Kinds = ok
	if len(a.Kinds) == 0 {
		return errors.New("choose at least one kind of library")
	}
	return nil
}

// Serves reports whether the agent is on and covers a library type.
func (a *Agent) Serves(libType string) bool {
	if !a.Enabled {
		return false
	}
	for _, k := range a.Kinds {
		if k == libType {
			return true
		}
	}
	return false
}

// AgentResult is what an agent answers.
type AgentResult struct {
	ID             string   `json:"id"`
	Title          string   `json:"title"`
	Year           int      `json:"year"`
	Overview       string   `json:"overview"`
	Tagline        string   `json:"tagline"`
	Genres         []string `json:"genres"`
	Rating         float64  `json:"rating"`
	ContentRating  string   `json:"contentRating"`
	Studio         string   `json:"studio"`
	RuntimeMinutes int      `json:"runtimeMinutes"`
	Poster         string   `json:"poster"`
	Backdrop       string   `json:"backdrop"`
}

// The agents are the owner's own services, often on the local network, so the
// address the owner typed is reached directly (unlike feeds and catalogues).
// Anywhere it then redirects to is the internet only: being trusted with one
// address on the home network says nothing about the rest. Only http(s), short
// timeouts and small answers.
var agentClient = &http.Client{
	Timeout:   15 * time.Second,
	Transport: agentTransport{},
	CheckRedirect: func(req *http.Request, via []*http.Request) error {
		if len(via) >= 4 || (req.URL.Scheme != "http" && req.URL.Scheme != "https") {
			return errors.New("too many or unsafe redirects")
		}
		// The agent's API key is for the agent: another host never sees it.
		if !strings.EqualFold(req.URL.Host, via[0].URL.Host) {
			for k := range req.Header {
				if k != "Accept" && k != "User-Agent" {
					req.Header.Del(k)
				}
			}
		}
		return nil
	},
}

type agentHostKey struct{}

// agentTransport reaches the host in the request's context directly, and anything else the way
// everything from the internet is reached.
type agentTransport struct{}

func (agentTransport) RoundTrip(r *http.Request) (*http.Response, error) {
	if host, _ := r.Context().Value(agentHostKey{}).(string); host != "" && strings.EqualFold(host, r.URL.Host) {
		return http.DefaultTransport.RoundTrip(r)
	}
	return SafeClient.Transport.RoundTrip(r)
}

// forAgent marks a request's context with the host the owner gave.
func forAgent(ctx context.Context, a *Agent) context.Context {
	u, err := url.Parse(strings.NewReplacer("{title}", "x", "{year}", "", "{type}", "movie").Replace(a.URL))
	if err != nil {
		return ctx
	}
	return context.WithValue(ctx, agentHostKey{}, u.Host)
}

func agentType(libType string) string {
	switch libType {
	case "movies":
		return "movie"
	case "videos":
		return "video"
	case "discs":
		return "disc"
	}
	return "book"
}

// Lookup asks the agent about a title.
func (a *Agent) Lookup(ctx context.Context, title string, year *int, libType string) (*AgentResult, error) {
	y := ""
	if year != nil {
		y = strconv.Itoa(*year)
	}
	u := strings.NewReplacer("{title}", url.QueryEscape(title), "{year}", y, "{type}", agentType(libType)).Replace(a.URL)
	req, err := http.NewRequestWithContext(forAgent(ctx, a), "GET", u, nil)
	if err != nil {
		return nil, err
	}
	req.Header.Set("Accept", "application/json")
	req.Header.Set("User-Agent", "WittyMediaServer")
	if k, v, ok := strings.Cut(a.Header, ":"); ok {
		req.Header.Set(strings.TrimSpace(k), strings.TrimSpace(v))
	}
	res, err := agentClient.Do(req)
	if err != nil {
		return nil, fmt.Errorf("%s did not answer", a.Name)
	}
	defer res.Body.Close()
	if res.StatusCode == 404 {
		return nil, ErrNotFound
	}
	if res.StatusCode != 200 {
		return nil, fmt.Errorf("%s answered %s", a.Name, res.Status)
	}
	raw, err := io.ReadAll(io.LimitReader(res.Body, 2<<20))
	if err != nil {
		return nil, err
	}
	return parseAgentAnswer(raw)
}

func parseAgentAnswer(raw []byte) (*AgentResult, error) {
	var one AgentResult
	var list []AgentResult
	var wrapped struct {
		Results []AgentResult `json:"results"`
	}
	switch {
	case json.Unmarshal(raw, &list) == nil:
	case json.Unmarshal(raw, &wrapped) == nil && wrapped.Results != nil:
		list = wrapped.Results
	case json.Unmarshal(raw, &one) == nil:
		list = []AgentResult{one}
	default:
		return nil, errors.New("the answer is not JSON in the agent format")
	}
	if len(list) == 0 || (list[0].Title == "" && list[0].Overview == "" && list[0].Poster == "") {
		return nil, ErrNotFound
	}
	r := list[0]
	r.Overview, r.Tagline = clip(r.Overview, 10000), clip(r.Tagline, 500)
	if len(r.Genres) > 12 {
		r.Genres = r.Genres[:12]
	}
	return &r, nil
}

// applyAgents fills an item's empty fields from the custom agents that serve
// its library, in order. Pictures are downloaded now (an agent on the local
// network can't be reached when the page asks for the picture later).
func (s *Scanner) applyAgents(ctx context.Context, it *Item, libType string) {
	if s.Agents == nil {
		return
	}
	for _, a := range s.Agents() {
		if !a.Serves(libType) {
			continue
		}
		if it.Overview != "" && it.Poster != "" && len(it.Genres) > 0 {
			return
		}
		r, err := a.Lookup(ctx, it.Title, it.Year, libType)
		if err != nil {
			s.minorFailure(ctx, "metadata lookup failed", err, "source", a.Name, "title", it.Title)
			continue
		}
		s.applyAgentResult(ctx, &a, it, r)
	}
}

func (s *Scanner) applyAgentResult(ctx context.Context, a *Agent, it *Item, r *AgentResult) {
	if it.Overview == "" {
		it.Overview = r.Overview
	}
	if it.Tagline == "" {
		it.Tagline = r.Tagline
	}
	if len(it.Genres) == 0 {
		it.Genres = r.Genres
	}
	if it.Rating == nil && r.Rating > 0 && r.Rating <= 10 {
		v := r.Rating
		it.Rating = &v
	}
	if it.ContentRating == "" {
		it.ContentRating = clip(r.ContentRating, 20)
	}
	if it.Studio == "" {
		it.Studio = clip(r.Studio, 120)
	}
	if it.Year == nil && r.Year > 1800 && r.Year < 3000 {
		y := r.Year
		it.Year = &y
	}
	if it.RuntimeSec == 0 && r.RuntimeMinutes > 0 && r.RuntimeMinutes < 10000 {
		it.RuntimeSec = float64(r.RuntimeMinutes * 60)
	}
	if (it.Poster == "" || IsMadePoster(it.Poster)) && r.Poster != "" {
		if ref, err := s.agentImage(ctx, a, r.Poster); err == nil {
			it.Poster = ref
		}
	}
	if it.Backdrop == "" && r.Backdrop != "" {
		if ref, err := s.agentImage(ctx, a, r.Backdrop); err == nil {
			it.Backdrop = ref
		}
	}
	if it.Provider == "" && r.ID != "" {
		it.Provider, it.ProviderID = "agent:"+a.ID, clip(r.ID, 200)
	}
}

// agentImage stores a picture from an agent in the cache. A picture on the
// agent's own server is fetched like the agent; any other is fetched from
// the internet only.
func (s *Scanner) agentImage(ctx context.Context, a *Agent, ref string) (string, error) {
	pu, err := url.Parse(ref)
	if err != nil || (pu.Scheme != "http" && pu.Scheme != "https") {
		return "", errors.New("not a web address")
	}
	client := SafeClient
	if au, err := url.Parse(strings.NewReplacer("{title}", "x", "{year}", "", "{type}", "movie").Replace(a.URL)); err == nil && strings.EqualFold(au.Host, pu.Host) {
		client = agentClient
	}
	cctx, cancel := context.WithTimeout(ctx, 30*time.Second)
	defer cancel()
	req, err := http.NewRequestWithContext(forAgent(cctx, a), "GET", ref, nil)
	if err != nil {
		return "", err
	}
	if k, v, ok := strings.Cut(a.Header, ":"); ok && client == agentClient {
		req.Header.Set(strings.TrimSpace(k), strings.TrimSpace(v))
	}
	res, err := client.Do(req)
	if err != nil {
		return "", err
	}
	defer res.Body.Close()
	if res.StatusCode != 200 {
		return "", fmt.Errorf("picture: %s", res.Status)
	}
	b, err := io.ReadAll(io.LimitReader(res.Body, 20<<20))
	if err != nil {
		return "", err
	}
	ext := map[string]string{"image/jpeg": ".jpg", "image/png": ".png", "image/webp": ".webp", "image/gif": ".gif"}[http.DetectContentType(b)]
	if ext == "" {
		return "", errors.New("not a picture")
	}
	h := sha1.Sum([]byte(a.ID + "|" + ref))
	name := "agent-" + hex.EncodeToString(h[:10]) + ext
	if err := os.MkdirAll(s.ImagesDir, 0o755); err != nil {
		return "", err
	}
	if err := os.WriteFile(filepath.Join(s.ImagesDir, name), b, 0o644); err != nil {
		return "", err
	}
	return "cache:" + name, nil
}

// ParseAgents reads the agents setting (a JSON list); bad entries are dropped.
func ParseAgents(raw string) []Agent {
	var list []Agent
	if raw == "" || json.Unmarshal([]byte(raw), &list) != nil {
		return nil
	}
	out := list[:0]
	for _, a := range list {
		if a.Validate() == nil {
			out = append(out, a)
		}
	}
	return out
}

// TestAgent asks an agent about a title without changing anything; for the
// settings page.
func TestAgent(ctx context.Context, a *Agent, title string, year *int, libType string) (*AgentResult, error) {
	return a.Lookup(ctx, title, year, libType)
}

// ApplyAgents runs the custom agents for an item (its "Refresh" button).
func (s *Scanner) ApplyAgents(ctx context.Context, it *Item, libType string) {
	s.applyAgents(ctx, it, libType)
}

// ---------------------------------------------------------------------------
// The client for fetching from the internet
// ---------------------------------------------------------------------------

// SafeClient fetches from the internet only: addresses on the local network or
// this machine are refused, so an address from a file or a catalogue cannot be
// used to reach other devices (server-side request forgery).
var SafeClient = &http.Client{
	Timeout:   0,                                                 // downloads can be long; requests carry their own contexts
	Transport: logging.Calls(safeTransport, "library", "online"), // every call logged with its time: logging/calls.go
	CheckRedirect: func(req *http.Request, via []*http.Request) error {
		if len(via) >= 8 || (req.URL.Scheme != "http" && req.URL.Scheme != "https") {
			return errors.New("too many or unsafe redirects")
		}
		return nil
	},
}

// safeTransport is SafeClient's own.
var safeTransport = &http.Transport{
	Proxy:                 http.ProxyFromEnvironment,
	DialContext:           safeDialer.DialContext,
	TLSHandshakeTimeout:   15 * time.Second,
	ResponseHeaderTimeout: 30 * time.Second,
	MaxIdleConnsPerHost:   4,
}

var safeDialer = &net.Dialer{Timeout: 15 * time.Second, Control: func(_, address string, _ syscall.RawConn) error {
	host, _, err := net.SplitHostPort(address)
	if err != nil {
		return err
	}
	if !internetAddr(net.ParseIP(host)) || onThisNetwork(net.ParseIP(host)) {
		return fmt.Errorf("refusing to connect to %s (not on the internet)", host)
	}
	return nil
}}

// machineNets are this machine's own networks. Its addresses can be global ones, on IPv6 at home or
// on a rented server, and a host on the internet learns them from the connection: it could then send
// the server to the router beside it, or to itself. Looked up at most once a minute.
var machineNets = func() []netip.Prefix {
	if c := machineCache.Load(); c != nil && time.Since(c.at) < time.Minute {
		return c.nets
	}
	addrs, _ := net.InterfaceAddrs() // none means nothing extra is refused, and the fixed list still holds
	c := &machineNetCache{at: time.Now(), nets: netsOfCards(addrs)}
	machineCache.Store(c)
	return c.nets
}

type machineNetCache struct {
	at   time.Time
	nets []netip.Prefix
}

var machineCache atomic.Pointer[machineNetCache]

// netsOfCards: each card's network, or only its own address when the network is wider than a
// neighbourhood. Those already refused by the fixed list need no place here.
func netsOfCards(addrs []net.Addr) []netip.Prefix {
	var out []netip.Prefix
	for _, a := range addrs {
		n, ok := a.(*net.IPNet)
		if !ok {
			continue
		}
		ip, ok := netip.AddrFromSlice(n.IP)
		if !ok || !internetAddr(n.IP) {
			continue
		}
		ip = ip.Unmap()
		bits, _ := n.Mask.Size()
		narrowest := 24
		if ip.Is6() {
			narrowest = 48
		}
		if bits < narrowest {
			bits = ip.BitLen()
		}
		if p, err := ip.Prefix(bits); err == nil {
			out = append(out, p)
		}
	}
	return out
}

func onThisNetwork(ip net.IP) bool {
	a, ok := netip.AddrFromSlice(ip)
	if !ok {
		return false
	}
	a = a.Unmap()
	for _, p := range machineNets() {
		if p.Contains(a) {
			return true
		}
	}
	return false
}

// notInternet are the address ranges that are not the public internet. Some
// lead back to private networks: NAT64 and 6to4 addresses embed an IPv4 one.
var notInternet = func() []netip.Prefix {
	var out []netip.Prefix
	for _, c := range []string{
		"0.0.0.0/8", "10.0.0.0/8", "100.64.0.0/10", "127.0.0.0/8", "169.254.0.0/16", "172.16.0.0/12", "192.0.0.0/24", "192.0.2.0/24", "192.88.99.0/24",
		"192.168.0.0/16", "198.18.0.0/15", "198.51.100.0/24", "203.0.113.0/24", "224.0.0.0/4", "240.0.0.0/4",
		"::/96", "::ffff:0:0:0/96", "100::/64", "2001::/32", "2001:db8::/32", "64:ff9b:1::/48", "fc00::/7", "fe80::/10", "fec0::/10", "ff00::/8",
	} {
		out = append(out, netip.MustParsePrefix(c))
	}
	return out
}()

var (
	nat64Prefix = netip.MustParsePrefix("64:ff9b::/96")
	sixToFour   = netip.MustParsePrefix("2002::/16")
)

// internetAddr reports whether an address is on the public internet.
func internetAddr(ip net.IP) bool {
	a, ok := netip.AddrFromSlice(ip)
	if !ok {
		return false
	}
	a = a.Unmap()
	if a.Is6() {
		b := a.As16()
		switch {
		case nat64Prefix.Contains(a):
			return internetAddr(net.IP(b[12:16]))
		case sixToFour.Contains(a):
			return internetAddr(net.IP(b[2:6]))
		}
	}
	for _, p := range notInternet {
		if p.Contains(a) {
			return false
		}
	}
	return true
}

// catalogClient is for the online catalogues (TMDB, TVmaze...): their fixed
// addresses are on the internet, and a redirect must not lead anywhere else.
func catalogClient(timeout time.Duration) *http.Client {
	return &http.Client{Timeout: timeout, Transport: SafeClient.Transport, CheckRedirect: SafeClient.CheckRedirect}
}

// maxAnswer caps what is read from a catalogue's answer.
const maxAnswer = 32 << 20

// webURL keeps an address from a file or a catalogue only when it is a web address:
// it must not point the server at a file on this machine.
func webURL(s string) string {
	s = strings.TrimSpace(s)
	if l := strings.ToLower(s); strings.HasPrefix(l, "https://") || strings.HasPrefix(l, "http://") {
		return s
	}
	return ""
}
