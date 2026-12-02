// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package main

import (
	"bufio"
	"context"
	"fmt"
	"io"
	"log/slog"
	"os"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/config"
	"github.com/wittywilla/wittymediaserver/internal/ffmpeg"
	"github.com/wittywilla/wittymediaserver/internal/hls"
	"github.com/wittywilla/wittymediaserver/internal/sysinfo"
)

// hardwareCheck is `wittymediaserver hardware --test`: after the encoder tests, it plays a film and
// a channel through the server's own stream code, once with each encoder that works here and once
// with the processor, and says how long each took to start and what came out: whether sound and
// picture start together, whether the picture stands still at the start, and how long segments
// are. It writes in the transcode folder, as the server does, so a slow disk shows too. What it
// prints is meant to be pasted whole into an issue.
func hardwareCheck(out io.Writer, cfg *config.Config, tools *ffmpeg.Tools, list []ffmpeg.HWStatus) {
	fmt.Fprintln(out, "\nThis machine:")
	if b, err := os.ReadFile("/proc/version"); err == nil {
		fmt.Fprintln(out, "  kernel:", strings.TrimSpace(string(b)))
	}
	for _, mod := range []string{"i915", "xe"} {
		if v, err := os.ReadFile("/sys/module/" + mod + "/parameters/enable_guc"); err == nil {
			fmt.Fprintf(out, "  %s enable_guc: %s (2 or 3 loads the HuC firmware Intel's low-power encoders need for a bitrate limit; -1 is the kernel's own choice)\n", mod, strings.TrimSpace(string(v)))
		} else if _, err := os.Stat("/sys/module/" + mod); err == nil {
			fmt.Fprintf(out, "  %s driver loaded\n", mod)
		}
	}
	if d := os.Getenv("LIBVA_DRIVER_NAME"); d != "" {
		fmt.Fprintln(out, "  LIBVA_DRIVER_NAME:", d)
	}

	if err := os.MkdirAll(cfg.TranscodeDir, 0o755); err != nil {
		fmt.Fprintln(out, "  the transcode folder can't be made:", err)
		return
	}
	dir, err := os.MkdirTemp(cfg.TranscodeDir, "gpu-check-")
	if err != nil {
		fmt.Fprintln(out, "  no room in the transcode folder:", err)
		return
	}
	defer os.RemoveAll(dir)
	diskCheck(out, cfg.TranscodeDir, dir)

	ctx := context.Background()
	fmt.Fprintln(out, "\nMaking the test clips (the processor, about half a minute on a small machine)...")
	film, live, err := makeCheckClips(ctx, tools, dir)
	if err != nil {
		fmt.Fprintln(out, "  couldn't make them:", err)
		return
	}

	names := []string{}
	for _, h := range list {
		if h.Working {
			names = append(names, h.Name)
		}
	}
	names = append(names, "") // the processor
	quiet := slog.New(slog.DiscardHandler)
	fmt.Fprintln(out, "\nA film (H.264 1080p, 20 s) brought to 720 lines, and a channel (H.264 1080i in MPEG-TS, keyframes 4 s apart)")
	fmt.Fprintln(out, "  joined at a keyframe and 1.5 s after one, as a tuner joins a broadcast.")
	fmt.Fprintln(out, "  'first' is how long the first segment took; 'A/V' is where the picture starts against the sound in it")
	fmt.Fprintln(out, "  (+ = picture later); 'still' is how long the picture stood still in it; 'seg' is its length (4.0 wanted).")
	for _, name := range names {
		label := name
		q := ffmpeg.Quality{Preset: "veryfast", CRF: 21}
		if name == "" {
			label = "processor"
		} else {
			q.HW = []string{name}
		}
		root := filepath.Join(dir, "run-"+strings.ReplaceAll(label, "_", "-"))
		m := hls.NewManager(tools, root, 4, quiet)
		fmt.Fprintf(out, "  %-10s film:                          %s\n", label, filmCheck(ctx, m, tools, film, q, label))
		fmt.Fprintf(out, "  %-10s channel, joined at a keyframe: %s\n", label, liveCheck(ctx, m, tools, live, q, label+"-key", 0))
		fmt.Fprintf(out, "  %-10s channel, joined mid-GOP:       %s\n", label, liveCheck(ctx, m, tools, live, q, label+"-mid", 1.5))
	}
}

// diskCheck writes a segment's worth to the transcode folder a few times, flushed to the disk, as a
// slow or sleeping disk is what makes a stream start with its sound alone.
func diskCheck(out io.Writer, folder, dir string) {
	kind := "unknown"
	if f, err := sysinfo.FSInfo(dir); err == nil {
		kind = strings.TrimSpace(f.Kind + " " + f.Type)
	}
	buf := make([]byte, 4<<20)
	var worst time.Duration
	for i := range 3 {
		p := filepath.Join(dir, "disk-"+strconv.Itoa(i))
		start := time.Now()
		f, err := os.Create(p)
		if err != nil {
			fmt.Fprintln(out, "  transcode folder:", folder, "can't be written:", err)
			return
		}
		_, err = f.Write(buf)
		if err == nil {
			err = f.Sync()
		}
		f.Close()
		if err != nil {
			fmt.Fprintln(out, "  transcode folder:", folder, "can't be written:", err)
			return
		}
		worst = max(worst, time.Since(start))
	}
	fmt.Fprintf(out, "  transcode folder: %s (%s): a 4 MB segment written and flushed in %s at worst\n", folder, kind, worst.Round(time.Millisecond))
}

// makeCheckClips makes the film and the channel's recording the check plays: a moving picture and
// a beep every second, so a picture standing still and sound out of step both show.
func makeCheckClips(ctx context.Context, tools *ffmpeg.Tools, dir string) (film, live string, err error) {
	film, live = filepath.Join(dir, "film.mkv"), filepath.Join(dir, "channel.ts")
	cctx, cancel := context.WithTimeout(ctx, 5*time.Minute)
	defer cancel()
	src := []string{"-hide_banner", "-loglevel", "error", "-nostdin", "-y",
		"-f", "lavfi", "-i", "testsrc2=s=1920x1080:r=25:d=20",
		"-f", "lavfi", "-i", "sine=f=1000:b=4:d=20:r=48000"}
	if _, stderr, err := ffmpeg.Run(cctx, tools.FFmpeg, append(src, "-c:v", "libx264", "-preset", "ultrafast", "-g", "50", "-pix_fmt", "yuv420p",
		"-c:a", "aac", "-b:a", "128k", film)); err != nil {
		return "", "", fmt.Errorf("the film: %w: %s", err, strings.TrimSpace(stderr.String()))
	}
	// A broadcast's: interlaced (fields from 50 a second), a keyframe every 4 s, MPEG audio.
	broadcast := []string{"-hide_banner", "-loglevel", "error", "-nostdin", "-y",
		"-f", "lavfi", "-i", "testsrc2=s=1920x1080:r=50:d=20,tinterlace=mode=interleave_top,setfield=tff",
		"-f", "lavfi", "-i", "sine=f=1000:b=4:d=20:r=48000",
		"-c:v", "libx264", "-preset", "ultrafast", "-flags", "+ildct+ilme", "-x264-params", "tff=1", "-g", "100", "-pix_fmt", "yuv420p",
		"-c:a", "mp2", "-b:a", "192k", "-f", "mpegts", live}
	if _, stderr, err := ffmpeg.Run(cctx, tools.FFmpeg, broadcast); err != nil {
		return "", "", fmt.Errorf("the channel: %w: %s", err, strings.TrimSpace(stderr.String()))
	}
	return film, live, nil
}

func filmCheck(ctx context.Context, m *hls.Manager, tools *ffmpeg.Tools, film string, q ffmpeg.Quality, label string) string {
	id := "v-gpucheck-" + strings.ReplaceAll(label, "_", "-")
	s := m.Ensure(hls.Spec{ID: id, InputArgs: []string{"-i", film}, Duration: 20, SegmentSec: 4, AudioIndex: 0, SubtitleIndex: -1,
		VideoCodec: "h264", PixFmt: "yuv420p", Height: 1080, MaxHeight: 720, Quality: q})
	defer m.Stop(id)
	cctx, cancel := context.WithTimeout(ctx, 2*time.Minute)
	defer cancel()
	start := time.Now()
	seg, err := s.Segment(cctx, 0)
	if err != nil {
		return "failed: " + err.Error()
	}
	first := time.Since(start)
	return fmt.Sprintf("first %5.2fs  %s  %s", first.Seconds(), segmentFacts(ctx, tools, seg), workWords(s.Work()))
}

func liveCheck(ctx context.Context, m *hls.Manager, tools *ffmpeg.Tools, live string, q ffmpeg.Quality, label string, seek float64) string {
	id := "gpucheck-" + strings.ReplaceAll(label, "_", "-")
	feed := func(context.Context, time.Time) (*hls.LiveInput, error) {
		return &hls.LiveInput{InputArgs: []string{"-i", live}, Seek: seek, Height: 1080, VideoCodec: "h264", PixFmt: "yuv420p",
			VideoFilter: "bwdif=mode=send_frame:parity=auto:deint=interlaced", AudioIndex: 0}, nil
	}
	s, err := m.EnsureLive(hls.LiveSpec{ID: id, Feed: feed, SegmentSec: 4, MaxHeight: 720, Quality: q})
	if err != nil {
		return "failed: " + err.Error()
	}
	defer m.StopLive(id)
	cctx, cancel := context.WithTimeout(ctx, 2*time.Minute)
	defer cancel()
	start := time.Now()
	if err := s.WaitReady(cctx); err != nil {
		return "failed: " + err.Error()
	}
	ready := time.Since(start)
	first := ""
	sc := bufio.NewScanner(strings.NewReader(string(s.Playlist(func(f string) string { return f }))))
	for sc.Scan() {
		if l := strings.TrimSpace(sc.Text()); l != "" && !strings.HasPrefix(l, "#") {
			first = l
			break
		}
	}
	seg, ok := s.SegmentPath(first)
	if !ok {
		return fmt.Sprintf("ready %5.2fs  (no segment to look at)  %s", ready.Seconds(), workWords(s.Work()))
	}
	return fmt.Sprintf("ready %5.2fs  %s  %s", ready.Seconds(), segmentFacts(ctx, tools, seg), workWords(s.Work()))
}

func workWords(w hls.Work) string {
	s := "made by " + w.Encoder
	if w.GPUDecode {
		s += ", decoded on the chip"
	}
	return s
}

var freezeRe = regexp.MustCompile(`freeze_duration: ?([0-9.]+)`)

// segmentFacts reads a segment: where its picture starts against its sound, how long its picture
// stands still, and how long it is.
func segmentFacts(ctx context.Context, tools *ffmpeg.Tools, seg string) string {
	cctx, cancel := context.WithTimeout(ctx, time.Minute)
	defer cancel()
	firstPTS := func(sel string) (first, last float64, ok bool) {
		out, _, err := ffmpeg.Run(cctx, tools.FFprobe, []string{"-v", "error", "-select_streams", sel, "-show_entries", "packet=pts_time,duration_time", "-of", "csv=p=0", seg})
		if err != nil {
			return 0, 0, false
		}
		first, last = -1, -1
		for _, l := range strings.Split(strings.TrimSpace(string(out)), "\n") {
			pts, dur, _ := strings.Cut(strings.TrimSpace(l), ",")
			p, err := strconv.ParseFloat(pts, 64)
			if err != nil {
				continue
			}
			d, _ := strconv.ParseFloat(strings.TrimSuffix(dur, ","), 64)
			if first < 0 || p < first {
				first = p
			}
			last = max(last, p+d)
		}
		return first, last, first >= 0
	}
	v0, v1, okV := firstPTS("v:0")
	a0, _, okA := firstPTS("a:0")
	facts := []string{}
	if okV && okA {
		facts = append(facts, fmt.Sprintf("A/V %+.3fs", v0-a0))
	}
	still := 0.0
	if _, stderr, err := ffmpeg.Run(cctx, tools.FFmpeg, []string{"-hide_banner", "-nostdin", "-loglevel", "info", "-i", seg, "-map", "0:v:0",
		"-vf", "freezedetect=n=0.001:d=0.3", "-f", "null", "-"}); err == nil {
		for _, m := range freezeRe.FindAllStringSubmatch(stderr.String(), -1) {
			d, _ := strconv.ParseFloat(m[1], 64)
			still += d
		}
	}
	facts = append(facts, fmt.Sprintf("still %.2fs", still))
	if okV {
		facts = append(facts, fmt.Sprintf("seg %.2fs", v1-v0))
	}
	return strings.Join(facts, "  ")
}
