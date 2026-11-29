// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/auth"
	"github.com/wittywilla/wittymediaserver/internal/channels"
	"github.com/wittywilla/wittymediaserver/internal/ffmpeg"
	"github.com/wittywilla/wittymediaserver/internal/hls"
)

// The codec matrix (scripts/codec-matrix): the kinds of file a real library holds, as small samples
// FFmpeg makes, each scanned as a library would be, played in normal playback by a browser that takes
// only H.264 and AAC (so everything else is converted, as on Firefox), and played on a live channel: as
// a programme from its start, joined part way, and as a commercial between runs of a host programme.
// Every live segment must decode, picture and sound, as H.264 with stereo AAC at 48 kHz, whatever
// went in: that is what keeps a channel playing across its joins. The kinds come from a scan of the
// owner's library (91 combinations of container, codec, profile, bit depth, HDR, GOP, frame rate,
// interlacing, audio and odd streams), plus formats a library may hold that it didn't.
//
//	WMS_FFMPEG=… go test ./internal/server -run CodecMatrix -v      (WMS_MATRIX=h264 for some)
func TestCodecMatrix(t *testing.T) {
	if testing.Short() {
		t.Skip("makes real samples and plays them in real time")
	}
	t.Parallel() // minutes of real time, beside the package's other tests
	tools, err := ffmpeg.Locate(os.Getenv("WMS_FFMPEG"), os.Getenv("WMS_FFPROBE"))
	if err != nil || tools.FFmpeg == "" || tools.FFprobe == "" {
		t.Skip("no FFmpeg here: set WMS_FFMPEG")
	}
	if !tools.Encoders["libx264"] {
		t.Skip("this FFmpeg has no libx264")
	}
	ts := formatServer(t, tools)
	_, tok := ts.user(t, "matrix", auth.KindAdult, true, "")
	dir := t.TempDir()
	only := regexp.MustCompile(os.Getenv("WMS_MATRIX"))
	var samples []matrixSample
	for _, s := range matrixSamples() {
		if only.MatchString(s.id) {
			samples = append(samples, s)
		}
	}
	// Made in parallel, a few at once: each is a few seconds of a small picture.
	var mu sync.Mutex
	made := map[string]string{}
	var wg sync.WaitGroup
	sem := make(chan struct{}, 4)
	for _, s := range append(samples, matrixHost()) {
		wg.Add(1)
		go func() {
			defer wg.Done()
			sem <- struct{}{}
			defer func() { <-sem }()
			folder := filepath.Join(dir, s.id)
			if err := os.MkdirAll(folder, 0o755); err != nil {
				t.Error(err)
				return
			}
			p := filepath.Join(folder, s.id+"."+s.ext)
			if why := s.make(tools, p); why != "" {
				t.Logf("%s: skipped, %s", s.id, why)
				return
			}
			mu.Lock()
			made[s.id] = p
			mu.Unlock()
		}()
	}
	wg.Wait()
	if made["host"] == "" {
		t.Fatal("the host programme couldn't be made")
	}
	lib := ts.library(t, "videos", dir)
	scanAndWait(t, ts.Server, lib)
	ctx := context.Background()
	itemOf := func(p string) int64 {
		var id int64
		if err := ts.DB.QueryRowContext(ctx, `SELECT id FROM items WHERE path = ?`, p).Scan(&id); err != nil {
			t.Fatalf("%s wasn't scanned: %v", p, err)
		}
		return id
	}

	results := map[string][]string{}
	note := func(id, what string) {
		mu.Lock()
		results[id] = append(results[id], what)
		mu.Unlock()
	}

	// Normal playback, as a browser with no HEVC, no AC-3 and no 10-bit picture asks for it.
	caps := map[string]any{"containers": []string{"mp4"}, "videoCodecs": []string{"h264"}, "audioCodecs": []string{"aac", "mp3"},
		"hlsVideo": []string{"h264"}, "fmp4Video": []string{"h264"}, "hlsAudio": []string{"aac", "mp3"}, "remux": true, "tenBit": false}
	for _, s := range samples {
		p := made[s.id]
		if p == "" {
			continue
		}
		a, bad := askPlayback(t, ts, tok, itemOf(p), map[string]any{"capabilities": caps, "startSec": 0})
		switch {
		case bad != "":
			note(s.id, "normal: "+bad)
		case a.Protocol == "hls":
			if r := playHLS(t, ts, tok, a, tools, h264AAC); r != sOK {
				note(s.id, "normal ("+a.Decision+"): "+r)
			}
		default:
			if r := fetchSome(t, ts, tok, a.URL); r != sOK {
				note(s.id, "normal ("+a.Decision+"): "+r)
			}
		}
		ts.HLS.StopAll()
	}

	// Live TV: one channel plays the host, then each sample from its start as a commercial would come,
	// then the host again, then the sample joined part way (a tune-in in the middle of a programme).
	type step struct {
		id       string
		in       *hls.LiveInput
		duration float64
	}
	host := itemOf(made["host"])
	var steps []step
	add := func(id string, item int64, off, dur float64) {
		in, err := ts.itemLiveInput(ctx, &channels.Programme{ItemID: item}, off, dur, ffmpeg.Quality{}, 0, true)
		if err != nil {
			// A programme that can't be played gets the channel's card (shiftedFeed); a sample that
			// can't be played at all is a failure of its own.
			if id != "host" && !strings.Contains(id, "cut-short") {
				note(id, fmt.Sprintf("live at %.1f s: %v", off, err))
			}
			in = &hls.LiveInput{InputArgs: hls.SlateInput(), Slate: true, Duration: dur, AudioIndex: -1}
		}
		in.Duration = dur
		steps = append(steps, step{id: id, in: in, duration: dur})
	}
	for _, s := range samples {
		p := made[s.id]
		if p == "" {
			continue
		}
		// Into it from another programme, out of it into itself joined part way, and out of that
		// into the next host: every kind of join a channel makes.
		add("host", host, 2, 1.2)
		add(s.id, itemOf(p), 0, 1.2)
		join := 2.2
		if strings.Contains(s.id, "cut-short") {
			join = 7 // past where its picture ends
		}
		add(s.id, itemOf(p), join, 1.2)
	}
	var next int
	runs := map[int]string{} // run number: what it played
	done := make(chan struct{})
	ls, err := ts.HLS.EnsureLive(hls.LiveSpec{ID: "lib-matrix", SegmentSec: 2, WindowSec: 3600, IdleSec: 3600, Feed: func(fctx context.Context, _ time.Time) (*hls.LiveInput, error) {
		mu.Lock()
		i := next
		next++
		mu.Unlock()
		if i >= len(steps) {
			close(done)
			<-fctx.Done()
			return nil, fctx.Err()
		}
		mu.Lock()
		runs[i+1] = steps[i].id
		mu.Unlock()
		in := *steps[i].in
		return &in, nil
	}})
	if err != nil {
		t.Fatal(err)
	}
	defer ts.HLS.StopAllLive()
	wait := time.Duration(len(steps))*4*time.Second + time.Minute
	select {
	case <-done:
	case <-time.After(wait):
		t.Fatalf("the channel stopped at step %d of %d: %v", next, len(steps), ls.Err())
	}
	if err := ls.Err(); err != nil {
		t.Fatalf("the channel failed: %v", err)
	}
	// Every segment of every run: H.264 and stereo AAC at 48 kHz, decoded from start to end without a complaint.
	files, _ := filepath.Glob(filepath.Join(ls.Dir, "r*-*.ts"))
	sort.Strings(files)
	runOf := regexp.MustCompile(`r(\d{5})-\d+\.ts$`)
	perRun := map[int]int{}
	for _, f := range files {
		m := runOf.FindStringSubmatch(f)
		if m == nil {
			continue
		}
		var run int
		fmt.Sscan(strings.TrimLeft(m[1], "0"), &run)
		perRun[run]++
		id := runs[run]
		if r := checkLiveSegment(tools, f); r != "" {
			note(id, fmt.Sprintf("live run %d (%s): %s", run, filepath.Base(f), r))
		}
	}
	for run, id := range runs {
		if perRun[run] == 0 && id != "" {
			note(id, fmt.Sprintf("live run %d made no segment", run))
		}
	}
	var lines []string
	for _, s := range samples {
		switch {
		case made[s.id] == "":
			lines = append(lines, fmt.Sprintf("| %s | %s | skipped (this FFmpeg can't make it) |", s.id, s.what))
		case len(results[s.id]) == 0:
			lines = append(lines, fmt.Sprintf("| %s | %s | pass |", s.id, s.what))
		default:
			lines = append(lines, fmt.Sprintf("| %s | %s | FAIL: %s |", s.id, s.what, strings.Join(results[s.id], "; ")))
			t.Errorf("%s (%s): %s", s.id, s.what, strings.Join(results[s.id], "; "))
		}
	}
	t.Logf("\n| sample | what | normal playback and live TV |\n|---|---|---|\n%s", strings.Join(lines, "\n"))
}

// h264AAC: a converted stream's segment is H.264 with AAC (or MP3) sound, or a picture alone.
func h264AAC(p *ffmpeg.Probe) string {
	v := p.Video()
	if v == nil || v.CodecName != "h264" {
		return "the picture isn't H.264"
	}
	for _, a := range p.Audio() {
		if a.CodecName != "aac" && a.CodecName != "mp3" {
			return "the sound is " + a.CodecName
		}
	}
	return ""
}

// checkLiveSegment: the house format of a live channel, decoded without a complaint.
func checkLiveSegment(tools *ffmpeg.Tools, f string) string {
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	p, err := tools.ProbeFile(ctx, f)
	if err != nil {
		return "doesn't read: " + err.Error()
	}
	v := p.Video()
	if v == nil || v.CodecName != "h264" {
		return "no H.264 picture"
	}
	if v.PixFmt != "yuv420p" && v.PixFmt != "yuvj420p" {
		return "picture in " + v.PixFmt
	}
	a := p.Audio()
	if len(a) != 1 || a[0].CodecName != "aac" || a[0].Channels != 2 || a[0].SampleRate != "48000" {
		return fmt.Sprintf("sound isn't stereo AAC at 48 kHz: %+v", a)
	}
	out, err := exec.CommandContext(ctx, tools.FFmpeg, "-hide_banner", "-v", "error", "-i", f, "-map", "0:v:0", "-map", "0:a:0", "-f", "null", "-").CombinedOutput()
	if err != nil || len(strings.TrimSpace(string(out))) > 0 {
		return fmt.Sprintf("doesn't decode cleanly: %v %s", err, trimBody(string(out)))
	}
	return ""
}

// matrixSample is one kind of file: made by FFmpeg into p, or a reason it can't be here.
type matrixSample struct {
	id, ext, what string
	make          func(tools *ffmpeg.Tools, p string) string
}

// gen makes a sample from FFmpeg's test picture and tone: size, rate, seconds, then output options.
func gen(size, rate string, secs int, need []string, opts ...string) func(*ffmpeg.Tools, string) string {
	return func(tools *ffmpeg.Tools, p string) string {
		for _, e := range need {
			// The tools list the video encoders the server uses; any other is found out by trying.
			if (e == "libx264" || e == "libx265") && !tools.Encoders[e] {
				return "no " + e
			}
		}
		args := []string{"-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", fmt.Sprintf("testsrc2=size=%s:rate=%s:duration=%d", size, rate, secs),
			"-f", "lavfi", "-i", fmt.Sprintf("sine=frequency=440:sample_rate=48000:duration=%d", secs)}
		args = append(append(args, opts...), "-t", fmt.Sprint(secs), p)
		if out, err := exec.Command(tools.FFmpeg, args...).CombinedOutput(); err != nil {
			return fmt.Sprintf("%v %s", err, trimBody(string(out)))
		}
		return ""
	}
}

func matrixHost() matrixSample {
	return matrixSample{id: "host", ext: "mp4", what: "the host programme", make: gen("640x360", "30", 12, nil,
		"-map", "0:v", "-map", "1:a", "-c:v", "libx264", "-preset", "ultrafast", "-g", "30", "-pix_fmt", "yuv420p", "-c:a", "aac", "-movflags", "+faststart")}
}

func matrixSamples() []matrixSample {
	av := []string{"-map", "0:v", "-map", "1:a"}
	x264 := []string{"-c:v", "libx264", "-preset", "ultrafast"}
	x265 := []string{"-c:v", "libx265", "-preset", "ultrafast", "-x265-params", "log-level=error:keyint=60"}
	j := func(parts ...[]string) []string {
		var out []string
		for _, p := range parts {
			out = append(out, p...)
		}
		return out
	}
	o := func(s ...string) []string { return s }
	h264, h265 := []string{"libx264"}, []string{"libx265"}
	return []matrixSample{
		{"h264-high-mp4-aac", "mp4", "H.264 High in MP4 (B-frames, an edit list), AAC stereo", gen("1280x720", "30", 6, h264, j(av, x264, o("-profile:v", "high", "-bf", "2", "-pix_fmt", "yuv420p", "-c:a", "aac"))...)},
		{"h264-main-mkv-aac", "mkv", "H.264 Main in Matroska, AAC", gen("1280x720", "24000/1001", 6, h264, j(av, x264, o("-profile:v", "main", "-pix_fmt", "yuv420p", "-c:a", "aac"))...)},
		{"h264-opengop-mkv-eac3-51", "mkv", "open-GOP H.264 (Blu-ray style), E-AC-3 5.1", gen("1280x720", "24000/1001", 6, h264, j(av, o("-c:v", "libx264", "-preset", "ultrafast", "-x264-params", "open-gop=1:keyint=48:min-keyint=48:scenecut=0", "-pix_fmt", "yuv420p", "-ac", "6", "-c:a", "eac3"))...)},
		{"h264-longgop-mkv-ac3", "mkv", "H.264 with a GOP longer than 10 s, AC-3 mono", gen("1280x720", "25", 14, h264, j(av, x264, o("-g", "300", "-keyint_min", "300", "-sc_threshold", "0", "-pix_fmt", "yuv420p", "-ac", "1", "-c:a", "ac3"))...)},
		{"h264-sd-anamorphic-mp4-ac3", "mp4", "H.264 SD anamorphic (DVD rip) in MP4, AC-3 5.1, a data stream", gen("720x480", "30000/1001", 6, h264, j(av, x264, o("-vf", "setsar=32/27", "-pix_fmt", "yuv420p", "-ac", "6", "-c:a", "ac3"))...)},
		{"h264-interlaced-ts-mp2", "ts", "interlaced H.264 in MPEG-TS with a broadcast's half-second GOP, MP2 (a recording)", gen("720x480", "30000/1001", 6, h264, j(av, x264, o("-flags", "+ilme+ildct", "-x264-params", "tff=1", "-g", "15", "-pix_fmt", "yuv420p", "-c:a", "mp2"))...)},
		{"h264-vfr-mp4", "mp4", "variable frame rate H.264 (a phone video), AAC", gen("1280x720", "30", 6, h264, j(av, x264, o("-vf", "select='not(mod(n\\,3))'", "-fps_mode", "vfr", "-pix_fmt", "yuv420p", "-c:a", "aac"))...)},
		{"h264-1080p50-mkv-aac", "mkv", "H.264 1080p at 50 frames a second", gen("1920x1080", "50", 4, h264, j(av, x264, o("-pix_fmt", "yuv420p", "-c:a", "aac"))...)},
		{"h264-high10-mkv", "mkv", "H.264 High 10 (10-bit)", gen("1280x720", "24", 4, h264, j(av, x264, o("-pix_fmt", "yuv420p10le", "-c:a", "aac"))...)},
		{"h264-noaudio-mp4", "mp4", "H.264 with no sound", gen("1280x720", "30", 6, h264, j(o("-map", "0:v"), x264, o("-pix_fmt", "yuv420p"))...)},
		{"h264-multiaudio-mkv", "mkv", "two sound tracks (AAC stereo, AC-3 5.1)", gen("1280x720", "25", 6, h264, j(o("-map", "0:v", "-map", "1:a", "-map", "1:a"), x264, o("-pix_fmt", "yuv420p", "-c:a:0", "aac", "-c:a:1", "ac3", "-ac:a:1", "6"))...)},
		{"h264-subfirst-mkv-44k", "mkv", "a subtitle stream before the picture, AAC mono at 44.1 kHz", func(tools *ffmpeg.Tools, p string) string {
			srt := p + ".srt"
			if err := os.WriteFile(srt, []byte("1\n00:00:00,100 --> 00:00:02,000\nHello\n"), 0o644); err != nil {
				return err.Error()
			}
			return gen("640x360", "25", 6, h264, "-i", srt, "-map", "2:s", "-map", "0:v", "-map", "1:a", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-ac", "1", "-ar", "44100", "-c:s", "srt")(tools, p)
		}},
		{"h264-coverart-mkv", "mp4", "a cover picture as a second video stream (attached picture)", func(tools *ffmpeg.Tools, p string) string {
			jpg := p + ".jpg"
			if out, err := exec.Command(tools.FFmpeg, "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=red:size=300x300", "-frames:v", "1", jpg).CombinedOutput(); err != nil {
				return string(out)
			}
			return gen("1280x720", "25", 6, h264, "-i", jpg, "-map", "0:v", "-map", "1:a", "-map", "2:v", "-c:v:0", "libx264", "-preset", "ultrafast", "-pix_fmt:v:0", "yuv420p", "-c:v:1", "mjpeg", "-disposition:v:1", "attached_pic", "-c:a", "aac")(tools, p)
		}},
		{"hevc-main-mp4-hvc1-cra", "mp4", "HEVC Main SD in MP4 (hvc1, CRA keyframes): the commonest commercial", gen("720x480", "30000/1001", 6, h265, j(av, x265, o("-tag:v", "hvc1", "-pix_fmt", "yuv420p", "-c:a", "aac"))...)},
		{"hevc-main-mp4-hev1", "mp4", "HEVC in MP4 tagged hev1", gen("1280x720", "24000/1001", 6, h265, j(av, x265, o("-tag:v", "hev1", "-pix_fmt", "yuv420p", "-c:a", "aac", "-ac", "6"))...)},
		{"hevc-main10-mkv-aac", "mkv", "HEVC Main 10 1080p (the commonest episode), AAC", gen("1920x1080", "24000/1001", 4, h265, j(av, x265, o("-pix_fmt", "yuv420p10le", "-c:a", "aac"))...)},
		{"hevc-main10-mkv-ac3-51-48fps", "mkv", "HEVC Main 10 at 48 frames a second, AC-3 5.1", gen("1280x720", "48", 4, h265, j(av, x265, o("-pix_fmt", "yuv420p10le", "-ac", "6", "-c:a", "ac3"))...)},
		{"hevc-hdr10-mkv-eac3", "mkv", "HEVC Main 10 HDR10 (tone-mapped), E-AC-3", gen("1280x720", "24000/1001", 4, h265, j(av, o("-c:v", "libx265", "-preset", "ultrafast",
			"-x265-params", "log-level=error:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc:hdr10=1:master-display=G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(10000000,1):max-cll=1000,400",
			"-pix_fmt", "yuv420p10le", "-color_primaries", "bt2020", "-color_trc", "smpte2084", "-colorspace", "bt2020nc", "-c:a", "eac3", "-ac", "6"))...)},
		{"hevc-4k-main10-mkv", "mkv", "4K HEVC Main 10 (converted smaller on a small machine)", gen("3840x2160", "24", 4, h265, j(av, x265, o("-pix_fmt", "yuv420p10le", "-c:a", "aac"))...)},
		{"mpeg2-mkv-ac3", "mkv", "MPEG-2 (a DVD's picture), AC-3", gen("720x480", "30000/1001", 6, nil, j(av, o("-c:v", "mpeg2video", "-q:v", "4", "-g", "15", "-c:a", "ac3"))...)},
		{"mpeg4-xvid-avi-mp3", "avi", "MPEG-4 Part 2 (XviD) in AVI, MP3", gen("640x360", "25", 6, []string{"libmp3lame"}, j(av, o("-c:v", "mpeg4", "-vtag", "XVID", "-q:v", "4", "-c:a", "libmp3lame"))...)},
		{"vp8-webm-vorbis", "webm", "VP8 in WebM, Vorbis", gen("640x360", "24000/1001", 6, []string{"libvpx", "libvorbis"}, j(av, o("-c:v", "libvpx", "-b:v", "1M", "-deadline", "realtime", "-c:a", "libvorbis"))...)},
		{"vp9-webm-opus", "webm", "VP9 in WebM, Opus", gen("640x360", "30", 6, []string{"libvpx-vp9", "libopus"}, j(av, o("-c:v", "libvpx-vp9", "-b:v", "1M", "-deadline", "realtime", "-cpu-used", "8", "-c:a", "libopus"))...)},
		{"theora-ogv-vorbis", "ogv", "Theora in Ogg, Vorbis", gen("640x360", "25", 6, []string{"libtheora", "libvorbis"}, j(av, o("-c:v", "libtheora", "-q:v", "6", "-c:a", "libvorbis"))...)},
		{"av1-mkv-opus", "mkv", "AV1, Opus", gen("640x360", "24", 4, []string{"libsvtav1", "libopus"}, j(av, o("-c:v", "libsvtav1", "-preset", "12", "-c:a", "libopus"))...)},
		{"h264-mov-pcm", "mov", "H.264 in QuickTime, PCM sound", gen("1280x720", "30", 6, h264, j(av, x264, o("-pix_fmt", "yuv420p", "-c:a", "pcm_s16le"))...)},
		{"h264-flv-mp3", "flv", "H.264 in FLV, MP3", gen("640x360", "30", 6, []string{"libx264", "libmp3lame"}, j(av, x264, o("-pix_fmt", "yuv420p", "-c:a", "libmp3lame", "-ar", "44100"))...)},
		{"h264-mkv-flac-71", "mkv", "FLAC 7.1", gen("1280x720", "24", 6, h264, j(av, x264, o("-pix_fmt", "yuv420p", "-ac", "8", "-c:a", "flac"))...)},
		{"h264-cut-short-mkv", "mkv", "a copy cut off part way (the header says 30 s, the picture ends near 6)", func(tools *ffmpeg.Tools, p string) string {
			whole := p + ".whole.mkv"
			if why := gen("640x360", "25", 30, h264, "-map", "0:v", "-map", "1:a", "-c:v", "libx264", "-preset", "ultrafast", "-g", "25", "-pix_fmt", "yuv420p", "-c:a", "aac")(tools, whole); why != "" {
				return why
			}
			b, err := os.ReadFile(whole)
			if err != nil {
				return err.Error()
			}
			_ = os.Remove(whole)
			if err := os.WriteFile(p, b[:len(b)/5], 0o644); err != nil {
				return err.Error()
			}
			return ""
		}},
	}
}
