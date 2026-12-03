// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package hls

import (
	"bytes"
	"fmt"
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
		// The sound with nothing to see: a picture standing still while it plays (constant frame rate repeats the first
		// one), or no picture at all before the first (each picture at its own time).
		return stillAtStart(t, bin, segs[0]) + soundFirst(t, bin, segs[0])
	}

	plain, fixed := still(false), still(true)
	t.Logf("sound with no moving picture at the start: %.2f s as the tuner gives it, %.2f s from its first keyframe", plain, fixed)
	if fixed > 0.2 {
		t.Errorf("a tuned channel starts with %.2f s of sound and no moving picture (want under 0.2 s)", fixed)
	}
	// The check itself: the same stream without the reader must show the fault, or this test proves nothing.
	if plain < 0.5 {
		t.Errorf("the stream as the tuner gives it had only %.2f s of sound with no moving picture: the test broadcast no longer reproduces #1034", plain)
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

// soundFirst is how long a segment's sound starts before its first picture.
func soundFirst(t *testing.T, bin, seg string) float64 {
	t.Helper()
	probe := filepath.Join(filepath.Dir(bin), "ffprobe"+filepath.Ext(bin))
	if _, err := os.Stat(probe); err != nil {
		var err error
		if probe, err = exec.LookPath("ffprobe"); err != nil {
			t.Skip("no ffprobe here")
		}
	}
	first := func(stream string) float64 {
		out, err := exec.Command(probe, "-v", "error", "-select_streams", stream, "-show_entries", "packet=pts_time", "-of", "csv=p=0", seg).Output()
		if err != nil {
			t.Fatalf("ffprobe %s: %v", seg, err)
		}
		lo := -1.0
		for _, l := range bytes.Fields(out) {
			if v, err := strconv.ParseFloat(string(bytes.TrimRight(l, ",")), 64); err == nil && (lo < 0 || v < lo) {
				lo = v
			}
		}
		return lo
	}
	return max(0, first("v")-first("a"))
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

// A commercial break as a channel carries one: the same streams, the sound going from 5.1 in the programme to
// stereo in the break and back. FFmpeg builds its sound filter again at each change; the sound must go on in
// step with the picture, never backward in time or bunched up (#1034, "commercials bug out": with first_pts=0
// the segment after the break held 1032 sound frames in 4 s, its times jumping back up to 4.5 s).
func TestTunedCommercialBreakKeepsTheSoundInStep(t *testing.T) {
	bin := os.Getenv("WMS_FFMPEG")
	if bin == "" {
		var err error
		if bin, err = exec.LookPath("ffmpeg"); err != nil {
			t.Skip("no ffmpeg here")
		}
	}
	probe := filepath.Join(filepath.Dir(bin), "ffprobe"+filepath.Ext(bin))
	if _, err := os.Stat(probe); err != nil {
		if probe, err = exec.LookPath("ffprobe"); err != nil {
			t.Skip("no ffprobe here")
		}
	}
	if enc, _ := exec.Command(bin, "-hide_banner", "-encoders").Output(); !bytes.Contains(enc, []byte("libx264")) {
		t.Skip("this ffmpeg has no libx264")
	}
	dir := t.TempDir()
	part := func(name, card string, secs, offset, channels int) []byte {
		p := filepath.Join(dir, name+".ts")
		out, err := exec.Command(bin, "-hide_banner", "-loglevel", "error", "-y",
			"-f", "lavfi", "-i", card+"=size=640x360:rate=30000/1001", "-f", "lavfi", "-i", "sine=f=1000:b=4:r=48000", "-t", strconv.Itoa(secs),
			"-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-g", "30",
			"-c:a", "ac3", "-ac", strconv.Itoa(channels), "-output_ts_offset", strconv.Itoa(offset), "-f", "mpegts", p).CombinedOutput()
		if err != nil {
			t.Fatalf("making %s: %v\n%s", name, err, out)
		}
		b, _ := os.ReadFile(p)
		return b
	}
	broadcast := append(append(part("show", "testsrc2", 10, 0, 6), part("ad", "testsrc", 8, 10, 2)...), part("show2", "testsrc2", 10, 18, 6)...)

	m := liveTestManager(t)
	m.tools = &ffmpeg.Tools{FFmpeg: bin, Encoders: map[string]bool{"libx264": true}}
	s := m.newLive(LiveSpec{ID: "break"})
	if err := os.MkdirAll(s.Dir, 0o755); err != nil {
		t.Fatal(err)
	}
	li := &LiveInput{AudioIndex: 0, Realtime: true, VideoFilter: "bwdif=mode=send_frame:parity=auto:deint=interlaced",
		InputArgs: []string{"-fflags", "+genpts+discardcorrupt", "-analyzeduration", "3M", "-probesize", "5M", "-f", "mpegts", "-i", "pipe:0"}}
	cmd := exec.Command(bin, nostdinOff(s.liveArgs(li, 1, false))...)
	cmd.Stdin = mpegts.KeyframeStart(io.NopCloser(bytes.NewReader(broadcast)))
	if b, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("the live conversion failed: %v\n%s", err, b)
	}
	segs, _ := filepath.Glob(filepath.Join(s.Dir, "r00001-*.ts"))
	sort.Strings(segs)
	if len(segs) < 6 {
		t.Fatalf("%d segments for 28 s, want 7", len(segs))
	}
	times := func(seg, stream string) []float64 {
		out, err := exec.Command(probe, "-v", "error", "-select_streams", stream, "-show_entries", "packet=pts_time", "-of", "csv=p=0", seg).Output()
		if err != nil {
			t.Fatalf("ffprobe %s: %v", seg, err)
		}
		var ts []float64
		for _, l := range bytes.Fields(out) {
			if v, err := strconv.ParseFloat(string(bytes.TrimRight(l, ",")), 64); err == nil {
				ts = append(ts, v)
			}
		}
		return ts
	}
	for _, seg := range segs {
		a, v := times(seg, "a"), times(seg, "v")
		if len(a) == 0 || len(v) == 0 {
			t.Errorf("%s: %d sound and %d picture frames", filepath.Base(seg), len(a), len(v))
			continue
		}
		sort.Float64s(v)
		// AAC at 48 kHz is 46.9 frames a second: a 4 s segment holds about 188.
		if len(a) > 220 {
			t.Errorf("%s: %d sound frames in one segment, bunched up (about 188 wanted)", filepath.Base(seg), len(a))
		}
		back := 0.0
		for i := 1; i < len(a); i++ {
			back = max(back, a[i-1]-a[i])
		}
		if back > 0.05 {
			t.Errorf("%s: the sound goes %.3f s backward in time", filepath.Base(seg), back)
		}
		if d := a[0] - v[0]; d > 0.1 || d < -0.1 {
			t.Errorf("%s: the sound starts %.3f s from the picture", filepath.Base(seg), d)
		}
	}
}

// A commercial break that comes on other streams: the advert has its own PIDs, its own PMT and its own service, as a
// channel stitched together from separate feeds carries one. The live conversion maps the stream's first picture
// and sound, which the advert doesn't use, so FFmpeg dropped the whole break: in a browser the picture stopped for
// 6 to 10 s at every break. Through the tuner's reader (mpegts.Steady) the advert comes on the programme's own
// PIDs, and picture and sound go on through it.
func TestTunedBreakOnOtherStreamsKeepsThePicture(t *testing.T) {
	bin := os.Getenv("WMS_FFMPEG")
	if bin == "" {
		var err error
		if bin, err = exec.LookPath("ffmpeg"); err != nil {
			t.Skip("no ffmpeg here")
		}
	}
	probe := filepath.Join(filepath.Dir(bin), "ffprobe"+filepath.Ext(bin))
	if _, err := os.Stat(probe); err != nil {
		if probe, err = exec.LookPath("ffprobe"); err != nil {
			t.Skip("no ffprobe here")
		}
	}
	if enc, _ := exec.Command(bin, "-hide_banner", "-encoders").Output(); !bytes.Contains(enc, []byte("libx264")) {
		t.Skip("this ffmpeg has no libx264")
	}
	dir := t.TempDir()
	part := func(name, card string, secs, offset int, mux ...string) []byte {
		p := filepath.Join(dir, name+".ts")
		args := []string{"-hide_banner", "-loglevel", "error", "-y",
			"-f", "lavfi", "-i", card + "=size=640x360:rate=30000/1001", "-f", "lavfi", "-i", "sine=f=1000:b=4:r=48000", "-t", strconv.Itoa(secs),
			"-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-g", "30",
			"-c:a", "ac3", "-ac", "2", "-output_ts_offset", strconv.Itoa(offset)}
		args = append(append(args, mux...), "-f", "mpegts", p)
		if out, err := exec.Command(bin, args...).CombinedOutput(); err != nil {
			t.Fatalf("making %s: %v\n%s", name, err, out)
		}
		b, _ := os.ReadFile(p)
		return b
	}
	advert := part("ad", "testsrc", 8, 10, "-mpegts_service_id", "7", "-mpegts_pmt_start_pid", "0x400", "-mpegts_start_pid", "0x300")
	broadcast := append(append(part("show", "testsrc2", 10, 0), advert...), part("show2", "testsrc2", 10, 18)...)

	lost := func(steady bool) float64 {
		m := liveTestManager(t)
		m.tools = &ffmpeg.Tools{FFmpeg: bin, Encoders: map[string]bool{"libx264": true}}
		name := map[bool]string{true: "steady", false: "plain"}[steady]
		s := m.newLive(LiveSpec{ID: "otherpids-" + name})
		if err := os.MkdirAll(s.Dir, 0o755); err != nil {
			t.Fatal(err)
		}
		li := &LiveInput{AudioIndex: 0, Realtime: true, VideoFilter: "bwdif=mode=send_frame:parity=auto:deint=interlaced",
			InputArgs: []string{"-fflags", "+genpts+discardcorrupt", "-analyzeduration", "3M", "-probesize", "5M", "-f", "mpegts", "-i", "pipe:0"}}
		var in io.ReadCloser = io.NopCloser(bytes.NewReader(broadcast))
		if steady {
			in = mpegts.Steady(in)
		}
		cmd := exec.Command(bin, nostdinOff(s.liveArgs(li, 1, false))...)
		cmd.Stdin = mpegts.KeyframeStart(in)
		if b, err := cmd.CombinedOutput(); err != nil {
			t.Fatalf("%s: the live conversion failed: %v\n%s", name, err, b)
		}
		// What came out, against the 28 s that went in: a break the conversion doesn't follow is left out whole, and
		// in a live stream that is as long a wait for the next segment (the picture stops; the browser showed 6-10 s).
		pl, err := os.ReadFile(filepath.Join(s.Dir, "r00001.m3u8"))
		if err != nil {
			t.Fatalf("%s: no playlist: %v", name, err)
		}
		total := 0.0
		for _, m := range regexp.MustCompile(`#EXTINF:([0-9.]+)`).FindAllSubmatch(pl, -1) {
			v, _ := strconv.ParseFloat(string(m[1]), 64)
			total += v
		}
		// And the longest stretch of one picture shown over and over: a lost break between two parts on one clock
		// comes out as the programme's last picture, repeated until the programme comes back.
		segs, _ := filepath.Glob(filepath.Join(s.Dir, "r00001-*.ts"))
		sort.Strings(segs)
		list := filepath.Join(s.Dir, "all.txt")
		var b bytes.Buffer
		for _, seg := range segs {
			fmt.Fprintf(&b, "file '%s'\n", filepath.ToSlash(seg))
		}
		if err := os.WriteFile(list, b.Bytes(), 0o644); err != nil {
			t.Fatal(err)
		}
		out, err := exec.Command(bin, "-hide_banner", "-nostdin", "-f", "concat", "-safe", "0", "-i", list, "-map", "0:v:0",
			"-vf", "freezedetect=n=0.001:d=0.5", "-f", "null", "-").CombinedOutput()
		if err != nil {
			t.Fatalf("%s: measuring: %v\n%s", name, err, out)
		}
		frozen := 0.0
		for _, m := range regexp.MustCompile(`freeze_duration: ([0-9.]+)`).FindAllSubmatch(out, -1) {
			v, _ := strconv.ParseFloat(string(m[1]), 64)
			frozen = max(frozen, v)
		}
		return 28 - total + frozen
	}
	plain, steady := lost(false), lost(true)
	t.Logf("of 28 s, missing or one picture repeated: %.2f s as the tuner gives it, %.2f s through Steady", plain, steady)
	if steady > 1 {
		t.Errorf("a break on other streams isn't shown: %.2f s of 28 missing or standing still (want under 1 s)", steady)
	}
	// The check itself: without Steady the break must be lost, or this test proves nothing.
	if plain < 4 {
		t.Errorf("the stream as the tuner gives it kept its break (%.2f s missing): the test no longer reproduces the stall", plain)
	}
}

// A tuner's stream changes frame rate at its breaks, all in one run. Tuned during a 29.97 advert, the 59.94 programme
// after it must keep all its pictures, each at its own time: at a constant frame rate FFmpeg kept the advert's rate
// and time grid for the whole run, so the programme came out at half its frames, placed up to two frames late (the
// sound 50 to 85 ms ahead of the picture until the run ended).
func TestTunedFrameRateChangeKeepsItsPictures(t *testing.T) {
	bin := os.Getenv("WMS_FFMPEG")
	if bin == "" {
		var err error
		if bin, err = exec.LookPath("ffmpeg"); err != nil {
			t.Skip("no ffmpeg here")
		}
	}
	probe := filepath.Join(filepath.Dir(bin), "ffprobe"+filepath.Ext(bin))
	if _, err := os.Stat(probe); err != nil {
		if probe, err = exec.LookPath("ffprobe"); err != nil {
			t.Skip("no ffprobe here")
		}
	}
	if enc, _ := exec.Command(bin, "-hide_banner", "-encoders").Output(); !bytes.Contains(enc, []byte("libx264")) {
		t.Skip("this ffmpeg has no libx264")
	}
	dir := t.TempDir()
	part := func(name, rate string, secs, offset int, mux ...string) []byte {
		p := filepath.Join(dir, name+".ts")
		args := []string{"-hide_banner", "-loglevel", "error", "-y",
			"-f", "lavfi", "-i", "testsrc2=size=640x360:rate=" + rate, "-f", "lavfi", "-i", "sine=f=1000:b=4:r=48000", "-t", strconv.Itoa(secs),
			"-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-g", "60",
			"-c:a", "ac3", "-ac", "2", "-output_ts_offset", strconv.Itoa(offset)}
		args = append(append(args, mux...), "-f", "mpegts", p)
		if out, err := exec.Command(bin, args...).CombinedOutput(); err != nil {
			t.Fatalf("making %s: %v\n%s", name, err, out)
		}
		b, _ := os.ReadFile(p)
		return b
	}
	advert := part("ad", "30000/1001", 6, 0, "-mpegts_service_id", "7", "-mpegts_pmt_start_pid", "0x400", "-mpegts_start_pid", "0x300")
	broadcast := append(advert, part("show", "60000/1001", 10, 6)...)

	// pictures converts the broadcast through the live conversion (with or without each picture keeping its own time)
	// and counts the pictures that came out of the programme's 10 s.
	pictures := func(ownTime bool) int {
		m := liveTestManager(t)
		m.tools = &ffmpeg.Tools{FFmpeg: bin, Encoders: map[string]bool{"libx264": true}}
		name := map[bool]string{true: "own", false: "grid"}[ownTime]
		s := m.newLive(LiveSpec{ID: "rate-" + name})
		if err := os.MkdirAll(s.Dir, 0o755); err != nil {
			t.Fatal(err)
		}
		li := &LiveInput{AudioIndex: 0, Realtime: true, VideoFilter: "bwdif=mode=send_frame:parity=auto:deint=interlaced",
			InputArgs: []string{"-fflags", "+genpts+discardcorrupt", "-analyzeduration", "3M", "-probesize", "5M", "-f", "mpegts", "-i", "pipe:0"}}
		args := nostdinOff(s.liveArgs(li, 1, false))
		if !ownTime {
			var kept []string
			for i := 0; i < len(args); i++ {
				if args[i] == "-fps_mode:v" || args[i] == "-enc_time_base:v" {
					i++
					continue
				}
				kept = append(kept, args[i])
			}
			args = kept
		}
		cmd := exec.Command(bin, args...)
		cmd.Stdin = mpegts.KeyframeStart(mpegts.Steady(io.NopCloser(bytes.NewReader(broadcast))))
		if b, err := cmd.CombinedOutput(); err != nil {
			t.Fatalf("%s: the live conversion failed: %v\n%s", name, err, b)
		}
		segs, _ := filepath.Glob(filepath.Join(s.Dir, "r00001-*.ts"))
		var ts []float64
		for _, seg := range segs {
			out, err := exec.Command(probe, "-v", "error", "-select_streams", "v", "-show_entries", "packet=pts_time", "-of", "csv=p=0", seg).Output()
			if err != nil {
				t.Fatalf("ffprobe %s: %v", seg, err)
			}
			for _, l := range bytes.Fields(out) {
				if v, err := strconv.ParseFloat(string(bytes.TrimRight(l, ",")), 64); err == nil {
					ts = append(ts, v)
				}
			}
		}
		sort.Float64s(ts)
		if len(ts) == 0 {
			t.Fatalf("%s: no pictures", name)
		}
		// The programme is the last 10 s of what came out.
		n := 0
		for _, v := range ts {
			if v > ts[len(ts)-1]-9.5 {
				n++
			}
		}
		return n
	}
	grid, own := pictures(false), pictures(true)
	t.Logf("pictures in the programme's last 9.5 s (570 at 59.94): %d at the advert's frame rate, %d each at its own time", grid, own)
	if own < 540 {
		t.Errorf("the 59.94 programme after a 29.97 advert came out with %d pictures in 9.5 s (want about 570)", own)
	}
	// The check itself: at a constant frame rate the programme must lose pictures, or this test proves nothing.
	if grid > 400 {
		t.Errorf("at the advert's constant frame rate the programme kept %d pictures: the test no longer reproduces the fault", grid)
	}
}
