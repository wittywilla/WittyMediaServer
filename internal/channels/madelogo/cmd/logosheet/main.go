// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Command logosheet draws a contact sheet of WittyTV's made logos: every kind of channel,
// several channels each, as one SVG picture. Only made logos are on it, never real media.
//
//	go run ./internal/channels/madelogo/cmd/logosheet -o docs/wittytv/made-logos.svg
package main

import (
	"encoding/base64"
	"flag"
	"fmt"
	"os"
	"strings"

	"github.com/wittywilla/wittymediaserver/internal/channels/madelogo"
)

func main() {
	out := flag.String("o", "made-logos.svg", "where to write the sheet")
	per := flag.Int("n", 6, "channels for each kind")
	variant := flag.String("variant", "white", "white, dark or colour")
	noName := flag.Bool("no-name", false, "the emblems alone, without the channel names")
	only := flag.String("kinds", "", "only these kinds, comma-separated")
	flag.Parse()

	bg, fg := "#15171d", "#e8e8ec"
	if *variant == madelogo.VariantDark {
		bg, fg = "#f4f4f6", "#101218"
	}
	cellW, cellH, labelW := 200.0, 130.0, 190.0
	kinds := madelogo.Kinds()
	if *only != "" {
		kinds = strings.Split(*only, ",")
	}
	w := labelW + cellW*float64(*per) + 20
	h := 70 + cellH*float64(len(kinds)) + 20
	var b strings.Builder
	fmt.Fprintf(&b, `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 %.0f %.0f" width="%.0f" height="%.0f">`, w, h, w, h)
	fmt.Fprintf(&b, `<rect width="100%%" height="100%%" fill="%s"/>`, bg)
	fmt.Fprintf(&b, `<text x="20" y="42" font-family="system-ui, sans-serif" font-size="26" font-weight="700" fill="%s">WittyTV made logos (version %d, %s)</text>`, fg, madelogo.Version, *variant)
	for i, k := range kinds {
		y := 70 + cellH*float64(i)
		with, emblem := madelogo.Count(k)
		fmt.Fprintf(&b, `<text x="20" y="%.0f" font-family="system-ui, sans-serif" font-size="17" font-weight="700" fill="%s">%s</text>`, y+cellH/2-4, fg, madelogo.Label(k))
		fmt.Fprintf(&b, `<text x="20" y="%.0f" font-family="system-ui, sans-serif" font-size="12" fill="%s" opacity=".7">%d designs, %d emblems</text>`, y+cellH/2+16, fg, with, emblem)
		for j := 0; j < *per; j++ {
			t := madelogo.Theme{Kind: k}
			if k == "era" {
				t.Decade = 1950 + 10*j
			}
			id := int64(1 + j + i*7)
			name := sampleName(k, j)
			svg := madelogo.SVG(madelogo.Pick(t, id), name, !*noName, *variant)
			x := labelW + cellW*float64(j)
			fmt.Fprintf(&b, `<image x="%.0f" y="%.0f" width="%.0f" height="%.0f" href="data:image/svg+xml;base64,%s"/>`, x+8, y+8, cellW-16, cellH-16, base64.StdEncoding.EncodeToString(svg))
		}
	}
	b.WriteString(`</svg>`)
	if err := os.WriteFile(*out, []byte(b.String()), 0o644); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}

// sampleName: made-up channel names, the kind WittyTV's suggestions give.
func sampleName(kind string, i int) string {
	names := map[string][]string{
		"network":    {"Northwind TV", "Channel 9", "Sunvale", "Pinecrest One", "Metro One", "Bayview"},
		"dayparts":   {"Northwind through the day", "Metro One through the day", "Sunvale through the day", "Pinecrest Daytime", "Bayview Days", "Channel 9 all day"},
		"as-aired":   {"Northwind as it aired", "Sunvale as it aired", "Pinecrest as it aired", "Metro One Classic", "Bayview Rewind", "Channel 9 Then"},
		"era":        {"The 1950s", "The 1960s", "The 1970s", "The 1980s", "The 1990s", "The 2000s"},
		"movies":     {"Movie Channel", "Late Movies", "Film Night", "Double Feature", "Matinee", "Cinema Club"},
		"saturday":   {"Saturday Morning", "Cartoon Club", "Sat AM", "Weekend Toons", "Sunny Saturday", "Morning Fun"},
		"marathon":   {"Moon Base Nine Marathon", "Tin Kettle Marathon", "Corner Shop Folk Marathon", "Rooftop Garden Marathon", "Cloud Harbour Marathon", "Paper Lantern Marathon"},
		"studio":     {"Crooked Pine Pictures", "Sixpenny Films", "Copper Studio", "Northlight", "Tin Kettle Films", "Marrow Lane Pictures"},
		"collection": {"Holiday Favourites", "Family Picks", "Rainy Day", "Award Winners", "Road Trips", "Comfort Watch"},
		"library":    {"Home Movies", "Documentaries", "Kids Library", "TV Shows", "Films", "Music Videos"},
		"discs":      {"Disc Scenes", "Extras", "Behind the Scenes", "Disc Night", "Bonus Bits", "Menus and More"},
		"clone":      {"Sunvale Tonight", "Metro Schedule", "Northwind Live", "Bayview Lineup", "Pinecrest Now", "Channel 9 Today"},
		"general":    {"My Channel", "Living Room", "TV 1", "Mix", "Anything Goes", "Channel 42"},
	}
	if l, ok := names[kind]; ok {
		return l[i%len(l)]
	}
	l := madelogo.Label(kind)
	suffix := []string{"", " TV", " Plus", " 24/7", " Classics", " Night"}[i%6]
	return l + suffix
}
