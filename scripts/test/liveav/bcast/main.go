// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Command bcast stands in for a broadcast and the network tuner that receives it, for the live A/V suite
// (scripts/test/liveav). It answers a network tuner's HTTP API (discover.json, lineup.json,
// lineup_status.json, a stream per channel), which WittyTuner's network driver uses, so everything after
// "add a tuner" is the real code. A channel's stream is what a tuner gives: the broadcast where it is now
// (by the wall clock), joined part way through a group of pictures, in whole transport packets, at the
// rate it plays. A channel can cut away to a commercial break now and then, as a broadcaster's splice
// does: another stream (its own timestamps, picture size, frame rate, sound layout, PIDs) from its start,
// then back to the programme wherever it has got to.
//
//	bcast mux -lead 1.0 in.ts out.ts
//	    sends each picture `lead` seconds before the sound that goes with it, as broadcasters' multiplexes do
//	    (the timestamps are left alone: only the order the packets go out in changes)
//	bcast serve -listen 127.0.0.1:18090 -channel "2.1=WLAV|prog.ts" -channel "4.1=KLAV|prog2.ts|break.ts|40|12"
//	    a channel: number=name|programme[|break|seconds of programme between breaks|seconds of break]
package main

import (
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"log"
	"net/http"
	"os"
	"sort"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/tuner/mpegts"
)

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: bcast mux|serve ...")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "mux":
		fs := flag.NewFlagSet("mux", flag.ExitOnError)
		lead := fs.Float64("lead", 1.0, "seconds each picture is sent before its sound")
		_ = fs.Parse(os.Args[2:])
		if fs.NArg() != 2 {
			log.Fatal("usage: bcast mux -lead S in.ts out.ts")
		}
		if err := muxFile(fs.Arg(0), fs.Arg(1), *lead); err != nil {
			log.Fatal(err)
		}
	case "serve":
		serve(os.Args[2:])
	default:
		log.Fatalf("unknown command %q", os.Args[1])
	}
}

// ---------------------------------------------------------------- mux: the picture sent ahead

// psi reads a stream's PAT and PMT: the PMT PIDs, and each elementary stream's type.
type psi struct {
	pmt   map[int]bool
	types map[int]int
	dem   *mpegts.Demux
}

func newPSI() *psi {
	p := &psi{pmt: map[int]bool{}, types: map[int]int{}}
	p.dem = mpegts.NewDemux(mpegts.PIDPAT)
	p.dem.OnSec = func(pid int, s []byte) {
		if len(s) < 12 {
			return
		}
		end := 3 + (int(s[1]&0x0f)<<8 | int(s[2])) - 4
		switch s[0] {
		case 0x00:
			for i := 8; i+4 <= end && i+4 <= len(s); i += 4 {
				if prog := int(s[i])<<8 | int(s[i+1]); prog != 0 {
					pm := int(s[i+2]&0x1f)<<8 | int(s[i+3])
					p.pmt[pm] = true
					p.dem.Add(pm)
				}
			}
		case 0x02:
			i := 12 + (int(s[10]&0x0f)<<8 | int(s[11]))
			for i+5 <= end && i+5 <= len(s) {
				p.types[int(s[i+1]&0x1f)<<8|int(s[i+2])] = int(s[i])
				i += 5 + (int(s[i+3]&0x0f)<<8 | int(s[i+4]))
			}
		}
	}
	return p
}

func isVideo(t int) bool { return t == 0x01 || t == 0x02 || t == 0x1b || t == 0x24 }

// pesTime is a PES header's DTS, else its PTS, in 90 kHz; -1 for none.
func pesTime(b []byte) int64 {
	if len(b) < 14 || b[0] != 0 || b[1] != 0 || b[2] != 1 || b[7]&0x80 == 0 {
		return -1
	}
	ts := func(o int) int64 {
		return int64(b[o]>>1&7)<<30 | int64(b[o+1])<<22 | int64(b[o+2]>>1)<<15 | int64(b[o+3])<<7 | int64(b[o+4]>>1)
	}
	if b[7]&0x40 != 0 && len(b) >= 19 {
		return ts(14)
	}
	return ts(9)
}

// muxFile re-orders a transport stream so each picture goes out `lead` seconds before the sound with the
// same timestamp. Every packet keeps its bytes; packets are ordered by the time of the PES they belong to
// (a picture's less the lead), tables and anything else by the packet before them.
func muxFile(in, out string, lead float64) error {
	b, err := os.ReadFile(in)
	if err != nil {
		return err
	}
	if len(b)%mpegts.PacketSize != 0 || len(b) == 0 || b[0] != 0x47 {
		return errors.New("not whole 188-byte packets")
	}
	n := len(b) / mpegts.PacketSize
	type pk struct {
		key int64
		i   int
	}
	order := make([]pk, n)
	p := newPSI()
	last := map[int]int64{}
	var prev int64
	shift := int64(lead * 90000)
	for i := 0; i < n; i++ {
		raw := b[i*mpegts.PacketSize : (i+1)*mpegts.PacketSize]
		h, ok := mpegts.ParsePacket(raw)
		key := prev
		if ok {
			if h.PID == mpegts.PIDPAT || p.pmt[h.PID] {
				p.dem.Feed(h)
			}
			if t, es := p.types[h.PID]; es {
				if h.Start {
					if ts := pesTime(h.Payload); ts >= 0 {
						if isVideo(t) {
							ts -= shift
						}
						last[h.PID] = ts
					}
				}
				if v, seen := last[h.PID]; seen {
					key = v
				}
			}
		}
		order[i] = pk{key, i}
		prev = key
	}
	sort.SliceStable(order, func(a, c int) bool { return order[a].key < order[c].key })
	o := make([]byte, 0, len(b))
	for _, x := range order {
		o = append(o, b[x.i*mpegts.PacketSize:(x.i+1)*mpegts.PacketSize]...)
	}
	return os.WriteFile(out, o, 0o644)
}

// ---------------------------------------------------------------- serve: the tuner

type channel struct {
	Number, Name string
	prog, brk    *clip
	every, dur   time.Duration
}

// clip is a transport stream held in memory, sent at the rate it plays.
type clip struct {
	data   []byte
	length time.Duration
	codecs [2]string
}

func loadClip(path string) (*clip, error) {
	b, err := os.ReadFile(path)
	if err != nil {
		return nil, err
	}
	if len(b) < mpegts.PacketSize*100 || len(b)%mpegts.PacketSize != 0 {
		return nil, fmt.Errorf("%s: not a transport stream of whole packets", path)
	}
	// Its length: from the first PES time to the last, of any stream.
	lo, hi := int64(-1), int64(-1)
	p := newPSI()
	vc, ac := "", ""
	for i := 0; i+mpegts.PacketSize <= len(b); i += mpegts.PacketSize {
		h, ok := mpegts.ParsePacket(b[i : i+mpegts.PacketSize])
		if !ok {
			continue
		}
		if h.PID == mpegts.PIDPAT || p.pmt[h.PID] {
			p.dem.Feed(h)
		}
		if t, es := p.types[h.PID]; es && h.Start {
			if ts := pesTime(h.Payload); ts >= 0 {
				if lo < 0 || ts < lo {
					lo = ts
				}
				if ts > hi {
					hi = ts
				}
			}
			switch t {
			case 0x02, 0x01:
				vc = "MPEG2"
			case 0x1b:
				vc = "H264"
			case 0x24:
				vc = "HEVC"
			case 0x0f:
				ac = "AAC"
			case 0x81, 0x06:
				ac = "AC3"
			case 0x03, 0x04:
				ac = "MPEG"
			}
		}
	}
	if lo < 0 || hi <= lo {
		return nil, fmt.Errorf("%s: no timestamps", path)
	}
	return &clip{data: b, length: time.Duration(hi-lo) * time.Second / 90000, codecs: [2]string{vc, ac}}, nil
}

// rate is the clip's bytes per second.
func (c *clip) rate() float64 { return float64(len(c.data)) / c.length.Seconds() }

// at is the byte where the clip is `d` into its loop, on a packet boundary.
func (c *clip) at(d time.Duration) int {
	pos := int64(d.Seconds()*c.rate()) % int64(len(c.data))
	return int(pos - pos%mpegts.PacketSize)
}

// epoch is when every channel's broadcast started: the same for all, so a channel change lands where
// that channel has got to.
var epoch = time.Date(2026, 1, 1, 0, 0, 0, 0, time.UTC)

// segment says what a channel is sending at moment t: its programme or a break, and how far into it.
func (ch *channel) segment(t time.Time) (c *clip, into time.Duration, left time.Duration) {
	since := t.Sub(epoch)
	if ch.brk != nil {
		cycle := ch.every + ch.dur
		in := since % cycle
		if in >= ch.every {
			return ch.brk, in - ch.every, cycle - in
		}
		return ch.prog, since, ch.every - in
	}
	return ch.prog, since, time.Hour
}

func serve(args []string) {
	fs := flag.NewFlagSet("serve", flag.ExitOnError)
	listen := fs.String("listen", "127.0.0.1:18090", "address for the API and the streams")
	tuners := fs.Int("tuners", 4, "how many channels at once")
	var chans []*channel
	fs.Func("channel", "number=name|programme.ts[|break.ts|seconds between|seconds of break]", func(v string) error {
		num, rest, ok := strings.Cut(v, "=")
		parts := strings.Split(rest, "|")
		if !ok || len(parts) < 2 {
			return errors.New("number=name|file")
		}
		ch := &channel{Number: num, Name: parts[0]}
		var err error
		if ch.prog, err = loadClip(parts[1]); err != nil {
			return err
		}
		if len(parts) == 5 {
			if ch.brk, err = loadClip(parts[2]); err != nil {
				return err
			}
			e, err1 := strconv.Atoi(parts[3])
			d, err2 := strconv.Atoi(parts[4])
			if err1 != nil || err2 != nil || e < 1 || d < 1 {
				return errors.New("break: seconds between and seconds of break")
			}
			ch.every, ch.dur = time.Duration(e)*time.Second, time.Duration(d)*time.Second
		}
		chans = append(chans, ch)
		return nil
	})
	_ = fs.Parse(args)
	if len(chans) == 0 {
		log.Fatal("no channels: -channel number=name|file.ts")
	}
	base := "http://" + *listen
	var mu sync.Mutex
	inUse := 0
	mux := http.NewServeMux()
	js := func(w http.ResponseWriter, v any) {
		w.Header().Set("Content-Type", "application/json")
		_ = json.NewEncoder(w).Encode(v)
	}
	mux.HandleFunc("GET /discover.json", func(w http.ResponseWriter, r *http.Request) {
		js(w, map[string]any{"FriendlyName": "Live A/V test tuner", "ModelNumber": "HDHR5-4K", "FirmwareName": "hdhomerun5_atsc", "FirmwareVersion": "20251023",
			"DeviceID": "10AB5E57", "DeviceAuth": "liveav", "BaseURL": base, "LineupURL": base + "/lineup.json", "TunerCount": *tuners})
	})
	mux.HandleFunc("GET /lineup.json", func(w http.ResponseWriter, r *http.Request) {
		var out []map[string]any
		for _, c := range chans {
			out = append(out, map[string]any{"GuideNumber": c.Number, "GuideName": c.Name, "VideoCodec": c.prog.codecs[0], "AudioCodec": c.prog.codecs[1], "HD": 1, "URL": base + "/auto/v" + c.Number})
		}
		js(w, out)
	})
	mux.HandleFunc("GET /lineup_status.json", func(w http.ResponseWriter, r *http.Request) {
		js(w, map[string]any{"ScanInProgress": 0, "ScanPossible": 1, "Source": "Antenna", "SourceList": []string{"Antenna"}})
	})
	mux.HandleFunc("POST /lineup.post", func(w http.ResponseWriter, r *http.Request) {})
	mux.HandleFunc("GET /auto/{ch}", func(w http.ResponseWriter, r *http.Request) {
		num := strings.TrimPrefix(r.PathValue("ch"), "v")
		var ch *channel
		for _, c := range chans {
			if c.Number == num {
				ch = c
			}
		}
		if ch == nil {
			w.Header().Set("X-HDHomeRun-Error", "801 Unknown Channel")
			http.Error(w, "unknown channel", 404)
			return
		}
		mu.Lock()
		if inUse >= *tuners {
			mu.Unlock()
			w.Header().Set("X-HDHomeRun-Error", "805 All Tuners In Use")
			http.Error(w, "all tuners in use", 503)
			return
		}
		inUse++
		mu.Unlock()
		defer func() { mu.Lock(); inUse--; mu.Unlock() }()
		w.Header().Set("Content-Type", "video/mp2t")
		w.WriteHeader(200)
		log.Printf("tuned %s %s for %s", ch.Number, ch.Name, r.RemoteAddr)
		err := stream(r.Context().Done(), w, ch)
		log.Printf("released %s (%v)", ch.Number, err)
	})
	log.Printf("bcast: %d channels at %s", len(chans), base)
	log.Fatal(http.ListenAndServe(*listen, mux))
}

// stream sends a channel as it is on the air, from now, at the rate it plays.
func stream(done <-chan struct{}, w io.Writer, ch *channel) error {
	fl, _ := w.(http.Flusher)
	const chunk = mpegts.PacketSize * 64
	start := time.Now()
	sent := 0.0 // seconds of stream sent
	var cur *clip
	pos := 0
	for {
		now := time.Now()
		c, into, left := ch.segment(now)
		if c != cur {
			// A splice: the other stream from where it is now (a break from its start, the programme where it got to).
			if cur != nil {
				log.Printf("%s: %s", ch.Number, map[bool]string{true: "to the break", false: "back to the programme"}[c == ch.brk])
			}
			cur, pos = c, c.at(into)
		}
		n := min(chunk, len(cur.data)-pos)
		if into := time.Duration(float64(n) / cur.rate() * float64(time.Second)); into > left && left > 0 {
			n = max(mpegts.PacketSize, int(left.Seconds()*cur.rate())/mpegts.PacketSize*mpegts.PacketSize)
		}
		if _, err := w.Write(cur.data[pos : pos+n]); err != nil {
			return err
		}
		if fl != nil {
			fl.Flush()
		}
		pos += n
		if pos >= len(cur.data) {
			pos = 0
		}
		sent += float64(n) / cur.rate()
		if ahead := time.Duration(sent*float64(time.Second)) - time.Since(start); ahead > 0 {
			select {
			case <-done:
				return nil
			case <-time.After(ahead):
			}
		} else {
			select {
			case <-done:
				return nil
			default:
			}
		}
	}
}
