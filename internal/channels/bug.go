// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package channels

import (
	"errors"
	"slices"
)

// Bug is a channel's logo drawn over the picture while it plays, in a corner, the way a
// broadcaster's is. The player draws it; it is never burned into the stream. A channel's
// Look.Bug nil follows the server's default (the WittyTV setting tvLogoBug).
type Bug struct {
	On bool `json:"on"`
	// Corner: top-left | top-right | bottom-left | bottom-right.
	Corner string `json:"corner"`
	// Opacity in percent, BugMinOpacity to 100.
	Opacity int `json:"opacity"`
	// Size is the logo's height as a percent of the picture's, BugMinSize to BugMaxSize.
	Size int `json:"size"`
	// Over is which of what plays it shows over: ScreenProgramme, ScreenCommercial,
	// ScreenBumper, ScreenSlate.
	Over []string `json:"over"`
	// Always keeps the logo up whenever no commercial or bumper is playing: over programmes,
	// slates and whatever else a channel plays, and while the player can't yet tell what's on.
	// Over is then not used.
	Always bool `json:"always,omitempty"`
	// Fit is what the corners are the corners of: BugFitPicture (the picture of what's
	// playing, by its own aspect ratio, so a 4:3 programme keeps the logo off its bars),
	// BugFitWide (a 16:9 frame in the middle of the screen, where a broadcaster's sits,
	// whatever is playing) or BugFitScreen (the whole screen or window).
	Fit string `json:"fit"`
}

// What a bug's corners are the corners of.
const (
	BugFitPicture = "picture"
	BugFitWide    = "wide"
	BugFitScreen  = "screen"
)

// What is on the screen, as the logo bug tells it apart.
const (
	ScreenProgramme  = "programme"
	ScreenCommercial = "commercial"
	ScreenBumper     = "bumper"
	ScreenSlate      = "slate"
)

// Corners a bug can sit in, and the bounds of its sliders.
var BugCorners = []string{"top-left", "top-right", "bottom-left", "bottom-right"}

const (
	BugMinOpacity = 10
	BugMinSize    = 4
	BugMaxSize    = 20
)

var screens = []string{ScreenProgramme, ScreenCommercial, ScreenBumper, ScreenSlate}

// DefaultBug is what a server starts with: on, in the bottom right, over programmes only.
func DefaultBug() Bug {
	return Bug{On: true, Corner: "bottom-right", Opacity: 60, Size: 8, Over: []string{ScreenProgramme}, Fit: BugFitPicture}
}

// Validate checks a bug and puts what it shows over in one order, without repeats.
func (b *Bug) Validate() error {
	if !slices.Contains(BugCorners, b.Corner) {
		return errors.New("the logo's corner is top-left, top-right, bottom-left or bottom-right")
	}
	switch b.Fit {
	case "": // saved before there was a choice: the picture, as then
		b.Fit = BugFitPicture
	case BugFitPicture, BugFitWide, BugFitScreen:
	default:
		return errors.New("the logo fits the picture, a 16:9 frame or the screen")
	}
	if b.Opacity < BugMinOpacity || b.Opacity > 100 {
		return errors.New("the logo's opacity is from 10 to 100 percent")
	}
	if b.Size < BugMinSize || b.Size > BugMaxSize {
		return errors.New("the logo's size is from 4 to 20 percent of the picture")
	}
	over := []string{}
	for _, s := range screens {
		if slices.Contains(b.Over, s) {
			over = append(over, s)
		}
	}
	for _, s := range b.Over {
		if !slices.Contains(screens, s) {
			return errors.New("the logo shows over programmes, commercials, bumpers or slates")
		}
	}
	b.Over = over
	return nil
}

// Shows says whether the bug is drawn over what is on the screen.
func (b Bug) Shows(screen string) bool {
	if !b.On {
		return false
	}
	if b.Always {
		return screen != ScreenCommercial && screen != ScreenBumper
	}
	return slices.Contains(b.Over, screen)
}

// ShowsAtAll says whether the bug can show over anything.
func (b Bug) ShowsAtAll() bool { return b.On && (b.Always || len(b.Over) > 0) }

// Screen is what this stretch of the schedule puts on the screen, for the logo bug:
// a programme, a commercial (including those that fill a gap), a bumper or a slate.
func (p Programme) Screen() string {
	switch {
	case p.Kind == KindSlate:
		return ScreenSlate
	case p.Kind != KindFiller:
		return ScreenProgramme
	case p.Role == RoleAd || p.Role == RolePad:
		return ScreenCommercial
	}
	return ScreenBumper
}

// BugFor is the bug a channel shows: its own, or else the server's default.
func (c *Channel) BugFor(def Bug) Bug {
	if c.Look.Bug != nil {
		return *c.Look.Bug
	}
	return def
}
