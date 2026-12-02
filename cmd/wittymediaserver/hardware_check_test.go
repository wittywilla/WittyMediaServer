// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package main

import (
	"fmt"
	"testing"
)

// The still picture is read from FFmpeg's freezedetect lines, which may come more than once.
func TestFreezeLines(t *testing.T) {
	log := "[freezedetect @ 0x1] lavfi.freezedetect.freeze_start: 0.04\n" +
		"[freezedetect @ 0x1] lavfi.freezedetect.freeze_duration: 2.56\n" +
		"[freezedetect @ 0x1] lavfi.freezedetect.freeze_end: 2.6\n" +
		"[freezedetect @ 0x1] lavfi.freezedetect.freeze_duration: 0.4\n"
	total := 0.0
	for _, m := range freezeRe.FindAllStringSubmatch(log, -1) {
		var d float64
		if _, err := fmt.Sscan(m[1], &d); err != nil {
			t.Fatal(err)
		}
		total += d
	}
	if total < 2.95 || total > 2.97 {
		t.Errorf("still: %v, want 2.96", total)
	}
}
