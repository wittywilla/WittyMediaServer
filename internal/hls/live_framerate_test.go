// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package hls

import (
	"bytes"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strconv"
	"testing"

	"github.com/wittywilla/wittymediaserver/internal/ffmpeg"
)

// A live stream that changes frame rate at its breaks, all in one run. Joined during a 29.97 advert, the 59.94 programme
// after it must keep all its pictures, each at its own time: at a constant frame rate FFmpeg kept the advert's rate
// and time grid for the whole run, so the programme came out at half its frames, placed up to two frames late (the
// sound 50 to 85 ms ahead of the picture until the run ended).
func TestLiveFrameRateChangeKeepsItsPictures(t *testing.T) {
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
	part := func(name, rate string, secs, offset int) []byte {
		p := filepath.Join(dir, name+".ts")
		args := []string{"-hide_banner", "-loglevel", "error", "-y",
			"-f", "lavfi", "-i", "testsrc2=size=640x360:rate=" + rate, "-f", "lavfi", "-i", "sine=f=1000:b=4:r=48000", "-t", strconv.Itoa(secs),
			"-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-g", "60",
			"-c:a", "ac3", "-ac", "2", "-output_ts_offset", strconv.Itoa(offset)}
		args = append(args, "-f", "mpegts", p)
		if out, err := exec.Command(bin, args...).CombinedOutput(); err != nil {
			t.Fatalf("making %s: %v\n%s", name, err, out)
		}
		b, _ := os.ReadFile(p)
		return b
	}
	advert := part("ad", "30000/1001", 6, 0)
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
		cmd.Stdin = bytes.NewReader(broadcast)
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
