// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"bytes"
	"context"
	"crypto/sha1"
	"encoding/hex"
	"fmt"
	"image"
	"image/color"
	"image/draw"
	"image/jpeg"
	_ "image/png" // artwork comes as JPEG, PNG or WebP
	"io"
	"math"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"time"

	xdraw "golang.org/x/image/draw"
	"golang.org/x/image/font"
	"golang.org/x/image/font/gofont/gobold"
	"golang.org/x/image/font/gofont/gomedium"
	"golang.org/x/image/font/opentype"
	"golang.org/x/image/math/fixed"
	_ "golang.org/x/image/webp"

	"github.com/wittywilla/wittymediaserver/internal/channels"
	"github.com/wittywilla/wittymediaserver/internal/hls"
	"github.com/wittywilla/wittymediaserver/internal/library"
)

// "Coming up next" on library channels (channels.UpNext): the banner's times and art for
// the player, and the What's next screen, which the server draws as a picture and plays
// as the channel's picture, so that every app shows the same screen.

// upNextView tells a player when to show the "Up next" banner over Now, and what with.
// Next (on the tune answer) is the programme it names.
type upNextView struct {
	At  []int64 `json:"at"`  // when it starts, Unix seconds by the schedule
	Sec int64   `json:"sec"` // how long it stays up
	// Logo is the next programme's clear logo and Poster its poster, where the library has
	// them; with neither, the player says its title.
	Logo   string `json:"logo,omitempty"`
	Poster string `json:"poster,omitempty"`
	// Credits is when the programme's end credits play, where they are known (from its
	// chapters, its files, a person, or listening to the season: credits_auto.go).
	Credits *span `json:"credits,omitempty"`
	// Squeeze: over the credits, shrink the picture into a box and show the next programme
	// around it (the channel's choice; only with Credits).
	Squeeze bool `json:"squeeze,omitempty"`
}

// programmeArt is what the library has to show a programme by: where each picture is
// stored (src), and the address a player asks for it at.
type programmeArt struct {
	LogoSrc, PosterSrc, BackdropSrc string
	Logo, Poster                    string
}

// artOf finds a programme's art: a show's for an episode, else the title's own.
func (s *Server) artOf(ctx context.Context, showID, itemID int64) programmeArt {
	var a programmeArt
	switch {
	case showID != 0:
		sh, err := s.Store.ShowFacts(ctx, showID)
		if err != nil {
			return a
		}
		a.PosterSrc, a.BackdropSrc = sh.Poster, sh.Backdrop
		if a.PosterSrc != "" {
			a.Poster = fmt.Sprintf("/api/shows/%d/art/poster?v=%d", showID, sh.UpdatedAt)
		}
		if m := s.Store.TitleMeta(ctx, library.TargetShow, showID); m.Logo != "" {
			a.LogoSrc = m.Logo
			a.Logo = fmt.Sprintf("/api/meta/show/%d/art/logo?v=%d", showID, sh.UpdatedAt)
		}
	case itemID != 0:
		it, err := s.Store.Item(ctx, itemID)
		if err != nil {
			return a
		}
		a.PosterSrc, a.BackdropSrc = it.Poster, it.Backdrop
		if a.PosterSrc != "" && a.PosterSrc != library.LazyPoster {
			a.Poster = fmt.Sprintf("/api/items/%d/poster?v=%d", itemID, it.UpdatedAt)
		} else {
			a.PosterSrc = ""
		}
		if m := s.Store.TitleMeta(ctx, library.TargetItem, itemID); m.Logo != "" {
			a.LogoSrc = m.Logo
			a.Logo = fmt.Sprintf("/api/meta/item/%d/art/logo?v=%d", itemID, it.UpdatedAt)
		}
	}
	return a
}

// upNextFor is the banner over shown, the programme on now as the guide tells it, which
// next follows. Nil when the channel shows none, or nothing follows.
func (s *Server) upNextFor(ctx context.Context, c *channels.Channel, shown, next *channels.Programme) *upNextView {
	if shown == nil || next == nil || next.Kind != channels.KindShow {
		return nil
	}
	u := c.Definition.ResolveUpNext(s.Channels.UpNextDefault(ctx))
	list, err := s.Channels.Window(ctx, c, time.Unix(shown.Start, 0), time.Unix(shown.End, 0))
	if err != nil {
		return nil
	}
	credits := s.creditsAt(ctx, shown)
	at := channels.BannerTimes(u, list, shown, credits)
	view := &upNextView{At: at, Sec: u.BannerLen()}
	if from, to, ok := channels.CreditsSpan(list, shown, credits); ok {
		view.Credits = &span{Start: from, End: to}
		view.Squeeze = u.Squeeze
	}
	if len(at) == 0 && view.Credits == nil {
		return nil
	}
	a := s.artOf(ctx, next.ShowID, next.ItemID)
	view.Logo, view.Poster = a.Logo, a.Poster
	return view
}

// creditsAt is how far into a programme's title its end credits start, in whole seconds;
// 0 when that isn't known. A scene from a disc has none of its own.
func (s *Server) creditsAt(ctx context.Context, p *channels.Programme) int64 {
	if p.ItemID == 0 || p.Clip != nil {
		return 0
	}
	it, err := s.Store.Item(ctx, p.ItemID)
	if err != nil {
		return 0
	}
	m := s.mediaMarkers(ctx, it)
	if m.Credits == nil || m.Credits.StartSec <= 0 {
		return 0
	}
	return int64(m.Credits.StartSec)
}

// ---------------------------------------------------------------------------
// The What's next screen
// ---------------------------------------------------------------------------

// nextCardInput is what the What's next screen at card plays: a picture of the
// programmes that follow it, for remain seconds, with silence.
func (s *Server) nextCardInput(ctx context.Context, c *channels.Channel, card *channels.Programme, remain float64) (*hls.LiveInput, error) {
	list, err := s.Channels.Window(ctx, c, time.Unix(card.End, 0), time.Unix(card.End, 0).Add(12*time.Hour))
	if err != nil {
		return nil, err
	}
	var progs []channels.Programme
	for _, p := range channels.GuideCells(list) {
		if p.Kind == channels.KindShow && p.Start >= card.End-1 {
			progs = append(progs, p)
			if len(progs) == 2 {
				break
			}
		}
	}
	if len(progs) == 0 {
		return nil, fmt.Errorf("nothing follows the What's next screen")
	}
	path, err := s.nextCard(ctx, c, progs)
	if err != nil {
		return nil, err
	}
	return &hls.LiveInput{InputArgs: []string{"-loop", "1", "-framerate", "25", "-i", path}, Slate: true, Duration: remain, AudioIndex: -1}, nil
}

// cardProg is one programme on the screen.
type cardProg struct {
	Title, Sub, At       string
	Logo, Poster, Behind image.Image
}

const (
	cardW, cardH = 1280, 720
	cardVersion  = "1" // part of the file's name: a change to the drawing makes new files
	cardKeep     = 48 * time.Hour
)

var cardMu sync.Mutex

// nextCard draws the What's next screen for progs (the next programme, and the one
// after it if known) and returns the picture's path. The same programmes at the same
// times give the same file, so it's drawn once however many players are watching.
func (s *Server) nextCard(ctx context.Context, c *channels.Channel, progs []channels.Programme) (string, error) {
	loc := s.Channels.Location()
	h := sha1.New()
	fmt.Fprintf(h, "%s|%s|%s|%s|%s", cardVersion, c.Number, c.Name, c.Look.Accent, loc)
	for _, p := range progs {
		fmt.Fprintf(h, "|%d|%d|%d|%s|%s", p.Start, p.ItemID, p.ShowID, p.Title, p.Sub)
	}
	dir := filepath.Join(s.Cfg.CacheDir, "whatsnext")
	path := filepath.Join(dir, hex.EncodeToString(h.Sum(nil))[:20]+".jpg")
	cardMu.Lock()
	defer cardMu.Unlock()
	if _, err := os.Stat(path); err == nil {
		return path, nil
	}
	var cps []cardProg
	for i, p := range progs {
		a := s.artOf(ctx, p.ShowID, p.ItemID)
		cp := cardProg{Title: p.Title, Sub: programmeLine(p), At: time.Unix(p.Start, 0).In(loc).Format("3:04 PM")}
		if i == 0 {
			cp.Logo, cp.Poster, cp.Behind = s.artImage(ctx, a.LogoSrc), s.artImage(ctx, a.PosterSrc), s.artImage(ctx, a.BackdropSrc)
		}
		cps = append(cps, cp)
	}
	b, err := drawNextCard(c.Number+"  "+c.Name, accentOf(c.Look.Accent), cps)
	if err != nil {
		return "", err
	}
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return "", err
	}
	// Old screens go: nothing plays one again once its programmes have started.
	if old, err := os.ReadDir(dir); err == nil {
		for _, e := range old {
			if info, err := e.Info(); err == nil && time.Since(info.ModTime()) > cardKeep {
				_ = os.Remove(filepath.Join(dir, e.Name()))
			}
		}
	}
	tmp := path + ".tmp"
	if err := os.WriteFile(tmp, b, 0o644); err != nil {
		return "", err
	}
	return path, os.Rename(tmp, path)
}

// programmeLine is the line under a programme's title: its season and episode, and
// the episode's own title.
func programmeLine(p channels.Programme) string {
	var parts []string
	if p.Season != nil && p.Episode != nil {
		parts = append(parts, fmt.Sprintf("S%d E%d", *p.Season, *p.Episode))
	}
	if p.Sub != "" {
		parts = append(parts, p.Sub)
	} else if p.Year != 0 && p.ShowID == 0 {
		parts = append(parts, strconv.Itoa(p.Year))
	}
	return strings.Join(parts, " · ")
}

// artImage reads a stored picture (a cache name, a remote address, which is fetched
// into the cache, or a picture beside the media), or nil.
func (s *Server) artImage(ctx context.Context, src string) image.Image {
	if src == "" || src == library.LazyPoster {
		return nil
	}
	var rc io.ReadCloser
	switch {
	case strings.HasPrefix(src, "cache:"):
		name := strings.TrimPrefix(src, "cache:")
		if name == "" || name != filepath.Base(name) {
			return nil
		}
		f, err := os.Open(filepath.Join(s.Cfg.ImagesDir, name))
		if err != nil {
			return nil
		}
		rc = f
	case strings.HasPrefix(src, "http://") || strings.HasPrefix(src, "https://"):
		p, err := s.cachedRemote(ctx, src)
		if err != nil {
			return nil
		}
		f, err := os.Open(p)
		if err != nil {
			return nil
		}
		rc = f
	default:
		f, _, err := s.Store.OpenLibraryFile(ctx, src)
		if err != nil {
			return nil
		}
		rc = f
	}
	defer rc.Close()
	img, _, err := image.Decode(io.LimitReader(rc, 40<<20))
	if err != nil {
		return nil
	}
	return img
}

// accentOf is a channel's colour, or WittyTV's blue.
func accentOf(hex string) color.RGBA {
	if len(hex) == 7 && hex[0] == '#' {
		if v, err := strconv.ParseUint(hex[1:], 16, 32); err == nil {
			return color.RGBA{uint8(v >> 16), uint8(v >> 8), uint8(v), 255}
		}
	}
	return color.RGBA{0x3d, 0x7b, 0xff, 255}
}

var cardFonts struct {
	once         sync.Once
	bold, medium *opentype.Font
	err          error
}

func cardFace(bold bool, size float64) (font.Face, error) {
	cardFonts.once.Do(func() {
		if cardFonts.bold, cardFonts.err = opentype.Parse(gobold.TTF); cardFonts.err == nil {
			cardFonts.medium, cardFonts.err = opentype.Parse(gomedium.TTF)
		}
	})
	if cardFonts.err != nil {
		return nil, cardFonts.err
	}
	f := cardFonts.medium
	if bold {
		f = cardFonts.bold
	}
	return opentype.NewFace(f, &opentype.FaceOptions{Size: size, DPI: 72, Hinting: font.HintingFull})
}

// drawNextCard draws the screen: the next programme's backdrop behind everything, its
// logo (or its title in words), what it is and when it starts, its poster to the
// right, and along the bottom the programme after it and the channel.
func drawNextCard(channel string, accent color.RGBA, progs []cardProg) ([]byte, error) {
	img := image.NewRGBA(image.Rect(0, 0, cardW, cardH))
	first := progs[0]
	// Behind: the backdrop (else the poster) covering the screen, darkened most on the
	// left where the words are; with neither, the channel's colour, dark.
	behind := first.Behind
	if behind == nil {
		behind = first.Poster
	}
	if behind != nil {
		coverInto(img, img.Bounds(), behind)
		for x := 0; x < cardW; x++ {
			a := uint8(235 - 120*math.Pow(float64(x)/cardW, 1.4))
			draw.Draw(img, image.Rect(x, 0, x+1, cardH), image.NewUniform(color.RGBA{6, 8, 14, a}), image.Point{}, draw.Over)
		}
	} else {
		dark, darker := shade(accent, .28), shade(accent, .1)
		for y := 0; y < cardH; y++ {
			for x := 0; x < cardW; x++ {
				t := (float64(y)*0.9 + float64(x)*0.4) / (cardH*0.9 + cardW*0.4)
				img.SetRGBA(x, y, blend(dark, darker, t))
			}
		}
	}

	const left = 90
	textW := 700
	if first.Poster != nil {
		// The poster, 2:3, on the right, with a shadow.
		pr := image.Rect(860, 96, 860+320, 96+480)
		draw.Draw(img, pr.Add(image.Pt(10, 14)), image.NewUniform(color.RGBA{0, 0, 0, 120}), image.Point{}, draw.Over)
		coverInto(img, pr, first.Poster)
	} else {
		textW = cardW - 2*left
	}

	// The heading, with a bar of the channel's colour beside it.
	head, err := cardFace(true, 30)
	if err != nil {
		return nil, err
	}
	defer head.Close()
	draw.Draw(img, image.Rect(left, 100, left+8, 136), image.NewUniform(accent), image.Point{}, draw.Src)
	sayAt(img, head, "WHAT'S NEXT", left+24, 130, color.NRGBA{255, 255, 255, 235})

	y := 172
	if first.Logo != nil {
		// The logo, as large as fits its box, sitting on the left.
		b := first.Logo.Bounds()
		boxW, boxH := float64(textW), 220.0
		k := math.Min(boxW/float64(b.Dx()), boxH/float64(b.Dy()))
		w, h := int(float64(b.Dx())*k), int(float64(b.Dy())*k)
		xdraw.CatmullRom.Scale(img, image.Rect(left, y, left+w, y+h), first.Logo, b, draw.Over, nil)
		y += h + 34
	} else {
		size := 84.0
		var face font.Face
		var lines []string
		for {
			if face, err = cardFace(true, size); err != nil {
				return nil, err
			}
			lines = wrapLine(face, first.Title, textW)
			if len(lines) <= 3 || size <= 48 {
				break
			}
			face.Close()
			size -= 6
		}
		for _, l := range lines[:min(len(lines), 3)] {
			y += int(size * 1.05)
			sayAt(img, face, l, left, y, color.NRGBA{255, 255, 255, 255})
		}
		face.Close()
		y += 30
	}
	if first.Sub != "" {
		sub, err := cardFace(false, 34)
		if err != nil {
			return nil, err
		}
		y += 34
		sayAt(img, sub, clip(sub, first.Sub, textW), left, y, color.NRGBA{255, 255, 255, 220})
		sub.Close()
		y += 20
	}
	at, err := cardFace(true, 60)
	if err != nil {
		return nil, err
	}
	y = max(y+70, 470)
	sayAt(img, at, first.At, left, min(y, 560), color.NRGBA{accentText(accent).R, accentText(accent).G, accentText(accent).B, 255})
	at.Close()

	// The band along the bottom: then, and the channel.
	draw.Draw(img, image.Rect(0, 620, cardW, cardH), image.NewUniform(color.RGBA{0, 0, 0, 150}), image.Point{}, draw.Over)
	draw.Draw(img, image.Rect(0, 620, cardW, 624), image.NewUniform(accent), image.Point{}, draw.Src)
	band, err := cardFace(false, 30)
	if err != nil {
		return nil, err
	}
	defer band.Close()
	bandB, err := cardFace(true, 30)
	if err != nil {
		return nil, err
	}
	defer bandB.Close()
	chW := font.MeasureString(band, channel).Round()
	sayAt(img, band, channel, cardW-left-chW, 682, color.NRGBA{255, 255, 255, 200})
	if len(progs) > 1 {
		then := progs[1]
		lead := "Then at " + then.At + "  "
		sayAt(img, band, lead, left, 682, color.NRGBA{255, 255, 255, 200})
		x := left + font.MeasureString(band, lead).Round()
		title := then.Title
		if then.Sub != "" {
			title += " · " + then.Sub
		}
		sayAt(img, bandB, clip(bandB, title, cardW-left-chW-60-x), x, 682, color.NRGBA{255, 255, 255, 255})
	}

	var buf bytes.Buffer
	if err := jpeg.Encode(&buf, img, &jpeg.Options{Quality: 90}); err != nil {
		return nil, err
	}
	return buf.Bytes(), nil
}

// coverInto scales a picture to cover r, cropping what doesn't fit.
func coverInto(dst draw.Image, r image.Rectangle, src image.Image) {
	b := src.Bounds()
	k := math.Max(float64(r.Dx())/float64(b.Dx()), float64(r.Dy())/float64(b.Dy()))
	w, h := float64(r.Dx())/k, float64(r.Dy())/k
	sr := image.Rect(b.Min.X+int((float64(b.Dx())-w)/2), b.Min.Y+int((float64(b.Dy())-h)/2), 0, 0)
	sr.Max = image.Pt(sr.Min.X+int(w), sr.Min.Y+int(h))
	xdraw.ApproxBiLinear.Scale(dst, r, src, sr, draw.Src, nil)
}

// sayAt draws words from x along a baseline, with a soft shadow so they read over a picture.
func sayAt(img draw.Image, face font.Face, s string, x, baseline int, c color.NRGBA) {
	for _, o := range []struct {
		d int
		c color.NRGBA
	}{{3, color.NRGBA{0, 0, 0, 110}}, {0, c}} {
		d := &font.Drawer{Dst: img, Src: image.NewUniform(o.c), Face: face, Dot: fixed.P(x+o.d/2, baseline+o.d)}
		d.DrawString(s)
	}
}

// wrapLine breaks words into lines no wider than width.
func wrapLine(face font.Face, s string, width int) []string {
	var lines []string
	cur := ""
	for _, w := range strings.Fields(s) {
		next := w
		if cur != "" {
			next = cur + " " + w
		}
		if cur != "" && font.MeasureString(face, next).Round() > width {
			lines = append(lines, cur)
			cur = w
			continue
		}
		cur = next
	}
	if cur != "" {
		lines = append(lines, cur)
	}
	return lines
}

// clip shortens words to width, ending in an ellipsis.
func clip(face font.Face, s string, width int) string {
	if font.MeasureString(face, s).Round() <= width {
		return s
	}
	r := []rune(s)
	for len(r) > 1 && font.MeasureString(face, string(r)+"…").Round() > width {
		r = r[:len(r)-1]
	}
	return strings.TrimSpace(string(r)) + "…"
}

func shade(c color.RGBA, k float64) color.RGBA {
	return color.RGBA{uint8(float64(c.R) * k), uint8(float64(c.G) * k), uint8(float64(c.B) * k), 255}
}

func blend(a, b color.RGBA, t float64) color.RGBA {
	f := func(x, y uint8) uint8 { return uint8(float64(x) + (float64(y)-float64(x))*t) }
	return color.RGBA{f(a.R, b.R), f(a.G, b.G), f(a.B, b.B), 255}
}

// accentText is the channel's colour made light enough to read on the dark screen.
func accentText(c color.RGBA) color.RGBA {
	l := 0.2126*float64(c.R) + 0.7152*float64(c.G) + 0.0722*float64(c.B)
	if l >= 150 {
		return c
	}
	k := 150 / math.Max(l, 1)
	f := func(x uint8) uint8 { return uint8(math.Min(255, float64(x)*k+40)) }
	return color.RGBA{f(c.R), f(c.G), f(c.B), 255}
}
