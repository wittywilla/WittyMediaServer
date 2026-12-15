// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"fmt"
	"hash/fnv"
	"net/http"

	"github.com/wittywilla/wittymediaserver/internal/channels"
	"github.com/wittywilla/wittymediaserver/internal/channels/madelogo"
)

// WittyTV's made logos: for a channel with no logo of its own, one drawn by
// channels/madelogo from what the channel plays, with its name in it unless the owner turned
// that off (channels.MadeLogoSetting). Every client shows the same picture, from this route.

func (s *Server) madeLogoRoutes(m *http.ServeMux) {
	m.Handle("GET /api/channels/{id}/made-logo", s.requireUser(s.handleMadeLogo))
}

// madeLogoName: made logos carry the channel's name. Not when the owner has every channel's
// name shown under its logo (tvLogoName): the drawn logo is then the emblem alone, so the name
// isn't there twice.
func (s *Server) madeLogoName(ctx context.Context) bool {
	return s.tvSetting(ctx, channels.MadeLogoSetting) != "0" && s.tvSetting(ctx, "tvLogoName") != "1"
}

// madeLogoURL is where a channel's made logo is, or "" when it has none. The address changes
// whenever the picture would, so it can be kept. A client adds &variant=white, dark or colour.
func madeLogoURL(c *channels.Channel, withName bool) string {
	d, ok := c.MadeLogo()
	if !ok {
		return ""
	}
	name := "0"
	if withName {
		h := fnv.New32a()
		h.Write([]byte(c.Name))
		name = fmt.Sprintf("%x", h.Sum32())
	}
	return fmt.Sprintf("/api/channels/%d/made-logo?v=%s-%s", c.ID, d.Key(), name)
}

// GET /api/channels/{id}/made-logo?variant=white|dark|colour: the channel's made logo, as SVG.
func (s *Server) handleMadeLogo(w http.ResponseWriter, r *http.Request) {
	id, ok := pathInt(r, "id")
	if !ok {
		writeErr(w, 400, "bad id")
		return
	}
	c, err := s.visibleChannel(r, id)
	if err != nil {
		writeErr(w, 404, "not found")
		return
	}
	d, ok := c.MadeLogo()
	if !ok {
		writeErr(w, 404, "no logo")
		return
	}
	variant := r.URL.Query().Get("variant")
	switch variant {
	case "":
		variant = madelogo.VariantWhite
	case madelogo.VariantWhite, madelogo.VariantDark, madelogo.VariantColour:
	default:
		writeErr(w, 400, "variant is white, dark or colour")
		return
	}
	h := w.Header()
	h.Set("Content-Type", "image/svg+xml")
	h.Set("X-Content-Type-Options", "nosniff")
	h.Set("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; sandbox")
	h.Set("Cache-Control", "private, max-age=86400") // the address carries ?v=
	_, _ = w.Write(madelogo.SVG(d, c.Name, s.madeLogoName(r.Context()), variant))
}
