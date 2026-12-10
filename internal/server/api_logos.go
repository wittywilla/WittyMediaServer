// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"errors"
	"github.com/wittywilla/wittymediaserver/internal/i18n"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"strconv"

	"github.com/wittywilla/wittymediaserver/internal/library"
	"github.com/wittywilla/wittymediaserver/internal/logging"
)

// The logo service's routes (docs/METADATA.md#the-logo-service). Anyone signed in can
// see a logo; only an administrator can agree to downloads or change one.

// logos is the service, made when first wanted.
func (s *Server) logos() *library.Logos {
	s.logoOnce.Do(func() {
		s.logoSvc = &library.Logos{Store: s.Store, Dir: filepath.Join(s.Cfg.ImagesDir, "logos"), Source: &library.WikimediaLogos{}, Log: s.Log, Tasks: s.Tasks}
		// Logos kept before the white and dark pictures were drawn a better way are drawn again.
		l := s.logoSvc
		logging.Go("logo redraw", func() {
			if err := l.RemakeVariants(context.Background()); err != nil {
				s.Log.Warn("could not redraw the kept logos", "err", err)
			}
		}, "cat", "library")
	})
	return s.logoSvc
}

func (s *Server) handleLogoStatus(w http.ResponseWriter, r *http.Request) {
	ctx := r.Context()
	out := map[string]any{
		"consent": s.Store.LogoConsent(ctx), "source": i18n.T("Wikidata and Wikimedia Commons"),
		"sourceUrl": "https://commons.wikimedia.org/wiki/Commons:Licensing",
	}
	if userFrom(r).IsAdmin {
		counts, err := s.Store.LogoCounts(ctx)
		if err != nil {
			writeErr(w, 500, err.Error())
			return
		}
		out["counts"] = counts
	}
	writeJSON(w, 200, out)
}

// PUT /api/logos/consent {accepted, removeDownloaded}
func (s *Server) handleLogoConsent(w http.ResponseWriter, r *http.Request) {
	var b struct {
		Accepted         bool `json:"accepted"`
		RemoveDownloaded bool `json:"removeDownloaded"`
	}
	if err := readJSON(r, &b); err != nil {
		writeErr(w, 400, err.Error())
		return
	}
	if err := s.logos().SetLogoConsent(r.Context(), b.Accepted, b.RemoveDownloaded); err != nil {
		writeErr(w, 500, err.Error())
		return
	}
	forgetTunerLogosNoted(s)
	s.handleLogoStatus(w, r)
}

const maxLogoLookup = 200

// POST /api/logos/lookup {logos: [{kind, name}]}: what to show for many names at once.
func (s *Server) handleLogoLookup(w http.ResponseWriter, r *http.Request) {
	var b struct {
		Logos []library.LogoRef `json:"logos"`
	}
	if err := readJSON(r, &b); err != nil {
		writeErr(w, 400, err.Error())
		return
	}
	if len(b.Logos) > maxLogoLookup {
		writeErr(w, 400, "at most 200 names at a time")
		return
	}
	// A name comes from a page, and looking it up asks the internet, so only an
	// administrator's page can add one. Everyone else sees what's known already.
	out, err := s.logos().LookupLogos(r.Context(), b.Logos, userFrom(r).IsAdmin)
	if err != nil {
		writeErr(w, 500, err.Error())
		return
	}
	writeJSON(w, 200, map[string]any{"logos": out})
}

// GET /api/logos/{id}/image?variant=white|dark|original
func (s *Server) handleLogoImage(w http.ResponseWriter, r *http.Request) {
	id, ok := pathInt(r, "id")
	if !ok {
		writeErr(w, 400, "bad id")
		return
	}
	g, err := s.Store.LogoByID(r.Context(), id)
	if err != nil {
		writeErr(w, 404, "no logo")
		return
	}
	p := s.logos().ImagePath(g, r.URL.Query().Get("variant"))
	if p == "" {
		writeErr(w, 404, "no logo")
		return
	}
	f, err := os.Open(p)
	if err != nil {
		writeErr(w, 404, "no logo")
		return
	}
	s.serveArtFile(w, r, f, p)
}

// channelLogoCredit is a channel wearing a picture that didn't come through the logo service, so
// it has no licence to state: where it came from is all that's known.
type channelLogoCredit struct {
	Name   string `json:"name"`
	Source string `json:"source"` // owner | list
}

// GET /api/logos: every name the service knows, for an administrator to find and change one.
func (s *Server) handleLogoList(w http.ResponseWriter, r *http.Request) {
	kind := r.URL.Query().Get("kind")
	if kind != "" && !library.ValidLogoKind(kind) {
		writeErr(w, 400, "unknown kind of logo")
		return
	}
	out, total, err := s.Store.ListLogos(r.Context(), kind, r.URL.Query().Get("q"), qInt(r, "limit", 100), qInt(r, "offset", 0))
	if err != nil {
		writeErr(w, 500, err.Error())
		return
	}
	writeJSON(w, 200, map[string]any{"logos": out, "total": total})
}

// GET /api/logos/credits: where every logo came from, as their licences ask. An account with
// limits is credited the studios and networks of what it may see, not of everything here.
func (s *Server) handleLogoCredits(w http.ResponseWriter, r *http.Request) {
	ctx := r.Context()
	out, err := s.Store.LogoCredits(ctx)
	if err != nil {
		writeErr(w, 500, err.Error())
		return
	}
	// The channels this account can see, with what each wears.
	rows := s.libraryRows(ctx, r)
	if s.TV != nil {
		rows = append(rows, s.tunerRows(ctx, r)...)
	}
	others := []channelLogoCredit{}
	for _, c := range rows {
		if c.Logo == "" {
			continue
		}
		source := "owner"
		if c.Kind == "tuner" {
			source = "list"
		}
		others = append(others, channelLogoCredit{c.Name, source})
	}
	if acc := s.access(r); acc != nil {
		seen := map[string]bool{}
		for _, kind := range []string{library.LogoStudio, library.LogoNetwork} {
			brands, err := s.Store.Brands(ctx, 0, kind, acc)
			if err != nil {
				writeErr(w, 500, err.Error())
				return
			}
			for _, b := range brands {
				seen[kind+"|"+b.Key] = true
			}
		}
		for _, c := range rows {
			if c.Brand != nil {
				seen[c.Brand.Kind+"|"+library.BrandKey(c.Brand.Name)] = true
			}
		}
		kept := out[:0]
		for _, g := range out {
			if (g.Kind != library.LogoStudio && g.Kind != library.LogoNetwork) || seen[g.Kind+"|"+library.BrandKey(g.Name)] {
				kept = append(kept, g)
			}
		}
		out = kept
	}
	writeJSON(w, 200, map[string]any{"logos": out, "channels": others})
}

// GET /api/logos/{id}/candidates?q=: what a source has, to choose from.
func (s *Server) handleLogoCandidates(w http.ResponseWriter, r *http.Request) {
	g, ok := s.logoFromPath(w, r)
	if !ok {
		return
	}
	ctx := r.Context()
	// The logos already downloaded are offered too, to use again without asking a source.
	out, err := s.logos().Candidates(ctx, g, r.URL.Query().Get("q"))
	if err != nil {
		if errors.Is(err, library.ErrLogosNotAgreed) {
			writeJSON(w, 409, map[string]any{"error": err.Error()})
			return
		}
		writeErr(w, 502, err.Error())
		return
	}
	downloaded, err := s.logos().Downloaded(ctx, g.Kind, g.ID)
	if err != nil {
		writeErr(w, 500, err.Error())
		return
	}
	writeJSON(w, 200, map[string]any{"candidates": out, "downloaded": downloaded})
}

// GET /api/logos/preview?src=: a candidate's picture, fetched by the server and kept
// in the image cache like any other artwork, so a browser never talks to the source.
func (s *Server) handleLogoPreview(w http.ResponseWriter, r *http.Request) {
	src := r.URL.Query().Get("src")
	if !library.IsLogoPreview(src) {
		writeErr(w, 400, "not a logo address")
		return
	}
	if s.Store.LogoConsent(r.Context()) != "yes" {
		writeErr(w, 409, library.ErrLogosNotAgreed.Error())
		return
	}
	s.serveArtSrc(w, r, src)
}

// PUT /api/logos/{id} {sourceId, q} picks a candidate; {status: "text"|"pending"}
// means the name alone, or look again.
func (s *Server) handleLogoChange(w http.ResponseWriter, r *http.Request) {
	g, ok := s.logoFromPath(w, r)
	if !ok {
		return
	}
	var b struct {
		SourceID string `json:"sourceId"`
		Query    string `json:"q"`
		Status   string `json:"status"`
		CopyFrom int64  `json:"copyFrom"` // another downloaded logo of the same kind, to use for this name too
	}
	if err := readJSON(r, &b); err != nil {
		writeErr(w, 400, err.Error())
		return
	}
	var out *library.Logo
	var err error
	if b.CopyFrom > 0 {
		out, err = s.logos().CopyFrom(r.Context(), g, b.CopyFrom)
	} else if b.SourceID != "" {
		out, err = s.logos().Pick(r.Context(), g, b.Query, b.SourceID)
	} else {
		out, err = s.logos().SetLogoStatus(r.Context(), g, b.Status)
	}
	switch {
	case errors.Is(err, library.ErrLogosNotAgreed):
		writeErr(w, 409, err.Error())
	case errors.Is(err, library.ErrNotFound):
		writeErr(w, 404, "that picture isn't offered any more")
	case err != nil:
		writeErr(w, 400, err.Error())
	default:
		writeJSON(w, 200, out)
	}
}

// PUT /api/logos/{id}/upload, with the picture as the body.
func (s *Server) handleLogoUpload(w http.ResponseWriter, r *http.Request) {
	g, ok := s.logoFromPath(w, r)
	if !ok {
		return
	}
	body, err := io.ReadAll(http.MaxBytesReader(w, r.Body, 8<<20))
	if err != nil {
		writeErr(w, 413, "the picture is too big: the limit is 8 MB")
		return
	}
	out, err := s.logos().Upload(r.Context(), g, body)
	if err != nil {
		writeErr(w, 400, err.Error())
		return
	}
	writeJSON(w, 200, out)
}

// GET /api/logos/{id}: one logo, with which of its versions are an administrator's own.
func (s *Server) handleLogoGet(w http.ResponseWriter, r *http.Request) {
	g, ok := s.logoFromPath(w, r)
	if !ok {
		return
	}
	writeJSON(w, 200, s.logos().WithOwn(g))
}

// PUT /api/logos/{id}/drawing {draw, cut}: how its white and dark versions are drawn
// (library.DrawAuto and the rest), drawn again at once.
func (s *Server) handleLogoDrawing(w http.ResponseWriter, r *http.Request) {
	g, ok := s.logoFromPath(w, r)
	if !ok {
		return
	}
	var b struct {
		Draw string `json:"draw"`
		Cut  int    `json:"cut"`
	}
	if err := readJSON(r, &b); err != nil {
		writeErr(w, 400, err.Error())
		return
	}
	out, err := s.logos().SetDrawing(r.Context(), g, b.Draw, b.Cut)
	if err != nil {
		writeErr(w, 400, err.Error())
		return
	}
	writeJSON(w, 200, out)
}

// PUT /api/logos/{id}/own/{variant}, with the picture as the body: an administrator's own
// white or dark version, in place of the drawn one.
func (s *Server) handleLogoOwn(w http.ResponseWriter, r *http.Request) {
	g, ok := s.logoFromPath(w, r)
	if !ok {
		return
	}
	body, err := io.ReadAll(http.MaxBytesReader(w, r.Body, 8<<20))
	if err != nil {
		writeErr(w, 413, "the picture is too big: the limit is 8 MB")
		return
	}
	out, err := s.logos().SetOwnVariant(r.Context(), g, r.PathValue("variant"), body)
	if err != nil {
		writeErr(w, 400, err.Error())
		return
	}
	writeJSON(w, 200, out)
}

// DELETE /api/logos/{id}/own/{variant}: back to the drawn version.
func (s *Server) handleLogoOwnRemove(w http.ResponseWriter, r *http.Request) {
	g, ok := s.logoFromPath(w, r)
	if !ok {
		return
	}
	out, err := s.logos().RemoveOwnVariant(r.Context(), g, r.PathValue("variant"))
	if err != nil {
		writeErr(w, 400, err.Error())
		return
	}
	writeJSON(w, 200, out)
}

func (s *Server) logoFromPath(w http.ResponseWriter, r *http.Request) (*library.Logo, bool) {
	id, err := strconv.ParseInt(r.PathValue("id"), 10, 64)
	if err != nil {
		writeErr(w, 400, "bad id")
		return nil, false
	}
	g, err := s.Store.LogoByID(r.Context(), id)
	if err != nil {
		writeErr(w, 404, "no such logo")
		return nil, false
	}
	return g, true
}

// GET /api/brands?library=&kind=studio|network: the studios or networks of a library.
func (s *Server) handleBrands(w http.ResponseWriter, r *http.Request) {
	kind := r.URL.Query().Get("kind")
	if kind != library.LogoStudio && kind != library.LogoNetwork {
		writeErr(w, 400, "kind must be studio or network")
		return
	}
	out, err := s.Store.Brands(r.Context(), int64(qInt(r, "library", 0)), kind, s.access(r))
	if err != nil {
		writeErr(w, 500, err.Error())
		return
	}
	writeJSON(w, 200, map[string]any{"brands": out})
}
