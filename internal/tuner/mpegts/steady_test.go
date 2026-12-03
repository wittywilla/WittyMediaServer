// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package mpegts

import (
	"bytes"
	"io"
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

// pids lists the PID of every packet, in order.
func pids(b []byte) []int {
	var out []int
	for len(b) >= PacketSize {
		h, _ := ParsePacket(b[:PacketSize])
		out = append(out, h.PID)
		b = b[PacketSize:]
	}
	return out
}

// A programme on 0x100/0x101 (PMT 0x1000, service 1); a break on 0x300/0x301 (PMT 0x400, service 7); the programme
// again. Through Steady the break's picture and sound come on 0x100 and 0x101, under the programme's own tables.
func TestSteadyKeepsABreakOnTheProgrammesStreams(t *testing.T) {
	es := func(pid int) []byte { return packet(pid, true, false, -1, []byte{0, 0, 1, 0xe0}) }
	var in []byte
	add := func(ps ...[]byte) {
		for _, p := range ps {
			in = append(in, p...)
		}
	}
	add(patFor(1, 0x1000), pmtFor(1, 0x1000, [2]int{0x1b, 0x100}, [2]int{0x81, 0x101}), es(0x100), es(0x101))
	add(patFor(7, 0x400), pmtFor(7, 0x400, [2]int{0x1b, 0x300}, [2]int{0x81, 0x301}), es(0x300), es(0x301), es(0x300))
	add(patFor(1, 0x1000), pmtFor(1, 0x1000, [2]int{0x1b, 0x100}, [2]int{0x81, 0x101}), es(0x100), es(0x101))
	out, err := io.ReadAll(Steady(&stream{data: in, pieces: []int{100, 7, 500}}))
	if err != nil {
		t.Fatal(err)
	}
	got := pids(out)
	want := []int{0, 0x1000, 0x100, 0x101, 0, 0x1000, 0x100, 0x101, 0x100, 0, 0x1000, 0x100, 0x101}
	if len(got) != len(want) {
		t.Fatalf("PIDs out %x, want %x", got, want)
	}
	for i := range got {
		if got[i] != want[i] {
			t.Fatalf("PIDs out %x, want %x", got, want)
		}
	}
	// The tables sent during the break are the programme's own.
	pat := out[4*PacketSize : 5*PacketSize]
	if !bytes.Equal(pat[5:5+12], patFor(1, 0x1000)[5:5+12]) {
		t.Errorf("the PAT during the break isn't the programme's: % x", pat[:20])
	}
	// The break's own payload is untouched: only the PID (and the continuity counter) moved.
	if p := out[6*PacketSize : 7*PacketSize]; !bytes.Equal(p[4:], es(0x300)[4:]) {
		t.Errorf("a moved packet changed beyond its PID")
	}
}

// A break whose picture is another kind (MPEG-2 for an H.264 programme) can't take the picture's place: it is left
// out (FFmpeg reads the programme's picture as H.264, and the break's would be a stream it never reads), and its sound
// still moves.
func TestSteadyLeavesAnotherKindOfPicture(t *testing.T) {
	es := func(pid int) []byte { return packet(pid, true, false, -1, []byte{0, 0, 1, 0xe0}) }
	in := append(patFor(1, 0x1000), pmtFor(1, 0x1000, [2]int{0x1b, 0x100}, [2]int{0x0f, 0x101})...)
	in = append(in, patFor(7, 0x400)...)
	in = append(in, pmtFor(7, 0x400, [2]int{0x02, 0x300}, [2]int{0x0f, 0x301})...)
	in = append(in, es(0x300)...)
	in = append(in, es(0x301)...)
	out, _ := io.ReadAll(Steady(&stream{data: in}))
	got := pids(out)
	if got[len(got)-1] != 0x101 {
		t.Errorf("PIDs out %x: want the AAC sound moved to 0x101", got)
	}
	for _, p := range got {
		if p == 0x300 {
			t.Errorf("PIDs out %x: the MPEG-2 picture went out on its own PID", got)
		}
	}
}

// A stream that never changes its tables passes byte for byte.
func TestSteadyPassesAPlainStream(t *testing.T) {
	es := func(pid int) []byte { return packet(pid, true, false, -1, []byte{0, 0, 1, 0xe0, 1, 2, 3}) }
	var in []byte
	for i := 0; i < 5; i++ {
		in = append(in, patFor(1, 0x1000)...)
		in = append(in, pmtFor(1, 0x1000, [2]int{0x1b, 0x100}, [2]int{0x0f, 0x101})...)
		in = append(in, es(0x100)...)
		in = append(in, es(0x101)...)
	}
	out, _ := io.ReadAll(Steady(&stream{data: in, pieces: []int{50, 188, 3}}))
	if !bytes.Equal(out, in) {
		t.Error("a stream with steady tables was changed")
	}
}

func FuzzSteady(f *testing.F) {
	f.Add(append(patFor(1, 0x1000), pmtFor(1, 0x1000, [2]int{0x1b, 0x100})...))
	f.Fuzz(func(t *testing.T, b []byte) {
		_, _ = io.ReadAll(Steady(&stream{data: b}))
	})
}

// After a break, the programme comes back with tables of a new version and a sound track added: it is the programme
// (its picture is where it was), so its new tables go out as they are and nothing is moved.
func TestSteadyHandsBackToAChangedProgramme(t *testing.T) {
	es := func(pid int) []byte { return packet(pid, true, false, -1, []byte{0, 0, 1, 0xe0}) }
	var in []byte
	add := func(ps ...[]byte) {
		for _, p := range ps {
			in = append(in, p...)
		}
	}
	add(patFor(1, 0x1000), pmtFor(1, 0x1000, [2]int{0x1b, 0x100}, [2]int{0x81, 0x101}), es(0x100))
	add(patFor(7, 0x400), pmtFor(7, 0x400, [2]int{0x1b, 0x300}, [2]int{0x81, 0x301}), es(0x300))
	back := len(in)
	add(patFor(1, 0x1000), pmtFor(1, 0x1000, [2]int{0x1b, 0x100}, [2]int{0x81, 0x101}, [2]int{0x81, 0x102}), es(0x100), es(0x101), es(0x102))
	add(es(0x300)) // a late packet of the break's, after it ended: left out
	out, _ := io.ReadAll(Steady(&stream{data: in}))
	// As they came, but for the continuity counters, which carry on from the break's on the same PIDs.
	if want := in[back : len(in)-PacketSize]; !sameButCounters(out[back:], want) {
		t.Errorf("after the break the programme's own changed tables and streams were altered:\nout  %x\nwant %x", pids(out[back:]), pids(want))
	}
}

// sameButCounters compares two runs of packets, leaving out the continuity counters.
func sameButCounters(a, b []byte) bool {
	if len(a) != len(b) {
		return false
	}
	for i := range a {
		if i%PacketSize == 3 {
			if a[i]&0xf0 != b[i]&0xf0 {
				return false
			}
			continue
		}
		if a[i] != b[i] {
			return false
		}
	}
	return true
}

// Moving a break onto the programme's PIDs keeps each PID's continuity counter going, so FFmpeg sees no lost packets.
func TestSteadyKeepsTheCountersGoing(t *testing.T) {
	cc := func(pid int, n byte) []byte {
		p := packet(pid, true, false, -1, []byte{0, 0, 1, 0xe0})
		p[3] = p[3]&0xf0 | n
		return p
	}
	var in []byte
	add := func(ps ...[]byte) {
		for _, p := range ps {
			in = append(in, p...)
		}
	}
	add(patFor(1, 0x1000), pmtFor(1, 0x1000, [2]int{0x1b, 0x100}), cc(0x100, 4), cc(0x100, 5))
	add(patFor(7, 0x400), pmtFor(7, 0x400, [2]int{0x1b, 0x300}), cc(0x300, 11), cc(0x300, 12))
	add(patFor(1, 0x1000), pmtFor(1, 0x1000, [2]int{0x1b, 0x100}), cc(0x100, 9))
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

// Within the programme, its PMT changes (a new version naming another sound track) with no break: passed as it is.
func TestSteadyFollowsTheProgrammesOwnChanges(t *testing.T) {
	es := func(pid int) []byte { return packet(pid, true, false, -1, []byte{0, 0, 1, 0xe0}) }
	in := append(patFor(1, 0x1000), pmtFor(1, 0x1000, [2]int{0x1b, 0x100}, [2]int{0x81, 0x101})...)
	in = append(in, es(0x100)...)
	in = append(in, pmtFor(1, 0x1000, [2]int{0x1b, 0x100}, [2]int{0x0f, 0x105})...)
	in = append(in, es(0x105)...)
	out, _ := io.ReadAll(Steady(&stream{data: in}))
	if !bytes.Equal(out, in) {
		t.Errorf("the programme's own change was altered: %x", pids(out))
	}
}
