// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package ffmpeg

import "testing"

// The end of a file's picture is the end of its latest packet, whatever order ffprobe lists them in.
func TestLastPacketFrom(t *testing.T) {
	end, known := lastPacketFrom("224.080000,0.040000\n226.080000,0.040000\n225.000000,0.040000\n")
	if !known || end < 226.11 || end > 226.13 {
		t.Fatalf("%v %v", end, known)
	}
	if _, known := lastPacketFrom("N/A,N/A\n\n"); known {
		t.Fatal("nothing read is not known")
	}
}
