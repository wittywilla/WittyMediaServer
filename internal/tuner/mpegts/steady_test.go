// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package mpegts

import (
	"bytes"
	"io"
	"reflect"
	"testing"
)

// patFor and pmtFor make the tables of a service: its PMT PID, and its streams as (type, pid) pairs.
func patFor(service, pmtPID int) []byte {
	return packet(PIDPAT, true, false, -1, append([]byte{0}, section(0x00, []byte{0, 1, 0xc1, 0, 0, byte(service >> 8), byte(service), 0xe0 | byte(pmtPID>>8), byte(pmtPID)})...))
}

func pmtFor(service, pmtPID int, streams ...[2]int) []byte {
	pcr := streams[0][1]
	body := []byte{byte(service >> 8), byte(service), 0xc1, 0, 0, 0xe0 | byte(pcr>>8), byte(pcr), 0xf0, 0}
	for _, s := range streams {
		body = append(body, byte(s[0]), 0xe0|byte(s[1]>>8), byte(s[1]), 0xf0, 0)
	}
	return packet(pmtPID, true, false, -1, append([]byte{0}, section(0x02, body)...))
}

// A picture that can be decoded on its own, one that can't, and sound: PES packets with their times (90 kHz).
func vkey(pid int, pts int64) []byte   { return pes(pid, 0xe0, pts, false, h264Key...) }
func vinter(pid int, pts int64) []byte { return pes(pid, 0xe0, pts, false, h264Inter...) }
func sound(pid int, pts int64) []byte  { return pes(pid, 0xc0, pts, false, 0xff, 0xf1) }

// out lists each packet that went out: its PID, and its PES time (-1 for none).
type outPacket struct {
	PID int
	PTS int64
}

func outPackets(b []byte) []outPacket {
	var out []outPacket
	for len(b) >= PacketSize {
		h, _ := ParsePacket(b[:PacketSize])
		pts := int64(-1)
		if h.Start && h.PID != PIDPAT {
			pts = pesPTS(h.Payload)
		}
		out = append(out, outPacket{h.PID, pts})
		b = b[PacketSize:]
	}
	return out
}

func steadyOut(t *testing.T, in []byte) []outPacket {
	t.Helper()
	out, err := io.ReadAll(Steady(&stream{data: in, pieces: []int{100, 7, 500, 188}}))
	if err != nil {
		t.Fatal(err)
	}
	return outPackets(out)
}

func joined(ps ...[]byte) []byte {
	var b []byte
	for _, p := range ps {
		b = append(b, p...)
	}
	return b
}

// A programme on 0x100/0x101 (PMT 0x1000, service 1), a break on 0x300/0x301 (PMT 0x400, service 7) on a clock of its
// own, the programme again. Through Steady: the break comes on 0x100 and 0x101 under the programme's own tables, its
// picture from its keyframe and its sound from there, and its clock carried on a frame (3003) after the programme's
// last picture; back to the programme, the same.
func TestSteadyKeepsABreakOnTheProgrammesStreams(t *testing.T) {
	prog := pmtFor(1, 0x1000, [2]int{0x1b, 0x100}, [2]int{0x81, 0x101})
	in := joined(patFor(1, 0x1000), prog, vkey(0x100, 90000), sound(0x101, 90000),
		patFor(7, 0x400), pmtFor(7, 0x400, [2]int{0x1b, 0x300}, [2]int{0x81, 0x301}),
		sound(0x301, 4_990_000),  // before the break's keyframe: left out
		vinter(0x300, 4_997_000), // no keyframe yet: left out
		vkey(0x300, 5_000_000), sound(0x301, 5_000_000), vinter(0x300, 5_003_003),
		patFor(1, 0x1000), prog, vinter(0x100, 897_000), vkey(0x100, 900_000), sound(0x101, 900_000))
	got := steadyOut(t, in)
	want := []outPacket{{0, -1}, {0x1000, -1}, {0x100, 90000}, {0x101, 90000},
		{0, -1}, {0x1000, -1}, {0x100, 93003}, {0x101, 93003}, {0x100, 96006},
		{0, -1}, {0x1000, -1}, {0x100, 99009}, {0x101, 99009}}
	if !reflect.DeepEqual(got, want) {
		t.Errorf("out:\n got %v\nwant %v", got, want)
	}
}

// A break whose picture is another kind (MPEG-2 for an H.264 programme) can't take the picture's place: it is left out
// (FFmpeg reads the programme's picture as H.264, and the break's would be a stream it never reads). Its sound still
// moves, from its first packet, its clock carried on from the programme's.
func TestSteadyLeavesAnotherKindOfPicture(t *testing.T) {
	in := joined(patFor(1, 0x1000), pmtFor(1, 0x1000, [2]int{0x1b, 0x100}, [2]int{0x0f, 0x101}), vkey(0x100, 90000),
		patFor(7, 0x400), pmtFor(7, 0x400, [2]int{0x02, 0x300}, [2]int{0x0f, 0x301}), vkey(0x300, 700_000), sound(0x301, 700_000))
	got := steadyOut(t, in)
	if last := got[len(got)-1]; last.PID != 0x101 || last.PTS != 93003 {
		t.Errorf("the break's sound went out as %+v, want on 0x101 at 93003", last)
	}
	for _, p := range got {
		if p.PID == 0x300 {
			t.Errorf("the MPEG-2 picture went out on its own PID: %v", got)
		}
	}
}

// After a break, the programme comes back with tables of a new version and a sound track added: it is the programme
// (its picture is where it was), so its new tables go out as they are, its streams on their own PIDs, the new track
// too. A late packet of the break's after it ended is left out.
func TestSteadyHandsBackToAChangedProgramme(t *testing.T) {
	v2 := pmtFor(1, 0x1000, [2]int{0x1b, 0x100}, [2]int{0x81, 0x101}, [2]int{0x81, 0x102})
	in := joined(patFor(1, 0x1000), pmtFor(1, 0x1000, [2]int{0x1b, 0x100}, [2]int{0x81, 0x101}), vkey(0x100, 90000),
		patFor(7, 0x400), pmtFor(7, 0x400, [2]int{0x1b, 0x300}, [2]int{0x81, 0x301}), vkey(0x300, 500_000),
		patFor(1, 0x1000), v2, vkey(0x100, 900_000), sound(0x101, 900_000), sound(0x102, 900_000), vinter(0x300, 503_003))
	out, _ := io.ReadAll(Steady(&stream{data: in}))
	got := outPackets(out)
	var pidsOut []int
	for _, p := range got[len(got)-5:] {
		pidsOut = append(pidsOut, p.PID)
	}
	if want := []int{0, 0x1000, 0x100, 0x101, 0x102}; !reflect.DeepEqual(pidsOut, want) {
		t.Errorf("after the break: PIDs %x, want %x", pidsOut, want)
	}
	pmt := out[len(out)-4*PacketSize : len(out)-3*PacketSize]
	if !bytes.Equal(pmt[4:], v2[4:]) {
		t.Errorf("the programme's own new PMT didn't go out as it came")
	}
}

// Within the programme, its PMT changes (a new version naming another sound track) with no break: passed as it is.
func TestSteadyFollowsTheProgrammesOwnChanges(t *testing.T) {
	in := joined(patFor(1, 0x1000), pmtFor(1, 0x1000, [2]int{0x1b, 0x100}, [2]int{0x81, 0x101}), vkey(0x100, 90000),
		pmtFor(1, 0x1000, [2]int{0x1b, 0x100}, [2]int{0x0f, 0x105}), vinter(0x100, 93003), sound(0x105, 93003))
	out, _ := io.ReadAll(Steady(&stream{data: in}))
	if !bytes.Equal(out, in) {
		t.Errorf("the programme's own change was altered: %v", outPackets(out))
	}
}

// A stream that never changes its tables passes byte for byte.
func TestSteadyPassesAPlainStream(t *testing.T) {
	var in []byte
	for i := int64(0); i < 5; i++ {
		in = joined(in, patFor(1, 0x1000), pmtFor(1, 0x1000, [2]int{0x1b, 0x100}, [2]int{0x0f, 0x101}), vinter(0x100, 90000+i*3003), sound(0x101, 90000+i*3003))
	}
	out, _ := io.ReadAll(Steady(&stream{data: in, pieces: []int{50, 188, 3}}))
	if !bytes.Equal(out, in) {
		t.Error("a stream with steady tables was changed")
	}
}

// Moving a break onto the programme's PIDs keeps each PID's continuity counter going, so FFmpeg sees no lost packets.
func TestSteadyKeepsTheCountersGoing(t *testing.T) {
	cc := func(p []byte, n byte) []byte { p[3] = p[3]&0xf0 | n; return p }
	in := joined(patFor(1, 0x1000), pmtFor(1, 0x1000, [2]int{0x1b, 0x100}), cc(vkey(0x100, 90000), 4), cc(vinter(0x100, 93003), 5),
		patFor(7, 0x400), pmtFor(7, 0x400, [2]int{0x1b, 0x300}), cc(vkey(0x300, 500_000), 11), cc(vinter(0x300, 503_003), 12),
		patFor(1, 0x1000), pmtFor(1, 0x1000, [2]int{0x1b, 0x100}), cc(vkey(0x100, 900_000), 9))
	out, _ := io.ReadAll(Steady(&stream{data: in}))
	var got []byte
	for b := out; len(b) >= PacketSize; b = b[PacketSize:] {
		if h, _ := ParsePacket(b[:PacketSize]); h.PID == 0x100 {
			got = append(got, b[3]&0x0f)
		}
	}
	if want := []byte{4, 5, 6, 7, 8}; !bytes.Equal(got, want) {
		t.Errorf("counters on the programme's picture PID %v, want %v", got, want)
	}
}

func FuzzSteady(f *testing.F) {
	f.Add(joined(patFor(1, 0x1000), pmtFor(1, 0x1000, [2]int{0x1b, 0x100}), vkey(0x100, 90000),
		patFor(7, 0x400), pmtFor(7, 0x400, [2]int{0x1b, 0x300}), vkey(0x300, 500_000)))
	f.Fuzz(func(t *testing.T, b []byte) {
		_, _ = io.ReadAll(Steady(&stream{data: b}))
	})
}
