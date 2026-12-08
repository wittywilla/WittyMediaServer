// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"bytes"
	"image"
	"image/color"
	"image/jpeg"
	"testing"

	"github.com/wittywilla/wittymediaserver/internal/channels"
)

func solid(w, h int, c color.RGBA) image.Image {
	img := image.NewRGBA(image.Rect(0, 0, w, h))
	for i := 0; i < len(img.Pix); i += 4 {
		img.Pix[i], img.Pix[i+1], img.Pix[i+2], img.Pix[i+3] = c.R, c.G, c.B, c.A
	}
	return img
}

// The What's next screen is a 1280x720 picture with art or without.
func TestDrawNextCard(t *testing.T) {
	art := cardProg{Title: "A Programme", Sub: "S1 E2 · An Episode", At: "8:30 PM",
		Logo: solid(800, 310, color.RGBA{200, 200, 200, 255}), Poster: solid(600, 900, color.RGBA{90, 20, 20, 255}), Behind: solid(1920, 1080, color.RGBA{10, 60, 90, 255})}
	then := cardProg{Title: "The Programme After It, With A Very Long Name That Has To Be Cut Short Somewhere", At: "9:00 PM"}
	words := cardProg{Title: "A Programme With No Pictures At All And A Rather Long Title Indeed", At: "10:00 PM"}
	for name, progs := range map[string][]cardProg{"art": {art, then}, "words": {words}} {
		b, err := drawNextCard("5  A Channel", accentOf("#cc3355"), progs)
		if err != nil {
			t.Fatalf("%s: %v", name, err)
		}
		img, err := jpeg.Decode(bytes.NewReader(b))
		if err != nil {
			t.Fatalf("%s: %v", name, err)
		}
		if img.Bounds().Dx() != 1280 || img.Bounds().Dy() != 720 {
			t.Errorf("%s: %v", name, img.Bounds())
		}
	}
}

func TestProgrammeLine(t *testing.T) {
	s, e := 2, 5
	if got := programmeLine(channels.Programme{Season: &s, Episode: &e, Sub: "Pilot"}); got != "S2 E5 · Pilot" {
		t.Errorf("episode: %q", got)
	}
	if got := programmeLine(channels.Programme{Year: 1999}); got != "1999" {
		t.Errorf("film: %q", got)
	}
	if got := accentOf("nonsense"); got != (color.RGBA{0x3d, 0x7b, 0xff, 255}) {
		t.Errorf("default accent: %v", got)
	}
}
