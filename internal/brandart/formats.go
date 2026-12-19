// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package brandart

import (
	"bytes"
	"encoding/binary"
	"image"
	"image/png"
)

func encodePNG(img image.Image) []byte {
	var b bytes.Buffer
	e := png.Encoder{CompressionLevel: png.BestCompression}
	_ = e.Encode(&b, img)
	return b.Bytes()
}

// ICOImages is ICO from ready-made pictures, one per size.
func ICOImages(sizes []int, draw func(px int) *image.RGBA) []byte {
	var frames [][]byte
	for _, s := range sizes {
		frames = append(frames, encodePNG(draw(s)))
	}
	var b bytes.Buffer
	le := binary.LittleEndian
	_ = binary.Write(&b, le, []uint16{0, 1, uint16(len(sizes))})
	offset := 6 + 16*len(sizes)
	for i, s := range sizes {
		d := byte(s)
		if s >= 256 {
			d = 0
		}
		b.Write([]byte{d, d, 0, 0})
		_ = binary.Write(&b, le, []uint16{1, 32})
		_ = binary.Write(&b, le, uint32(len(frames[i])))
		_ = binary.Write(&b, le, uint32(offset))
		offset += len(frames[i])
	}
	for _, f := range frames {
		b.Write(f)
	}
	return b.Bytes()
}

// WindowsSizes are the sizes Windows asks an icon for (shell, taskbar, tray, Explorer views).
var WindowsSizes = []int{16, 20, 24, 32, 40, 48, 64, 96, 128, 256}

