// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"errors"
	"fmt"
	"net/http"
	"os"
	"path/filepath"
	"strconv"
	"strings"

	"github.com/wittywilla/wittymediaserver/internal/library"
	"github.com/wittywilla/wittymediaserver/internal/mediaextras"
)

// Media extras: the separated parts of a song (stems). What's found is worked out by
// internal/mediaextras; these routes check who's asking and open files only through the
// library's own checks.

func (s *Server) mediaExtrasRoutes(m *http.ServeMux) {
	a := s.requireUser
}

// extrasItem is the item of a request, if the account may see it.
func (s *Server) extrasItem(w http.ResponseWriter, r *http.Request) *library.Item {
	id, ok := pathInt(r, "id")
	if !ok {
		writeErr(w, 400, "bad id")
		return nil
	}
	it, err := s.visibleItem(r, id)
	if err != nil {
		writeErr(w, 404, "not found")
		return nil
	}
	return it
}

// extrasDir is where uploads for an item are kept: in the server's images folder, never
// beside the media.
func (s *Server) extrasRoot() string { return filepath.Join(s.Cfg.ImagesDir, mediaextras.DirName) }

// localFileItem says an item is a file in a library folder (not a web address
// or a stream), whose folder can hold files that go with it.
func localFileItem(it *library.Item) bool {
	return it.Path != "" && !isWeb(it.Path) && filepath.IsAbs(it.Path)
}

// extraFile is a file found for an item: either uploaded (in the server's folder) or
// beside the media (opened only through the library's checks).
type extraFile struct {
	path    string
	source  string // upload, sidecar, metadata-folder
	library bool   // opened through the library
}

func (s *Server) openExtra(ctx context.Context, f extraFile) (*os.File, os.FileInfo, error) {
	if f.library {
		return s.Store.OpenLibraryFile(ctx, f.path)
	}
	return mediaextras.OpenPlain(f.path)
}

// serveExtra sends a found file with byte ranges, an ETag and a cache lifetime.
func (s *Server) serveExtra(w http.ResponseWriter, r *http.Request, f extraFile, mime string) {
	fh, st, err := s.openExtra(r.Context(), f)
	if err != nil {
		writeErr(w, 404, "not found")
		return
	}
	defer fh.Close()
	h := w.Header()
	h.Set("Content-Type", mime)
	h.Set("Content-Security-Policy", "default-src 'none'; sandbox")
	h.Set("Cache-Control", "private, max-age=86400")
	h.Set("ETag", extraETag(st))
	http.ServeContent(s.capWriter(w, r), r, "", st.ModTime(), fh)
}

func extraETag(st os.FileInfo) string {
	return `"x` + strconv.FormatInt(st.Size(), 36) + "-" + strconv.FormatInt(st.ModTime().UnixNano(), 36) + `"`
}

// uploadErr answers a refused upload.
func uploadErr(w http.ResponseWriter, err error, what string, max int64) {
	var mb *http.MaxBytesError
	switch {
	case errors.Is(err, mediaextras.ErrTooBig) || errors.As(err, &mb):
		writeErr(w, 413, fmt.Sprintf("that file is too big: the limit for %s is %d MB", what, max>>20))
	case errors.Is(err, mediaextras.ErrBadType):
		writeErr(w, 415, "that isn't a kind of file "+what+" can be")
	case errors.Is(err, mediaextras.ErrBadName):
		writeErr(w, 400, err.Error())
	default:
		writeErr(w, 500, "couldn't keep the file: "+err.Error())
	}
}

// removeOthers takes away an upload's other kinds once a new one is in place.
func (s *Server) removeOthers(rel string, exts []string, keep string) {
	for _, ext := range exts {
		if p := filepath.Join(s.extrasRoot(), filepath.FromSlash(rel)+ext); p != keep {
			_, _ = mediaextras.RemoveMatching(s.extrasRoot(), rel, []string{ext})
		}
	}
}

		return
	}
	writeJSON(w, 200, map[string]any{"ok": true})
}

// mediaUploadPath: stem uploads are bigger than the usual limit, and set their
// own once they know an administrator is asking.
func mediaUploadPath(p string) bool {
	if rest, ok := strings.CutPrefix(p, apiPrefix); ok {
		p = "/api/" + rest
	}
	rest, ok := strings.CutPrefix(p, "/api/media/")
	if !ok {
		return false
	}
	_, tail, ok := strings.Cut(rest, "/")
	// Not the two that start a job: those take a small JSON body or none.
	return ok && strings.HasPrefix(tail, "stems/")
}
