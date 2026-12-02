// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package mpegts

import (
	"io"
)

// A tuner joins a broadcast wherever it is: part way through a group of pictures, and with the picture
// sent ahead of its sound (a broadcaster's multiplex carries each picture half a second to a second and
// a half before the sound that goes with it). So the first sound in a tuned stream comes one to three
// seconds before the first picture anything can decode. FFmpeg, converting for HLS at a constant frame
// rate, fills that gap by showing the first picture over and over from where the sound starts: the
// viewer sees a picture standing still while the sound plays, and then the picture sets off (#1034).
//
// KeyframeStart starts the stream where a set-top box starts it: at the first picture that can be
// decoded on its own. The picture before it is left out, and every other stream of the programme (the
// sound, subtitles) is held back until its own timestamps reach that picture's, so all of them start
// together. The tables (PAT, PMT, the guide) always pass, and after the start everything passes as it
// is. A stream it can't make out (no picture in the programme, a picture it can't find a start in,
// sound that never reaches the picture's time) passes as it came, after a short wait at most.

const (
	// keyframeGiveUp: pictures (PES packets of the video stream) that may go by without a start that
	// can be decoded before the stream passes as it is. Broadcasters send one every half second to
	// two seconds; 300 is five seconds even at 60 a second.
	keyframeGiveUp = 300
	// joinGiveUp: pictures after the start before a stream whose timestamps never reach the
	// picture's passes anyway (about four seconds).
	joinGiveUp = 240
	// ptsFar: timestamps further apart than this aren't one programme's clock (seconds, 90 kHz).
	ptsFar = 10 * 90000
	// joinSlack: a sound frame that starts this little before the picture is part of it (about a
	// frame of sound).
	joinSlack = 90000 / 50
)

type esState int

const (
	esWaiting esState = iota // held back
	esPassing
)

// KeyframeStart wraps a transport stream so it starts at its first keyframe (see above).
func KeyframeStart(r io.ReadCloser) io.ReadCloser {
	return &keyframeStart{r: r, pmtPIDs: map[int]bool{}, es: map[int]esState{}, video: -1}
}

type keyframeStart struct {
	r     io.ReadCloser
	carry []byte
	out   []byte
	done  bool // everything passes from now on

	pmtPIDs map[int]bool
	es      map[int]esState // the programme's other streams, by PID
	video   int             // the picture's PID, -1 until a PMT names one
	vtype   int             // its stream type
	started bool            // the picture has started
	keyPTS  int64           // its first timestamp, -1 for none
	pics    int             // video PES starts seen while looking, or since the start
	pat     *Demux
}

func (k *keyframeStart) Read(p []byte) (int, error) {
	for len(k.out) == 0 {
		buf := make([]byte, 64*PacketSize)
		n, err := k.r.Read(buf)
		if n > 0 {
			k.feed(buf[:n])
		}
		if err != nil {
			if len(k.out) > 0 {
				break
			}
			return 0, err
		}
	}
	n := copy(p, k.out)
	k.out = k.out[n:]
	if len(k.out) == 0 {
		k.out = nil
	}
	return n, nil
}

func (k *keyframeStart) Close() error { return k.r.Close() }

// Underneath is the stream this reads, for a caller that needs to reach what it wraps.
func (k *keyframeStart) Underneath() io.ReadCloser { return k.r }

func (k *keyframeStart) feed(b []byte) {
	if k.done && len(k.carry) == 0 {
		k.out = append(k.out, b...)
		return
	}
	if len(k.carry) > 0 {
		need := PacketSize - len(k.carry)
		if len(b) < need {
			k.carry = append(k.carry, b...)
			return
		}
		k.carry = append(k.carry, b[:need]...)
		k.packet(k.carry)
		k.carry = k.carry[:0]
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
		if k.done {
			// Started: the rest of this read as it is, in whole packets, then the remainder.
			whole := len(b) / PacketSize * PacketSize
			k.out = append(k.out, b[:whole]...)
			b = b[whole:]
			break
		}
		k.packet(b[:PacketSize])
		b = b[PacketSize:]
	}
	if len(b) > 0 {
		k.carry = append(k.carry[:0], b...)
	}
}

func (k *keyframeStart) pass(p []byte) { k.out = append(k.out, p...) }

func (k *keyframeStart) packet(p []byte) {
	h, ok := ParsePacket(p)
	if !ok {
		return // damaged: FFmpeg would drop it too
	}
	switch {
	case h.PID == PIDPAT || k.pmtPIDs[h.PID]:
		k.table(h)
		k.pass(p)
		return
	case h.PID < 0x20 || h.PID == PIDPSIP || h.PID == 0x1fff:
		k.pass(p) // the network's own tables, the guide, stuffing
		return
	}
	st, known := k.es[h.PID]
	known = known || h.PID == k.video
	switch {
	case !known && k.video < 0:
		return // a stream no PMT has named yet: its start may be anywhere
	case !known:
		k.pass(p) // not this programme's
	case h.PID == k.video:
		k.picture(p, h)
	case st == esPassing:
		k.pass(p)
	default:
		k.other(p, h)
	}
	k.check()
}

// table follows the PAT to the PMTs, and a PMT to the programme's streams.
func (k *keyframeStart) table(h Header) {
	if k.pat == nil {
		k.pat = NewDemux(PIDPAT)
		k.pat.OnSec = k.section
	}
	if k.pmtPIDs[h.PID] {
		k.pat.Add(h.PID)
	}
	k.pat.Feed(h)
}

func (k *keyframeStart) section(pid int, s []byte) {
	if len(s) < 12 {
		return
	}
	switch s[0] {
	case 0x00: // PAT
		end := 3 + (int(s[1]&0x0f)<<8 | int(s[2])) - 4
		for i := 8; i+4 <= end && i+4 <= len(s); i += 4 {
			prog := int(s[i])<<8 | int(s[i+1])
			if prog != 0 {
				k.pmtPIDs[int(s[i+2]&0x1f)<<8|int(s[i+3])] = true
			}
		}
	case 0x02: // PMT
		end := 3 + (int(s[1]&0x0f)<<8 | int(s[2])) - 4
		i := 12 + (int(s[10]&0x0f)<<8 | int(s[11]))
		for i+5 <= end && i+5 <= len(s) {
			typ := int(s[i])
			pid := int(s[i+1]&0x1f)<<8 | int(s[i+2])
			info := int(s[i+3]&0x0f)<<8 | int(s[i+4])
			if _, seen := k.es[pid]; !seen && pid != k.video {
				if k.video < 0 && videoType(typ) {
					k.video, k.vtype = pid, typ
				} else {
					k.es[pid] = esWaiting
				}
			}
			i += 5 + info
		}
		if k.video < 0 && len(k.es) > 0 {
			k.done = true // sound alone (radio): nothing to wait for
		}
	}
}

// videoType: the PMT stream types of pictures a tuner carries.
func videoType(t int) bool {
	switch t {
	case 0x01, 0x02, 0x1b, 0x24, 0x10, 0x42, 0xea:
		return true
	}
	return false
}

func (k *keyframeStart) picture(p []byte, h Header) {
	if k.started {
		k.pass(p)
		if h.Start {
			k.pics++
		}
		return
	}
	if !h.Start || !h.HasPayload {
		return
	}
	k.pics++
	if randomAccess(p) || decodableStart(k.vtype, pesPayload(h.Payload)) {
		k.started = true
		k.keyPTS = pesPTS(h.Payload)
		k.pics = 0
		k.pass(p)
	}
}

func (k *keyframeStart) other(p []byte, h Header) {
	if !k.started || !h.Start || !h.HasPayload {
		return
	}
	pts := pesPTS(h.Payload)
	if pts < 0 || k.keyPTS < 0 {
		k.es[h.PID] = esPassing
		k.pass(p)
		return
	}
	d := ptsDiff(pts, k.keyPTS)
	if d >= -joinSlack || d > ptsFar || d < -ptsFar {
		k.es[h.PID] = esPassing
		k.pass(p)
	}
}

// check gives up waiting where waiting no longer makes sense.
func (k *keyframeStart) check() {
	if !k.started && k.pics > keyframeGiveUp {
		k.done = true
		return
	}
	if !k.started {
		return
	}
	if k.pics > joinGiveUp {
		k.done = true
		return
	}
	for _, st := range k.es {
		if st == esWaiting {
			return
		}
	}
	k.done = true
}

// ptsDiff is a-b on the 33-bit clock, wrapping.
func ptsDiff(a, b int64) int64 {
	const wrap = int64(1) << 33
	d := (a - b) % wrap
	if d > wrap/2 {
		d -= wrap
	} else if d < -wrap/2 {
		d += wrap
	}
	return d
}

// randomAccess: the packet's adaptation field says a picture that can be decoded on its own starts here.
func randomAccess(p []byte) bool {
	if p[3]&0x20 == 0 || p[4] == 0 {
		return false
	}
	return p[5]&0x40 != 0
}

// pesHeader returns the length of a PES header with its optional fields, or -1.
func pesHeader(b []byte) int {
	if len(b) < 9 || b[0] != 0 || b[1] != 0 || b[2] != 1 {
		return -1
	}
	switch b[3] {
	case 0xbc, 0xbe, 0xbf, 0xf0, 0xf1, 0xf2, 0xf8, 0xff:
		return 6
	}
	return 9 + int(b[8])
}

func pesPayload(b []byte) []byte {
	n := pesHeader(b)
	if n < 0 || n > len(b) {
		return nil
	}
	return b[n:]
}

// pesPTS is the PES packet's presentation time stamp, -1 for none.
func pesPTS(b []byte) int64 {
	if pesHeader(b) <= 6 || len(b) < 14 || b[7]&0x80 == 0 {
		return -1
	}
	return int64(b[9]>>1&7)<<30 | int64(b[10])<<22 | int64(b[11]>>1)<<15 | int64(b[12])<<7 | int64(b[13]>>1)
}

// decodableStart looks at the start of a picture's data for what a decoder may start from: a sequence
// header (MPEG-1/2), a sequence parameter set or IDR slice (H.264), a parameter set or random access
// picture (HEVC).
func decodableStart(typ int, b []byte) bool {
	for i := 0; i+3 < len(b); i++ {
		if b[i] != 0 || b[i+1] != 0 || b[i+2] != 1 {
			continue
		}
		c := b[i+3]
		switch typ {
		case 0x01, 0x02:
			if c == 0xb3 {
				return true
			}
		case 0x1b:
			if t := c & 0x1f; t == 5 || t == 7 {
				return true
			}
		case 0x24:
			if t := c >> 1 & 0x3f; (t >= 16 && t <= 21) || t == 32 || t == 33 {
				return true
			}
		}
	}
	return false
}
