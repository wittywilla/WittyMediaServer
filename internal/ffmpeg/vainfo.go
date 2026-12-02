// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package ffmpeg

import (
	"context"
	"os/exec"
	"strings"
	"time"
)

// What the chip's VA-API driver says it decodes. Quick Sync decodes through the same driver on
// Linux, so this holds for both. Which pictures a chip decodes depends on its generation: AV1 from
// Intel's 11th (Tiger Lake), HEVC at 10 bits from the 7th (Kaby Lake), VP9 at 10 bits likewise, and
// an older chip has none of them. The pipelines' test decodes only a little H.264, so a film in AV1
// on an older chip was sent to the chip's decoder, failed its first job, and only then decoded on
// the processor. vainfo (in the Docker image) lists the driver's profiles; without it, or where it
// says nothing, nothing changes.

// VAInfo is what vainfo said about a render node.
type VAInfo struct {
	Device string          `json:"device"`
	Driver string          `json:"driver,omitempty"` // "Intel iHD driver for Intel(R) Gen Graphics - 24.1.0 ()"
	Decode map[string]bool `json:"decode,omitempty"` // VA profiles with a decoding entry point (VAEntrypointVLD)
	Encode map[string]bool `json:"encode,omitempty"` // VA profiles with an encoding entry point (EncSlice or EncSliceLP)
	// LowPowerOnly: H.264 is encoded only in the low-power mode (no EncSlice), which keeps to a
	// bitrate only with the HuC firmware.
	LowPowerOnly bool   `json:"lowPowerOnly,omitempty"`
	Error        string `json:"error,omitempty"`
}

// vaProfiles are the VA profiles that decode each codec, at 8 and at 10 bits.
var vaProfiles = map[string][2][]string{
	"h264":       {{"VAProfileH264Main", "VAProfileH264High", "VAProfileH264ConstrainedBaseline"}, nil},
	"hevc":       {{"VAProfileHEVCMain"}, {"VAProfileHEVCMain10"}},
	"vp9":        {{"VAProfileVP9Profile0"}, {"VAProfileVP9Profile2"}},
	"av1":        {{"VAProfileAV1Profile0"}, {"VAProfileAV1Profile0"}},
	"mpeg2video": {{"VAProfileMPEG2Main", "VAProfileMPEG2Simple"}, nil},
	"vc1":        {{"VAProfileVC1Advanced", "VAProfileVC1Main", "VAProfileVC1Simple"}, nil},
}

// parseVAInfo reads vainfo's output.
func parseVAInfo(device, out string) VAInfo {
	v := VAInfo{Device: device}
	slice, lp := false, false
	for _, line := range strings.Split(out, "\n") {
		line = strings.TrimSpace(line)
		if _, d, ok := strings.Cut(line, "Driver version:"); ok {
			v.Driver = strings.TrimSpace(d)
			continue
		}
		prof, entry, ok := strings.Cut(line, ":")
		prof, entry = strings.TrimSpace(prof), strings.TrimSpace(entry)
		if !ok || !strings.HasPrefix(prof, "VAProfile") || !strings.HasPrefix(entry, "VAEntrypoint") {
			continue
		}
		switch entry {
		case "VAEntrypointVLD":
			if v.Decode == nil {
				v.Decode = map[string]bool{}
			}
			v.Decode[prof] = true
		case "VAEntrypointEncSlice", "VAEntrypointEncSliceLP":
			if v.Encode == nil {
				v.Encode = map[string]bool{}
			}
			v.Encode[prof] = true
			if strings.HasPrefix(prof, "VAProfileH264") {
				if entry == "VAEntrypointEncSlice" {
					slice = true
				} else {
					lp = true
				}
			}
		}
	}
	v.LowPowerOnly = lp && !slice
	return v
}

// decodes says whether the driver decodes this codec at this depth: known is false when vainfo
// wasn't there or listed nothing, and then the chip is tried as before.
func (v VAInfo) decodes(codec string, tenBit bool) (ok, known bool) {
	if len(v.Decode) == 0 {
		return false, false
	}
	byDepth, listed := vaProfiles[codec]
	if !listed {
		return false, true
	}
	profiles := byDepth[0]
	if tenBit {
		profiles = byDepth[1]
	}
	for _, p := range profiles {
		if v.Decode[p] {
			return true, true
		}
	}
	return false, true
}

// readVAInfo runs vainfo on a render node, "" Error and no profiles when there's no vainfo.
func readVAInfo(ctx context.Context, device string) VAInfo {
	path, err := exec.LookPath("vainfo")
	if err != nil || device == "" {
		return VAInfo{Device: device}
	}
	cctx, cancel := context.WithTimeout(ctx, 15*time.Second)
	defer cancel()
	cmd := Command(cctx, path, "--display", "drm", "--device", device)
	out, err := cmd.CombinedOutput()
	v := parseVAInfo(device, string(out))
	if err != nil && len(v.Decode) == 0 {
		v.Error = lastLines(string(out), 300)
	}
	return v
}

// VAInfoFound is what vainfo said when the hardware was tested, if it was run.
func VAInfoFound() (VAInfo, bool) {
	hw.mu.Lock()
	defer hw.mu.Unlock()
	return hw.vainfo, hw.vainfo.Device != ""
}

func vaDecodes(codec string, tenBit bool) (ok, known bool) {
	hw.mu.Lock()
	v := hw.vainfo
	hw.mu.Unlock()
	return v.decodes(codec, tenBit)
}
