// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package hls

import (
	"bytes"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"sort"
	"strconv"
	"testing"

	"github.com/wittywilla/wittymediaserver/internal/ffmpeg"
	"github.com/wittywilla/wittymediaserver/internal/tuner/mpegts"
)

// A tuner joins a broadcast part way through a group of pictures, so its sound starts before the first
// picture anything can decode. Through the live conversion's own arguments, the picture at the start must
// not stand still while the sound plays (#1034): the owner saw a frozen frame with the sound going at every
// tune-in. The broadcast is cut 1.2 s before a keyframe; without KeyframeStart the converted stream starts
// with about that long of one repeated picture, with it at most a few frames. This is the regression check;
// the browser suite (scripts/test/liveav) measures what a viewer sees.
func TestTuneInStartsWithAMovingPicture(t *testing.T) {
	bin := os.Getenv("WMS_FFMPEG")
	if bin == "" {
		var err error
		if bin, err = exec.LookPath("ffmpeg"); err != nil {
			t.Skip("no ffmpeg here")
		}
	}
	if enc, _ := exec.Command(bin, "-hide_banner", "-encoders").Output(); !bytes.Contains(enc, []byte("libx264")) {
		t.Skip("this ffmpeg has no libx264")
	}
	dir := t.TempDir()
	// A broadcast: 1080i-like interlaced H.264 at 25 frames, a keyframe every 2 s, MP2 sound, in MPEG-TS. A
	// moving test card, so a repeated picture is one FFmpeg made, never one in the source.
	src := filepath.Join(dir, "broadcast.ts")
	out, err := exec.Command(bin, "-hide_banner", "-loglevel", "error", "-y",
		"-f", "lavfi", "-i", "testsrc2=size=640x360:rate=25", "-f", "lavfi", "-i", "sine=f=1000:b=4:r=48000", "-t", "12",
		"-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-g", "50", "-keyint_min", "50", "-sc_threshold", "0",
		"-c:a", "mp2", "-b:a", "192k", "-f", "mpegts", src).CombinedOutput()
	if err != nil {
		t.Fatalf("making the broadcast: %v\n%s", err, out)
	}
	data, err := os.ReadFile(src)
	if err != nil {
		t.Fatal(err)
	}
	// Joined at 4.8 s: the next keyframe is at 6.0 s, the sound runs from 4.8 s.
	cut := joinAt(t, data, 4.8)

	still := func(withReader bool) float64 {
		var in io.ReadCloser = io.NopCloser(bytes.NewReader(data[cut:]))
		if withReader {
			in = mpegts.KeyframeStart(in)
		}
		m := liveTestManager(t)
		m.tools = &ffmpeg.Tools{FFmpeg: bin, Encoders: map[string]bool{"libx264": true}}
		name := "plain"
		if withReader {
			name = "keyframe"
		}
		s := m.newLive(LiveSpec{ID: "tunein-" + name})
		if err := os.MkdirAll(s.Dir, 0o755); err != nil {
			t.Fatal(err)
		}
		li := &LiveInput{AudioIndex: 0, Realtime: true, VideoFilter: "bwdif=mode=send_frame:parity=auto:deint=interlaced",
			InputArgs: []string{"-fflags", "+genpts+discardcorrupt", "-analyzeduration", "3M", "-probesize", "5M", "-f", "mpegts", "-i", "pipe:0"}}
		args := nostdinOff(s.liveArgs(li, 1, false))
		cmd := exec.Command(bin, args...)
		cmd.Stdin = in
		if b, err := cmd.CombinedOutput(); err != nil {
			t.Fatalf("%s: the live conversion failed: %v\n%s", name, err, b)
		}
		segs, _ := filepath.Glob(filepath.Join(s.Dir, "r00001-*.ts"))
		if len(segs) == 0 {
			t.Fatalf("%s: no segments", name)
		}
		sort.Strings(segs)
		return stillAtStart(t, bin, segs[0])
	}

	plain, fixed := still(false), still(true)
	t.Logf("picture standing still at the start: %.2f s as the tuner gives it, %.2f s from its first keyframe", plain, fixed)
	if fixed > 0.2 {
		t.Errorf("a tuned channel starts with its picture standing still for %.2f s while the sound plays (want under 0.2 s)", fixed)
	}
	// The check itself: the same stream without the reader must show the fault, or this test proves nothing.
	if plain < 0.5 {
		t.Errorf("the stream as the tuner gives it stood still only %.2f s: the test broadcast no longer reproduces #1034", plain)
	}
}

// joinAt finds the packet where the video's PTS first reaches sec (as a tuner would start there), on a packet boundary.
func joinAt(t *testing.T, data []byte, sec float64) int {
	t.Helper()
	var first int64 = -1
	for off := 0; off+mpegts.PacketSize <= len(data); off += mpegts.PacketSize {
		h, ok := mpegts.ParsePacket(data[off : off+mpegts.PacketSize])
		if !ok || !h.Start || len(h.Payload) < 14 || h.Payload[3] != 0xe0 {
			continue
		}
		b := h.Payload[9:14]
		pts := int64(b[0]>>1&7)<<30 | int64(b[1])<<22 | int64(b[2]>>1)<<15 | int64(b[3])<<7 | int64(b[4]>>1)
		if first < 0 {
			first = pts
		}
		if float64(pts-first)/90000 >= sec {
			return off
		}
	}
	t.Fatal("the broadcast is shorter than the join point")
	return 0
}

var freezeRe = regexp.MustCompile(`freeze_(start|duration): ([0-9.]+)`)

// stillAtStart is how long the first segment's picture stands still from its very start (freezedetect).
func stillAtStart(t *testing.T, bin, seg string) float64 {
	t.Helper()
	out, err := exec.Command(bin, "-hide_banner", "-nostdin", "-i", seg, "-map", "0:v:0",
		"-vf", "setpts=PTS-STARTPTS,freezedetect=n=0.0005:d=0.12", "-f", "null", "-").CombinedOutput()
	if err != nil {
		t.Fatalf("measuring %s: %v\n%s", seg, err, out)
	}
	m := freezeRe.FindAllStringSubmatch(string(out), -1)
	for i := 0; i+1 < len(m); i++ {
		if m[i][1] == "start" && m[i+1][1] == "duration" {
			start, _ := strconv.ParseFloat(m[i][2], 64)
			if start < 0.1 {
				d, _ := strconv.ParseFloat(m[i+1][2], 64)
				return d
			}
			return 0
		}
	}
	// A freeze still going at the end has a start and no duration.
	if len(m) == 1 && m[0][1] == "start" {
		if start, _ := strconv.ParseFloat(m[0][2], 64); start < 0.1 {
			return 99
		}
	}
	return 0
}
