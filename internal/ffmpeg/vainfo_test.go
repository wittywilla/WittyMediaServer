// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package ffmpeg

import "testing"

// vainfo on an older Intel chip (9th generation): H.264, HEVC at 8 bits, VP9 at 8 bits, no AV1.
const vainfoGen9 = `libva info: VA-API version 1.22.0
libva info: Trying to open /usr/lib/x86_64-linux-gnu/dri/iHD_drv_video.so
libva info: va_openDriver() returns 0
vainfo: VA-API version: 1.22 (libva 2.22.0)
vainfo: Driver version: Intel iHD driver for Intel(R) Gen Graphics - 25.2.3 ()
vainfo: Supported profile and entrypoints
      VAProfileNone                   :	VAEntrypointVideoProc
      VAProfileMPEG2Simple            :	VAEntrypointVLD
      VAProfileMPEG2Main              :	VAEntrypointVLD
      VAProfileH264Main               :	VAEntrypointVLD
      VAProfileH264Main               :	VAEntrypointEncSlice
      VAProfileH264Main               :	VAEntrypointEncSliceLP
      VAProfileH264High               :	VAEntrypointVLD
      VAProfileH264High               :	VAEntrypointEncSlice
      VAProfileHEVCMain               :	VAEntrypointVLD
      VAProfileHEVCMain               :	VAEntrypointEncSlice
      VAProfileVP9Profile0            :	VAEntrypointVLD
`

// vainfo on a chip that encodes only in low-power mode, with AV1 and 10-bit decoding.
const vainfoLowPower = `vainfo: Driver version: Intel iHD driver for Intel(R) Gen Graphics - 24.1.0 ()
      VAProfileH264Main               :	VAEntrypointVLD
      VAProfileH264Main               :	VAEntrypointEncSliceLP
      VAProfileH264High               :	VAEntrypointVLD
      VAProfileH264High               :	VAEntrypointEncSliceLP
      VAProfileHEVCMain               :	VAEntrypointVLD
      VAProfileHEVCMain10             :	VAEntrypointVLD
      VAProfileVP9Profile0            :	VAEntrypointVLD
      VAProfileVP9Profile2            :	VAEntrypointVLD
      VAProfileAV1Profile0            :	VAEntrypointVLD
`

func TestParseVAInfo(t *testing.T) {
	old := parseVAInfo("/dev/dri/renderD128", vainfoGen9)
	if old.Driver != "Intel iHD driver for Intel(R) Gen Graphics - 25.2.3 ()" || old.LowPowerOnly {
		t.Errorf("gen9: %+v", old)
	}
	lp := parseVAInfo("/dev/dri/renderD128", vainfoLowPower)
	if !lp.LowPowerOnly {
		t.Error("H.264 only through EncSliceLP should be low-power only")
	}
	for _, c := range []struct {
		v              VAInfo
		codec          string
		tenBit, ok, kn bool
	}{
		{old, "h264", false, true, true},
		{old, "hevc", false, true, true},
		{old, "hevc", true, false, true},
		{old, "av1", false, false, true},
		{old, "vp9", true, false, true},
		{old, "mpeg2video", false, true, true},
		{old, "vc1", false, false, true},
		{lp, "av1", true, true, true},
		{lp, "hevc", true, true, true},
		{lp, "vp9", true, true, true},
		{lp, "h264", true, false, true}, // 10-bit H.264: no chip decodes it
		{VAInfo{}, "av1", false, false, false},
	} {
		if ok, known := c.v.decodes(c.codec, c.tenBit); ok != c.ok || known != c.kn {
			t.Errorf("%s 10-bit=%v on %q: got %v/%v, want %v/%v", c.codec, c.tenBit, c.v.Driver, ok, known, c.ok, c.kn)
		}
	}
}

// The pipelines take only what the driver said it decodes, and everything as before when it said nothing.
func TestGPUPipeFollowsVAInfo(t *testing.T) {
	hw.mu.Lock()
	saved := hw.vainfo
	hw.vainfo = parseVAInfo("/dev/dri/renderD128", vainfoGen9)
	hw.mu.Unlock()
	defer func() { hw.mu.Lock(); hw.vainfo = saved; hw.mu.Unlock() }()
	for _, enc := range []string{"h264_qsv", "h264_vaapi"} {
		if _, ok := GPUPipeFor(enc, "h264", "yuv420p"); !ok {
			t.Errorf("%s: H.264 decodes on this chip", enc)
		}
		if _, ok := GPUPipeFor(enc, "av1", "yuv420p"); ok {
			t.Errorf("%s: AV1 doesn't decode on a 9th-generation chip", enc)
		}
		if _, ok := GPUPipeFor(enc, "hevc", "yuv420p10le"); ok {
			t.Errorf("%s: 10-bit HEVC doesn't decode here", enc)
		}
	}
	if _, ok := GPUPipeFor("h264_nvenc", "av1", "yuv420p"); !ok {
		t.Error("NVIDIA's pipeline doesn't follow VA-API's driver")
	}
	hw.mu.Lock()
	hw.vainfo = VAInfo{}
	hw.mu.Unlock()
	if _, ok := GPUPipeFor("h264_vaapi", "av1", "yuv420p"); !ok {
		t.Error("without vainfo the chip is tried as before")
	}
}
