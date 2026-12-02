// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package mpegts

import (
	"io"
	"testing"
)

const (
	tVideo = 0x100
	tAudio = 0x101
	tPMT   = 0x1000
)

func pat() []byte {
	return packet(PIDPAT, true, false, -1, append([]byte{0}, section(0x00, []byte{0, 1, 0xc1, 0, 0, 0, 1, 0xe0 | tPMT>>8, tPMT & 0xff})...))
}

// pmt names an H.264 picture and the streams given: (type, pid) pairs.
func pmt(streams ...[2]int) []byte {
	body := []byte{0, 1, 0xc1, 0, 0, 0xe0 | tVideo>>8, tVideo & 0xff, 0xf0, 0}
	streams = append([][2]int{{0x1b, tVideo}}, streams...)
	for _, s := range streams {
		body = append(body, byte(s[0]), 0xe0|byte(s[1]>>8), byte(s[1]), 0xf0, 0)
	}
	return packet(tPMT, true, false, -1, append([]byte{0}, section(0x02, body)...))
}

// pes starts a PES packet with a PTS (90 kHz), and data after its header.
func pes(pid int, sid byte, pts int64, rai bool, data ...byte) []byte {
	h := []byte{0, 0, 1, sid, 0, 0, 0x80, 0x80, 5,
		byte(0x21 | (pts>>30&7)<<1), byte(pts >> 22), byte(pts>>14 | 1), byte(pts >> 7), byte(pts<<1 | 1)}
	adapt := -1
	if rai {
		adapt = 1
	}
	p := packet(pid, true, false, adapt, append(h, data...))
	if rai {
		p[5] = 0x40
	}
	return p
}

var (
	h264Key   = []byte{0, 0, 0, 1, 9, 0xf0, 0, 0, 0, 1, 0x67, 0x64} // AUD, SPS
	h264Inter = []byte{0, 0, 0, 1, 9, 0xf0, 0, 0, 0, 1, 0x41, 0x9a} // AUD, a P slice
)

// ptsOf reads the PTS of each PES start of a PID in the output, in order.
func ptsOf(t *testing.T, b []byte, pid int) []int64 {
	t.Helper()
	var out []int64
	for len(b) >= PacketSize {
		h, ok := ParsePacket(b[:PacketSize])
		if ok && h.PID == pid && h.Start {
			out = append(out, pesPTS(h.Payload))
		}
		b = b[PacketSize:]
	}
	return out
}

func readAll(t *testing.T, in []byte, pieces ...int) []byte {
	t.Helper()
	r := KeyframeStart(&stream{data: in, pieces: pieces})
	out, err := io.ReadAll(r)
	if err != nil {
		t.Fatal(err)
	}
	return out
}

// A broadcast joined part way: sound from 1.0 s, the picture sent a second ahead of it, its first
// keyframe at 2.5 s. What FFmpeg gets starts with the keyframe, and the sound from 2.5 s.
func TestKeyframeStartStartsAtTheKeyframeWithItsSound(t *testing.T) {
	var in []byte
	in = append(in, pat()...)
	in = append(in, pmt([2]int{0x0f, tAudio})...)
	const s = 90000
	// Picture at 2.0, 2.2 (no keyframe), 2.5 (keyframe), 2.7, ... interleaved with sound a second behind.
	vpts := []int64{2 * s, 2*s + s/5, 5 * s / 2, 5*s/2 + s/5, 3 * s, 3*s + s/5, 7 * s / 2, 4 * s}
	for i, v := range vpts {
		data := h264Inter
		if v == 5*s/2 {
			data = h264Key
		}
		in = append(in, pes(tVideo, 0xe0, v, false, data...)...)
		in = append(in, packet(tVideo, false, false, -1, []byte{1, 2, 3})...) // the rest of the picture
		in = append(in, pes(tAudio, 0xc0, int64(s+i*s/2), false, 0xff, 0xf1)...)
	}
	out := readAll(t, in, 100, 1000, 7, 188*3)
	if len(out)%PacketSize != 0 {
		t.Fatalf("output isn't whole packets: %d bytes", len(out))
	}
	if h, _ := ParsePacket(out[:PacketSize]); h.PID != PIDPAT {
		t.Errorf("the PAT should come first, got PID %#x", h.PID)
	}
	v := ptsOf(t, out, tVideo)
	if len(v) == 0 || v[0] != 5*s/2 {
		t.Fatalf("picture starts at %v, want the keyframe at %d", v, 5*s/2)
	}
	a := ptsOf(t, out, tAudio)
	if len(a) == 0 || a[0] < 5*s/2-joinSlack {
		t.Fatalf("sound starts at %v, before the picture's %d", a, 5*s/2)
	}
	// Everything from the start on passes: the sound PES at 2.5, 3.0, 3.5, 4.0, 4.5.
	if len(a) != 5 || len(v) != 6 {
		t.Errorf("after the start: %d sound and %d pictures, want 5 and 6", len(a), len(v))
	}
}

// The adaptation field's random access flag is a start too, whatever the codec.
func TestKeyframeStartByRandomAccessFlag(t *testing.T) {
	in := append(pat(), pmt([2]int{0x81, tAudio})...)
	in = append(in, pes(tVideo, 0xe0, 9000, false, 0, 0, 1, 0)...)
	in = append(in, pes(tVideo, 0xe0, 12000, true, 0, 0, 1, 0)...)
	in = append(in, pes(tAudio, 0xbd, 12000, false, 0x0b, 0x77)...)
	out := readAll(t, in)
	if v := ptsOf(t, out, tVideo); len(v) != 1 || v[0] != 12000 {
		t.Errorf("picture %v, want it from 12000", v)
	}
	if a := ptsOf(t, out, tAudio); len(a) != 1 {
		t.Errorf("sound %v, want it from 12000", a)
	}
}

func TestDecodableStart(t *testing.T) {
	for _, tc := range []struct {
		typ  int
		data []byte
		want bool
	}{
		{0x02, []byte{0, 0, 1, 0xb3, 1}, true},    // MPEG-2 sequence header
		{0x02, []byte{0, 0, 1, 0x00, 1}, false},   // a picture alone
		{0x1b, h264Key, true},                     // SPS
		{0x1b, []byte{0, 0, 1, 0x65, 0x88}, true}, // IDR slice
		{0x1b, h264Inter, false},                  // P slice
		{0x24, []byte{0, 0, 1, 0x40, 1}, true},    // HEVC VPS
		{0x24, []byte{0, 0, 1, 0x26, 1}, true},    // HEVC IDR_W_RADL
		{0x24, []byte{0, 0, 1, 0x02, 1}, false},   // HEVC trailing picture
		{0x1b, []byte{0, 0, 1}, false},            // cut short
	} {
		if got := decodableStart(tc.typ, tc.data); got != tc.want {
			t.Errorf("type %#x % x: %v, want %v", tc.typ, tc.data, got, tc.want)
		}
	}
}

// Sound alone (a radio channel) passes from the PMT on.
func TestKeyframeStartRadio(t *testing.T) {
	body := []byte{0, 1, 0xc1, 0, 0, 0xe0 | tAudio>>8, tAudio & 0xff, 0xf0, 0, 0x0f, 0xe0 | tAudio>>8, tAudio & 0xff, 0xf0, 0}
	in := append(pat(), packet(tPMT, true, false, -1, append([]byte{0}, section(0x02, body)...))...)
	for i := 0; i < 5; i++ {
		in = append(in, pes(tAudio, 0xc0, int64(i*1800), false, 0xff, 0xf1)...)
	}
	if a := ptsOf(t, readAll(t, in), tAudio); len(a) != 5 {
		t.Errorf("radio: %d of 5 sound PES passed", len(a))
	}
}

// A picture with no start it can find passes anyway, after a few seconds of looking.
func TestKeyframeStartGivesUp(t *testing.T) {
	in := append(pat(), pmt([2]int{0x0f, tAudio})...)
	n := keyframeGiveUp + 20
	for i := 0; i < n; i++ {
		in = append(in, pes(tVideo, 0xe0, int64(90000+i*1500), false, h264Inter...)...)
		in = append(in, pes(tAudio, 0xc0, int64(90000+i*1500), false, 0xff, 0xf1)...)
	}
	out := readAll(t, in)
	v, a := ptsOf(t, out, tVideo), ptsOf(t, out, tAudio)
	if len(v) == 0 || len(v) > n-keyframeGiveUp+1 || len(a) == 0 {
		t.Errorf("after giving up: %d pictures and %d sound PES passed of %d", len(v), len(a), n)
	}
}

// Sound whose clock is nowhere near the picture's (a broken multiplex) isn't held back for ever.
func TestKeyframeStartSoundOnAnotherClock(t *testing.T) {
	in := append(pat(), pmt([2]int{0x0f, tAudio})...)
	in = append(in, pes(tVideo, 0xe0, 900000, false, h264Key...)...)
	in = append(in, pes(tAudio, 0xc0, 90000, false, 0xff, 0xf1)...) // 9 s before: not this picture's
	in = append(in, pes(tAudio, 0xc0, 90000*40, false, 0xff, 0xf1)...)
	if a := ptsOf(t, readAll(t, in), tAudio); len(a) != 1 || a[0] != 90000*40 {
		t.Errorf("sound %v, want the far one passed", a)
	}
}

func TestPTSDiffWraps(t *testing.T) {
	const wrap = int64(1) << 33
	if d := ptsDiff(100, wrap-100); d != 200 {
		t.Errorf("across the wrap: %d, want 200", d)
	}
	if d := ptsDiff(wrap-100, 100); d != -200 {
		t.Errorf("back across the wrap: %d, want -200", d)
	}
}

func FuzzKeyframeStart(f *testing.F) {
	f.Add(append(pat(), pmt([2]int{0x0f, tAudio})...))
	f.Fuzz(func(t *testing.T, b []byte) {
		out, _ := io.ReadAll(KeyframeStart(&stream{data: b}))
		if len(out) > len(b) {
			t.Fatalf("more out (%d) than in (%d)", len(out), len(b))
		}
	})
}
