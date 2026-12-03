// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package hls

import (
	"strings"
	"testing"

	"github.com/wittywilla/wittymediaserver/internal/ffmpeg"
)

// A small machine converts a live picture with the fastest preset, at most 1080 lines (720 from 4K), in 2-second
// segments, so a tune-in isn't a picture standing still while the processor can't keep up. A
// larger machine is as before.
func TestLiveOnASmallMachine(t *testing.T) {
	file := &LiveInput{InputArgs: ffmpeg.FileInput("/m/hdr.mkv"), Seek: 300, Duration: 60, AudioIndex: 0, Height: 2160, VideoCodec: "hevc", PixFmt: "yuv420p10le"}

	m := liveTestManager(t)
	m.smallMachine = func() bool { return true }
	s := m.newLive(LiveSpec{ID: "small"})
	if s.Spec.SegmentSec != smallLiveSegmentSec {
		t.Errorf("segments of %v s on a small machine, want %d", s.Spec.SegmentSec, smallLiveSegmentSec)
	}
	args := strings.Join(s.liveArgs(file, 1, true), " ")
	for _, want := range []string{"-preset " + smallLivePreset, "scale=-2:'min(ih,720)'", "-hls_time 2.000"} {
		if !strings.Contains(args, want) {
			t.Errorf("a small machine's live conversion lacks %q:\n%s", want, args)
		}
	}
	// A 1080p picture keeps its 1080 lines.
	hd := strings.Join(s.liveArgs(&LiveInput{InputArgs: ffmpeg.FileInput("/m/hd.mkv"), Duration: 60, AudioIndex: 0, Height: 1080, VideoCodec: "hevc", PixFmt: "yuv420p10le"}, 3, true), " ")
	if strings.Contains(hd, "min(ih,720)") {
		t.Errorf("1080p is converted at 1080 lines:\n%s", hd)
	}
	// A preset asked for (the owner's low power setting) is kept.
	asked := strings.Join(m.newLive(LiveSpec{ID: "asked", Preset: "superfast"}).liveArgs(file, 1, true), " ")
	if !strings.Contains(asked, "-preset superfast") {
		t.Errorf("the preset asked for is kept:\n%s", asked)
	}
	// A copy isn't converted, so nothing about it changes.
	copied := strings.Join(s.liveArgs(&LiveInput{InputArgs: ffmpeg.FileInput("/m/a.mkv"), AudioIndex: 0, Height: 2160, CopyVideo: true}, 2, false), " ")
	if strings.Contains(copied, "min(ih,") || strings.Contains(copied, "-preset") {
		t.Errorf("a copy is left as it is:\n%s", copied)
	}

	big := liveTestManager(t)
	big.smallMachine = func() bool { return false }
	b := big.newLive(LiveSpec{ID: "big"})
	if b.Spec.SegmentSec != 4 {
		t.Errorf("segments of %v s on a larger machine, want 4", b.Spec.SegmentSec)
	}
	bargs := strings.Join(b.liveArgs(file, 1, true), " ")
	if strings.Contains(bargs, "ultrafast") || strings.Contains(bargs, "min(ih,1080)") {
		t.Errorf("a larger machine is as before:\n%s", bargs)
	}
}

// A small machine's library channel is ready on its first short segment: its first run is made ahead of
// the clock, so the next is already coming. A tuner's isn't: it comes at viewing speed, and a player started
// on one segment had nothing in hand and ran out of picture while the sound played on (#1034).
func TestLiveReadyOnASmallMachine(t *testing.T) {
	m := liveTestManager(t)
	m.smallMachine = func() bool { return true }
	isReady := func(s *LiveSession) bool {
		select {
		case <-s.ready:
			return true
		default:
			return false
		}
	}
	lib := m.newLive(LiveSpec{ID: "lib", WindowSec: 100})
	lib.addSegment("a.ts", 2)
	if !isReady(lib) {
		t.Error("a library channel made ahead of the clock isn't ready on its first segment")
	}
	tuner := m.newLive(LiveSpec{ID: "tuner", WindowSec: 100})
	tuner.realtime = true
	tuner.addSegment("a.ts", 2)
	if isReady(tuner) {
		t.Error("a tuner's stream is ready on one segment of 2 s, with nothing behind it")
	}
	tuner.addSegment("b.ts", 2)
	if !isReady(tuner) {
		t.Error("a tuner's stream isn't ready on its second segment")
	}
}
