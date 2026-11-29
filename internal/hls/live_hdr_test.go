// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package hls

import (
	"strings"
	"testing"

	"github.com/wittywilla/wittymediaserver/internal/ffmpeg"
)

// Who maps a live HDR picture to an ordinary one (#781): the chip whenever it can, a larger machine's
// processor, and on a small machine with no chip nobody, since the processor can't do it in time there.
func TestLiveToneMapRule(t *testing.T) {
	hdr := &LiveInput{ToneMap: "hdr10"}
	for _, c := range []struct {
		name        string
		in          *LiveInput
		small, chip bool
		want        liveHDR
	}{
		{"an ordinary picture", &LiveInput{}, true, true, hdrNone},
		{"a copy is sent as it is", &LiveInput{ToneMap: "hdr10", CopyVideo: true}, false, true, hdrNone},
		{"a slate isn't HDR", &LiveInput{ToneMap: "hlg", Slate: true}, false, false, hdrNone},
		{"the chip, on a small machine", hdr, true, true, hdrOnChip},
		{"the chip, on a larger one", hdr, false, true, hdrOnChip},
		{"a larger machine's processor", hdr, false, false, hdrProcessor},
		{"HLG on a larger machine's processor", &LiveInput{ToneMap: "hlg"}, false, false, hdrProcessor},
		{"a small machine with no chip leaves it", hdr, true, false, hdrLeft},
	} {
		if got := liveToneMap(c.in, c.small, c.chip); got != c.want {
			t.Errorf("%s: %v, want %v", c.name, got, c.want)
		}
	}
	if hdrLeft.mapped() || hdrNone.mapped() || !hdrOnChip.mapped() || !hdrProcessor.mapped() {
		t.Error("mapped() says which of them map the picture")
	}
}

// The command lines each of those gives.
func TestLiveHDRCommandLines(t *testing.T) {
	file := func() *LiveInput {
		return &LiveInput{InputArgs: ffmpeg.FileInput("/m/hdr.mkv"), Duration: 60, AudioIndex: 0, Height: 1080, VideoCodec: "hevc", PixFmt: "yuv420p10le", ToneMap: "hdr10"}
	}
	const cpuMap = "tonemap=tonemap=hable"

	// A larger machine with no chip: mapped by the processor, brought to the stream's size on the way.
	big := liveTestManager(t)
	s := big.newLive(LiveSpec{ID: "big", MaxHeight: 720})
	args, hc := s.liveArgsHW(file(), 1, false)
	got := strings.Join(args, " ")
	if !strings.Contains(got, "smpte2084") || !strings.Contains(got, cpuMap) || !strings.Contains(got, "zscale=w=-2:h='min(ih,720)'") {
		t.Errorf("a larger machine maps HDR10 on the processor at the stream's size:\n%s", got)
	}
	if strings.Contains(got, "scale=-2:'min(ih,720)'") || strings.Contains(got, "vulkan") || hc.placebo {
		t.Errorf("the mapping does the resizing, and no Vulkan device is asked for:\n%s", got)
	}
	if s.hdrLeft.Load() {
		t.Error("a mapped picture isn't left")
	}
	hlg := file()
	hlg.ToneMap = "hlg"
	if got := strings.Join(s.liveArgs(hlg, 2, false), " "); !strings.Contains(got, "arib-std-b67") || !strings.Contains(got, cpuMap) {
		t.Errorf("HLG is mapped from its own curve:\n%s", got)
	}

	// A small machine with no chip: left as it is (and said so), sized as any small machine's run: 4K at
	// 720 lines (smallSoftwareHeight), as 1080 lines came at 0.9x real time on two processors.
	small := liveTestManager(t)
	small.smallMachine = func() bool { return true }
	ss := small.newLive(LiveSpec{ID: "small"})
	in4k := file()
	in4k.Height = 2160
	got = strings.Join(ss.liveArgs(in4k, 1, false), " ")
	if strings.Contains(got, "tonemap") || strings.Contains(got, "zscale") || !strings.Contains(got, "scale=-2:'min(ih,720)'") {
		t.Errorf("a small machine's processor leaves 4K HDR as it is, at most 720 lines:\n%s", got)
	}
	if !ss.hdrLeft.Load() {
		t.Error("the stream information says HDR is left as it is")
	}
	// An ordinary programme after it: nothing left any more.
	sdr := file()
	sdr.ToneMap, sdr.PixFmt = "", "yuv420p"
	ss.liveArgs(sdr, 2, false)
	if ss.hdrLeft.Load() {
		t.Error("an ordinary programme isn't counted as HDR left")
	}

	// A copy is never mapped.
	cp := file()
	cp.CopyVideo = true
	if got := strings.Join(s.liveArgs(cp, 3, false), " "); strings.Contains(got, "tonemap") {
		t.Errorf("a copy is sent as it is:\n%s", got)
	}
}

// With a chip that maps HDR (libplacebo, found working), it maps it: on a small machine too.
func TestLiveHDROnTheChip(t *testing.T) {
	defer ffmpeg.PretendWorking(allPaths...)()
	m := gpuManager()
	m.smallMachine = func() bool { return true }
	in := &LiveInput{InputArgs: ffmpeg.FileInput("/m/hdr.mkv"), AudioIndex: 0, Height: 2160, VideoCodec: "hevc", PixFmt: "yuv420p10le", ToneMap: "hdr10"}
	s := m.newLive(LiveSpec{ID: "chip", SegmentSec: 4, MaxHeight: 1080, Quality: ffmpeg.Quality{HW: []string{"h264_nvenc"}}})
	args, hc := s.liveArgsHW(in, 1, false)
	got := strings.Join(args, " ")
	if !hc.placebo || !strings.Contains(got, strings.Join(ffmpeg.VulkanDevice, " ")) || !strings.Contains(got, "libplacebo=") {
		t.Errorf("the chip maps HDR, with its Vulkan device:\n%s", got)
	}
	// Decoded and resized on the chip at 10 bits, brought back, then mapped (as a film's).
	if hc.onGPU && hc.pipe.OnChip() && (!strings.Contains(got, "format=p010le") || !strings.Contains(got, "hwdownload")) {
		t.Errorf("a 10-bit picture is kept at 10 bits on the chip until it is mapped:\n%s", got)
	}
	if strings.Contains(got, "tonemap=tonemap=hable") || s.hdrLeft.Load() {
		t.Errorf("not on the processor too, and not left:\n%s", got)
	}
	if w := hc.work(false); !w.GPUToneMap {
		t.Error("the stream information says the chip maps HDR")
	}
	// A failure there steps the channel down: the processor of a small machine then leaves it.
	s.hwFailed(hc, true, "Error while filtering")
	args, hc = s.liveArgsHW(in, 2, false)
	if got := strings.Join(args, " "); hc.placebo || strings.Contains(got, "libplacebo") || strings.Contains(got, "vulkan") || !s.hdrLeft.Load() {
		t.Errorf("after the chip failed it, a small machine leaves HDR as it is:\n%s", got)
	}
}
