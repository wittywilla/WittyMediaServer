// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"encoding/json"
	"errors"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/channels"
)

// The channel logo over the picture (a broadcaster's "bug"). The server says where it goes and
// which stretches of the schedule it shows over; the player draws it, following the moment its
// own picture is at, so it comes and goes with the commercials even when the viewer is behind
// live or started over. See docs/CLIENT-API.md, Logo over the picture.

// screenPart is one stretch of what is on the screen: programme, commercial, bumper or slate.
type screenPart struct {
	Start  int64  `json:"start"`
	End    int64  `json:"end"`
	Screen string `json:"screen"`
}

// screensAhead is how far past the moment asked for the stretches go. The player asks again
// at each programme's end, so this only has to outlast one.
const screensAhead = 4 * time.Hour

// maxScreens keeps an answer small on a channel of very short videos.
const maxScreens = 400

// defaultBugJSON is tvLogoBug's value before the owner chooses.
func defaultBugJSON() string {
	b, _ := json.Marshal(channels.DefaultBug())
	return string(b)
}

// defaultBug is the server's logo bug, which channels without their own follow.
func (s *Server) defaultBug(ctx context.Context) channels.Bug {
	var b channels.Bug
	if err := json.Unmarshal([]byte(s.tvSetting(ctx, "tvLogoBug")), &b); err != nil || b.Validate() != nil {
		return channels.DefaultBug()
	}
	return b
}

// checkBugSetting reads and cleans a tvLogoBug value the owner sent.
func checkBugSetting(v string) (string, error) {
	var b channels.Bug
	if err := json.Unmarshal([]byte(v), &b); err != nil {
		return "", errors.New("the channel logo setting is not readable")
	}
	if err := b.Validate(); err != nil {
		return "", err
	}
	out, _ := json.Marshal(b)
	return string(out), nil
}

// addBug puts the channel's logo bug, and the stretches it follows from `from`, on a tune
// answer. Nothing is added when the bug is off or shows over nothing.
func (s *Server) addBug(ctx context.Context, info *tuneInfo, c *channels.Channel, from time.Time) {
	b := c.BugFor(s.defaultBug(ctx))
	if !b.On || len(b.Over) == 0 {
		return
	}
	list, err := s.Channels.Window(ctx, c, from, from.Add(screensAhead))
	if err != nil {
		return
	}
	info.Bug = &b
	info.Screens = screenParts(list)
}

// screenParts joins the schedule's stretches into runs of one kind of screen.
func screenParts(list []channels.Programme) []screenPart {
	out := []screenPart{}
	for _, p := range list {
		sc := p.Screen()
		if n := len(out); n > 0 && out[n-1].Screen == sc && out[n-1].End == p.Start {
			out[n-1].End = p.End
			continue
		}
		if len(out) == maxScreens {
			break
		}
		out = append(out, screenPart{Start: p.Start, End: p.End, Screen: sc})
	}
	return out
}
