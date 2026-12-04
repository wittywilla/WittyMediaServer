// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package mpegts

import (
	"bytes"
	"io"
)

// A channel made from separate feeds can bring a commercial break on streams of its own: other PIDs, another
// PMT, even another service in the PAT. A set-top box follows the tables and goes on playing. The live conversion
// can't: FFmpeg's command line picks the stream's first picture and first sound when it starts, and the break's
// come to it as new streams it never reads. The whole break was left out, and in a live stream that is as long
// with no new picture: the programme's last picture over and over, or nothing at all (6 to 10 s in a browser).
//
// Steady keeps the programme's streams where they started. It keeps the first PAT and the programme's first PMT,
// and when the tables change to name other streams, it moves each one onto the PID of the stream that had its
// place (the picture onto the picture's, the first sound onto the first sound's, where the kind of stream is the
// same), and sends the first PAT and PMT in place of the new ones. To FFmpeg it is one programme whose streams
// carried a break. When the programme's own tables come back, everything passes as it is again. A stream it
// can't place (another kind of picture) is left out: FFmpeg couldn't read it as the programme's anyway. So are
// packets on PIDs nobody has placed (the programme's own before its tables come, a break's after it ended), which
// FFmpeg would take as new streams, and a PID's continuity counter carries on across a change of what feeds it.

// Steady wraps a transport stream so a programme's streams keep their PIDs (see above).
func Steady(r io.ReadCloser) io.ReadCloser {
	s := &steady{r: r, pmtPID: -1, now: -1, remap: map[int]int{}, lastV: -1, vdur: 3003, vt: -1}
	s.dem = NewDemux(PIDPAT)
	s.dem.OnSec = s.section
	return s
}

type esInfo struct {
	pid, typ int
}

type steady struct {
	r     io.ReadCloser
	carry []byte
	out   []byte
	dem   *Demux

	pat, pmt []byte   // the first PAT and the programme's first PMT, whole sections
	pmtPID   int      // the programme's PMT PID
	streams  []esInfo // its streams, in the PMT's order
	now      int      // the PMT PID on the air now
	remap    map[int]int
	moved    bool // the tables on the air aren't the first ones: the first are sent instead
	// patIsProgramme: the PAT on the air names the programme's PMT, so it goes out as it came.
	patIsProgramme bool
	cc             [2]byte
	ccs            map[int]*ccState // the continuity counter of each PID going out

	// Splices (see splice): the programme's picture PID and type, the offset on the feed going out now, the last
	// picture's time sent and a frame's length (90 kHz), and a splice under way.
	vt, vtype int
	off       int64
	lastV     int64
	vdur      int64
	sp        *spliceState
}

func (s *steady) Read(p []byte) (int, error) {
	for len(s.out) == 0 {
		buf := make([]byte, 64*PacketSize)
		n, err := s.r.Read(buf)
		if n > 0 {
			s.feed(buf[:n])
		}
		if err != nil {
			if len(s.out) > 0 {
				break
			}
			return 0, err
		}
	}
	n := copy(p, s.out)
	s.out = s.out[n:]
	if len(s.out) == 0 {
		s.out = nil
	}
	return n, nil
}

func (s *steady) Close() error { return s.r.Close() }

func (s *steady) feed(b []byte) {
	if len(s.carry) > 0 {
		need := PacketSize - len(s.carry)
		if len(b) < need {
			s.carry = append(s.carry, b...)
			return
		}
		s.carry = append(s.carry, b[:need]...)
		s.packet(s.carry)
		s.carry = s.carry[:0]
		b = b[need:]
	}
	for len(b) >= PacketSize {
		if b[0] != 0x47 {
			i := 1
			for i < len(b) && b[i] != 0x47 {
				i++
			}
			b = b[i:]
			continue
		}
		s.packet(b[:PacketSize])
		b = b[PacketSize:]
	}
	if len(b) > 0 {
		s.carry = append(s.carry[:0], b...)
	}
}

func (s *steady) packet(p []byte) {
	h, ok := ParsePacket(p)
	if !ok {
		s.out = append(s.out, p...) // damaged: as it came, and FFmpeg decides
		return
	}
	if h.PID == PIDPAT || h.PID == s.pmtPID || h.PID == s.now {
		s.dem.Feed(h)
		if s.moved && !(h.PID == PIDPAT && s.patIsProgramme) {
			// The first tables in place of the ones on the air, once for each table that starts here.
			if h.Start {
				if h.PID == PIDPAT {
					s.emit(PIDPAT, 0, s.pat)
				} else {
					s.emit(s.pmtPID, 1, s.pmt)
				}
			}
			return
		}
		s.out = append(s.out, p...)
		return
	}
	if s.pmt == nil || h.PID < 0x20 || h.PID == PIDPSIP || h.PID == 0x1fff {
		s.out = append(s.out, p...) // before the programme is known, and the network's own tables, guide and stuffing
		return
	}
	// The programme's streams go out on their own PIDs. While the tables on the air are another's, only the streams
	// placed on the programme's go out, moved there; anything else (the programme's own packets before its tables
	// come, a break's last packets after it ended) would reach FFmpeg as new streams, or mixed into a placed one.
	to, placed := s.remap[h.PID]
	if !s.moved {
		to, placed = h.PID, s.own(h.PID)
	}
	if !placed {
		return
	}
	q := append([]byte(nil), p...)
	q[1] = q[1]&0xe0 | byte(to>>8&0x1f)
	q[2] = byte(to)
	if !s.splice(q, to) {
		return
	}
	s.count(q, h.PID, to)
	s.out = append(s.out, q...)
}

// A splice from one feed to another (the programme to a break, and back) is made as a set-top box shows it: the
// last picture stays until the new feed's first picture that can be decoded on its own, the new feed's other
// streams join from that picture's time (as KeyframeStart does at a tune-in), and the new feed's clock is carried
// on from the old one's, so its keyframe comes a frame after the last picture sent. One offset for all of a feed's
// streams keeps its sound with its picture exactly. Without it FFmpeg decoded the new feed's pictures that lean on
// ones it never had (damaged pictures for up to a group of pictures), and re-based its timeline on the jump in the
// picture's clock alone, which left the sound 50 to 85 ms ahead of the picture until the next splice.
type spliceState struct {
	picture bool // the new feed has a picture on the programme's; without one it starts at its first stream's PES
	started bool
	key     int64 // the new feed's keyframe, on its own clock
	passing map[int]bool
	pics    int
}

// startSplice: a change of feed. Only once something has gone out: the stream's own start is KeyframeStart's.
func (s *steady) startSplice(picture bool) {
	if s.lastV < 0 || s.vt < 0 {
		return
	}
	s.sp = &spliceState{picture: picture, key: -1, passing: map[int]bool{}}
}

// splice holds back and re-stamps a packet going out on PID `to` (see above); false leaves it out.
func (s *steady) splice(q []byte, to int) bool {
	h, _ := ParsePacket(q)
	if sp := s.sp; sp != nil {
		if !sp.started {
			if (sp.picture && to != s.vt) || !h.Start || !h.HasPayload {
				return false
			}
			sp.pics++
			if sp.picture && !randomAccess(q) && !decodableStart(s.vtype, pesPayload(h.Payload)) && sp.pics <= keyframeGiveUp {
				return false
			}
			if !sp.picture {
				sp.passing[to] = true
			}
			sp.started, sp.key, sp.pics = true, pesPTS(h.Payload), 0
			if sp.key >= 0 {
				s.off = ptsDiff(s.lastV+s.vdur, sp.key)
			}
		} else if to == s.vt && sp.picture {
			if h.Start {
				sp.pics++
			}
		} else if !sp.passing[to] {
			if !h.Start || !h.HasPayload {
				return false
			}
			if pts := pesPTS(h.Payload); pts >= 0 && sp.key >= 0 {
				if d := ptsDiff(pts, sp.key); d < -joinSlack && d > -ptsFar {
					return false
				}
			}
			sp.passing[to] = true
		}
		others := len(s.streams) - 1
		if !sp.picture {
			others = len(s.remap)
		}
		if sp.started && (sp.pics > joinGiveUp || len(sp.passing) >= others) {
			s.sp = nil
		}
	}
	s.restamp(q, h)
	if to == s.vt && h.Start {
		if pts := pesPTS(h.Payload); pts >= 0 {
			if s.lastV >= 0 {
				if d := ptsDiff(pts, s.lastV); d > 0 && d < 9000 && d < s.vdur {
					s.vdur = d
				}
				if ptsDiff(pts, s.lastV) > 0 {
					s.lastV = pts
				}
			} else {
				s.lastV = pts
			}
		}
	}
	return true
}

// restamp moves a packet's PCR and its PES timestamps by the feed's offset.
func (s *steady) restamp(q []byte, h Header) {
	if s.off == 0 {
		return
	}
	if q[3]&0x20 != 0 && q[4] >= 7 && q[5]&0x10 != 0 {
		base := int64(q[6])<<25 | int64(q[7])<<17 | int64(q[8])<<9 | int64(q[9])<<1 | int64(q[10]>>7)
		base = (base + s.off) & (1<<33 - 1)
		q[6], q[7], q[8], q[9] = byte(base>>25), byte(base>>17), byte(base>>9), byte(base>>1)
		q[10] = q[10]&0x7f | byte(base&1)<<7
	}
	if !h.Start || pesHeader(h.Payload) <= 6 || len(h.Payload) < 14 {
		return
	}
	b := h.Payload // shares q's bytes
	flags := b[7] >> 6
	if flags&2 != 0 {
		writeTS(b[9:14], (readTS(b[9:14])+s.off)&(1<<33-1), b[9]>>4)
	}
	if flags == 3 && len(b) >= 19 {
		writeTS(b[14:19], (readTS(b[14:19])+s.off)&(1<<33-1), b[14]>>4)
	}
}

func readTS(b []byte) int64 {
	return int64(b[0]>>1&7)<<30 | int64(b[1])<<22 | int64(b[2]>>1)<<15 | int64(b[3])<<7 | int64(b[4]>>1)
}

func writeTS(b []byte, v int64, prefix byte) {
	b[0] = prefix<<4 | byte(v>>30&7)<<1 | 1
	b[1] = byte(v >> 22)
	b[2] = byte(v>>15&0x7f)<<1 | 1
	b[3] = byte(v >> 7)
	b[4] = byte(v&0x7f)<<1 | 1
}

// own: one of the programme's streams.
func (s *steady) own(pid int) bool {
	for _, st := range s.streams {
		if st.pid == pid {
			return true
		}
	}
	return false
}

// count keeps a PID's continuity counter going when what feeds it changes (the programme to a break moved onto its
// PIDs, and back): FFmpeg takes a jump in the counter for lost packets, and drops them as damaged. Within one source
// the counter's own steps, gaps included, are kept.
func (s *steady) count(q []byte, from, to int) {
	if s.ccs == nil {
		s.ccs = map[int]*ccState{}
	}
	c := s.ccs[to]
	if c == nil {
		c = &ccState{src: from}
		s.ccs[to] = c
	}
	cc := q[3] & 0x0f
	if c.src != from && c.seen {
		next := c.last
		if q[3]&0x10 != 0 { // a packet with a payload moves the counter on
			next = (c.last + 1) & 0x0f
		}
		c.delta = (next - cc) & 0x0f
		c.src = from
	}
	cc = (cc + c.delta) & 0x0f
	q[3] = q[3]&0xf0 | cc
	c.last, c.seen = cc, true
}

type ccState struct {
	src         int
	last, delta byte
	seen        bool
}

// emit sends a table section in packets of its own, with continuity counters of its own.
func (s *steady) emit(pid, k int, sec []byte) {
	data := append([]byte{0}, sec...) // the pointer field
	first := true
	for len(data) > 0 {
		p := make([]byte, PacketSize)
		p[0] = 0x47
		p[1] = byte(pid >> 8 & 0x1f)
		if first {
			p[1] |= 0x40
		}
		p[2] = byte(pid)
		p[3] = 0x10 | s.cc[k]&0x0f
		s.cc[k]++
		n := copy(p[4:], data)
		for i := 4 + n; i < PacketSize; i++ {
			p[i] = 0xff
		}
		data = data[n:]
		first = false
		s.out = append(s.out, p...)
	}
}

func (s *steady) section(pid int, sec []byte) {
	if len(sec) < 12 {
		return
	}
	end := 3 + (int(sec[1]&0x0f)<<8 | int(sec[2])) - 4
	switch {
	case pid == PIDPAT && sec[0] == 0x00:
		pmt := -1
		for i := 8; i+4 <= end && i+4 <= len(sec); i += 4 {
			if prog := int(sec[i])<<8 | int(sec[i+1]); prog != 0 {
				pmt = int(sec[i+2]&0x1f)<<8 | int(sec[i+3])
				break
			}
		}
		if pmt < 0 {
			return
		}
		if s.pat == nil {
			s.pat, s.pmtPID = append([]byte(nil), sec...), pmt
		}
		if pmt != s.now {
			s.now = pmt
			s.dem.Add(pmt)
		}
		s.patIsProgramme = pmt == s.pmtPID
		if pmt != s.pmtPID && s.pmt != nil {
			s.moved = true // another programme's tables: from this PAT on, the programme's are sent instead
		}
	case sec[0] == 0x02 && (pid == s.pmtPID || pid == s.now):
		list := pmtStreams(sec, end)
		if s.pmt == nil {
			if pid == s.pmtPID {
				s.keep(sec, list)
			}
			return
		}
		if pid == s.pmtPID && (bytes.Equal(sec, s.pmt) || samePicture(list, s.streams)) {
			// The programme's own tables again, or the programme itself changed (a new version, a sound track added):
			// its picture is where it was. They become the tables to keep, and everything passes as it is.
			if s.moved {
				s.startSplice(true) // back from a break
			}
			s.keep(sec, list)
			s.moved = false
			clear(s.remap)
			return
		}
		s.place(list)
	}
}

// place moves the streams a new PMT names onto the programme's: each onto the first of the programme's streams of
// the same type not yet taken, in order.
func (s *steady) place(list []esInfo) {
	next := map[int]int{}
	used := map[int]bool{}
	for _, st := range list {
		for _, was := range s.streams {
			if !used[was.pid] && was.typ == st.typ {
				used[was.pid] = true
				next[st.pid] = was.pid
				break
			}
		}
	}
	// The same break's tables again (they are sent every tenth of a second) change nothing.
	same := len(next) == len(s.remap)
	for k, v := range next {
		if s.remap[k] != v {
			same = false
		}
	}
	if !same {
		s.remap = next
		picture := false
		for _, to := range next {
			picture = picture || to == s.vt
		}
		s.startSplice(picture)
	}
	s.moved = true
}

// keep takes a PMT as the programme's own: the tables sent while a break is on, and its picture.
func (s *steady) keep(sec []byte, list []esInfo) {
	s.pmt, s.streams = append([]byte(nil), sec...), list
	s.vt, s.vtype = -1, 0
	for _, st := range list {
		if videoType(st.typ) {
			s.vt, s.vtype = st.pid, st.typ
			break
		}
	}
}

func pmtStreams(sec []byte, end int) []esInfo {
	var out []esInfo
	i := 12 + (int(sec[10]&0x0f)<<8 | int(sec[11]))
	for i+5 <= end && i+5 <= len(sec) {
		out = append(out, esInfo{pid: int(sec[i+1]&0x1f)<<8 | int(sec[i+2]), typ: int(sec[i])})
		i += 5 + (int(sec[i+3]&0x0f)<<8 | int(sec[i+4]))
	}
	return out
}

// samePicture: both lists carry their (first) picture on the same PID.
func samePicture(a, b []esInfo) bool {
	pic := func(l []esInfo) int {
		for _, s := range l {
			if videoType(s.typ) {
				return s.pid
			}
		}
		return -1
	}
	p := pic(a)
	return p >= 0 && p == pic(b)
}
