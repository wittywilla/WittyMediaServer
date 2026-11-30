// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"os"
	"os/exec"
	"path/filepath"
	"testing"

	"github.com/wittywilla/wittymediaserver/internal/channels"
	"github.com/wittywilla/wittymediaserver/internal/ffmpeg"
	"github.com/wittywilla/wittymediaserver/internal/library"
)

// A copy cut off part way (an interrupted download) still gives its whole length in its header, so a
// channel schedules all of it. Joined past where the picture really ends, a run made one broken
// segment, sound with no samples, and players failed on it before the card came (the owner's library
// has such a file: 611 s by its header, 226 s of picture). Such a join is now refused, and the channel
// goes straight to its card; a join before the end still plays.
func TestLiveRefusesAJoinPastACutShortFile(t *testing.T) {
	tools, err := ffmpeg.Locate(os.Getenv("WMS_FFMPEG"), os.Getenv("WMS_FFPROBE"))
	if err != nil || tools.FFmpeg == "" || tools.FFprobe == "" {
		t.Skip("no FFmpeg here: set WMS_FFMPEG")
	}
	ts := formatServer(t, tools)
	dir := t.TempDir()
	lib := ts.library(t, "movies", dir)
	whole := filepath.Join(dir, "whole.mkv")
	out, err := exec.Command(tools.FFmpeg, "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=25",
		"-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000", "-t", "30", "-c:v", "libx264", "-preset", "ultrafast", "-g", "25",
		"-c:a", "aac", "-shortest", whole).CombinedOutput()
	if err != nil {
		t.Skipf("can't make a sample: %v %s", err, out)
	}
	data, err := os.ReadFile(whole)
	if err != nil {
		t.Fatal(err)
	}
	cut := filepath.Join(dir, "cut.mkv")
	if err := os.WriteFile(cut, data[:len(data)*4/10], 0o644); err != nil { // about the first 12 s
		t.Fatal(err)
	}
	ctx := context.Background()
	if end, known := ts.Tools.LastPacket(ctx, cut, 0); !known || end < 8 || end > 16 {
		t.Fatalf("the cut copy's picture ends at %.1f s (known %v), want about 12", end, known)
	}
	it := ts.item(t, &library.Item{LibraryID: lib, Kind: "movie", Path: cut, Title: "cut", RuntimeSec: 30})
	if _, err := ts.itemLiveInput(ctx, &channels.Programme{ItemID: it.ID}, 20, 10, ffmpeg.Quality{}, 0, true); err == nil {
		t.Error("a join 20 s into a copy whose picture ends at about 12 s was played")
	}
	if _, err := ts.itemLiveInput(ctx, &channels.Programme{ItemID: it.ID}, 4, 26, ffmpeg.Quality{}, 0, true); err != nil {
		t.Errorf("a join before the end: %v", err)
	}
	ok := ts.item(t, &library.Item{LibraryID: lib, Kind: "movie", Path: whole, Title: "whole", RuntimeSec: 30})
	if _, err := ts.itemLiveInput(ctx, &channels.Programme{ItemID: ok.ID}, 20, 10, ffmpeg.Quality{}, 0, true); err != nil {
		t.Errorf("a whole file joined 20 s in: %v", err)
	}
}

// The scan reads where a file's picture really ends: a copy cut off part way gets its real length
// (what channels schedule and players show) and is listed in Library health as a file that ends
// early; a whole file is left as it is and not listed.
func TestScanKeepsTheRealLengthOfACutShortFile(t *testing.T) {
	tools, err := ffmpeg.Locate(os.Getenv("WMS_FFMPEG"), os.Getenv("WMS_FFPROBE"))
	if err != nil || tools.FFmpeg == "" || tools.FFprobe == "" {
		t.Skip("no FFmpeg here: set WMS_FFMPEG")
	}
	ts := formatServer(t, tools)
	dir := t.TempDir()
	for _, name := range []string{"Whole (2020)", "Cut (2020)"} {
		if err := os.MkdirAll(filepath.Join(dir, name), 0o755); err != nil {
			t.Fatal(err)
		}
	}
	whole := filepath.Join(dir, "Whole (2020)", "Whole (2020).mkv")
	out, err := exec.Command(tools.FFmpeg, "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=25",
		"-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000", "-t", "60", "-c:v", "libx264", "-preset", "ultrafast", "-g", "25",
		"-c:a", "aac", "-shortest", whole).CombinedOutput()
	if err != nil {
		t.Skipf("can't make a sample: %v %s", err, out)
	}
	data, err := os.ReadFile(whole)
	if err != nil {
		t.Fatal(err)
	}
	cut := filepath.Join(dir, "Cut (2020)", "Cut (2020).mkv")
	if err := os.WriteFile(cut, data[:len(data)/3], 0o644); err != nil { // about the first 20 s
		t.Fatal(err)
	}
	lib := ts.library(t, "videos", dir)
	scanAndWait(t, ts.Server, lib)
	ctx := context.Background()
	lengths := map[string]float64{}
	for _, p := range []string{whole, cut} {
		var sec float64
		if err := ts.DB.QueryRowContext(ctx, `SELECT runtime_sec FROM items WHERE path = ?`, p).Scan(&sec); err != nil {
			t.Fatalf("%s wasn't scanned: %v", p, err)
		}
		lengths[p] = sec
	}
	if l := lengths[cut]; l < 12 || l > 28 {
		t.Errorf("the cut copy's length is %.1f s, want its real length, about 20", l)
	}
	if l := lengths[whole]; l < 59 || l > 61 {
		t.Errorf("the whole file's length is %.1f s", l)
	}
	if _, ok := ts.Store.FileEndsEarly(ctx, cut); !ok {
		t.Error("the cut copy isn't listed as ending early")
	}
	if _, ok := ts.Store.FileEndsEarly(ctx, whole); ok {
		t.Error("the whole file is listed as ending early")
	}
	rep, err := ts.Scanner.Health(ctx, library.HealthOptions{Only: library.HealthEndsEarly})
	if err != nil {
		t.Fatal(err)
	}
	if len(rep.Sections) != 1 || rep.Sections[0].Count != 1 || rep.Sections[0].Rows[0].Path != cut {
		t.Errorf("Library health: %+v", rep.Sections)
	}
}
