// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//go:build linux || freebsd

package ffmpeg

import (
	"context"
	"log/slog"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// Plain files stand in for device nodes: opening one is refused the same way.
func TestFindGPUsIn(t *testing.T) {
	if os.Getuid() == 0 {
		t.Skip("root opens anything")
	}
	dev, sys := t.TempDir(), t.TempDir()
	if err := os.MkdirAll(filepath.Join(dev, "dri"), 0o755); err != nil {
		t.Fatal(err)
	}
	for name, mode := range map[string]os.FileMode{"renderD128": 0o000, "renderD129": 0o660} {
		if err := os.WriteFile(filepath.Join(dev, "dri", name), nil, 0o600); err != nil {
			t.Fatal(err)
		}
		if err := os.Chmod(filepath.Join(dev, "dri", name), mode); err != nil {
			t.Fatal(err)
		}
	}
	card := filepath.Join(sys, "class", "drm", "renderD129", "device")
	if err := os.MkdirAll(card, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(card, "vendor"), []byte("0x8086\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink("../../../bus/pci/drivers/i915", filepath.Join(card, "driver")); err != nil {
		t.Fatal(err)
	}

	got := findGPUsIn(dev, sys)
	if len(got) != 2 {
		t.Fatalf("found %+v", got)
	}
	locked, open := got[0], got[1]
	if locked.Path != "/dev/dri/renderD128" || locked.Usable || locked.Problem == "" || locked.Mode != "0000" || locked.Group != os.Getgid() {
		t.Errorf("a node it can't open: %+v", locked)
	}
	if !strings.Contains(locked.Problem, "nobody but root") {
		t.Errorf("mode 0000 says who may open it: %q", locked.Problem)
	}
	if open.Path != "/dev/dri/renderD129" || !open.Usable || open.Vendor != "intel" || open.Driver != "i915" {
		t.Errorf("an Intel node it can open: %+v", open)
	}
	if d, ok := pickRender(got, "intel"); !ok || d.Path != "/dev/dri/renderD129" {
		t.Errorf("picked %+v", d)
	}
}

// testCap runs the encoder with the options a stream with a bitrate limit gets, and marks it when
// that fails though the constant-quality test passed (a stand-in FFmpeg that refuses -maxrate).
func TestCapTestFindsEncoderThatCantCap(t *testing.T) {
	dir := t.TempDir()
	fake := filepath.Join(dir, "ffmpeg")
	script := "#!/bin/sh\nfor a in \"$@\"; do [ \"$a\" = -maxrate ] && { echo 'Driver does not support VBR RC mode (supported modes: CQP).' >&2; exit 1; }; done\nexit 0\n"
	if err := os.WriteFile(fake, []byte(script), 0o755); err != nil {
		t.Fatal(err)
	}
	tools := &Tools{FFmpeg: fake, Encoders: map[string]bool{"h264_vaapi": true, "h264_amf": true}}
	log := slog.New(slog.DiscardHandler)
	st := &HWStatus{HWEncoder: HWEncoder{Name: "h264_vaapi", Vendor: "vaapi"}, Compiled: true}
	tools.testEncoder(context.Background(), log, st, false)
	if !st.Working {
		t.Fatalf("constant quality should pass: %+v", st)
	}
	tools.testCap(context.Background(), log, st)
	if !st.NoCap || st.CapReason == "" || !strings.Contains(st.Error, "VBR") {
		t.Errorf("the limit's failure should be noted: %+v", st)
	}
	// Only Intel's and VA-API's encoders are tried again.
	amf := &HWStatus{HWEncoder: HWEncoder{Name: "h264_amf", Vendor: "amd"}, Compiled: true, Working: true}
	tools.testCap(context.Background(), log, amf)
	if amf.NoCap {
		t.Error("AMF isn't tested with a limit")
	}
}
