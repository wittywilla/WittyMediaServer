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
	m.Handle("GET /api/media/{id}/stems", a(s.handleStems))
	m.Handle("GET /api/media/{id}/stems/{stem}", a(s.handleStemFile))
	m.Handle("PUT /api/media/{id}/stems/{stem}", s.requireAdmin(s.handleStemUpload))
	m.Handle("DELETE /api/media/{id}/stems/{stem}", s.requireAdmin(s.handleStemDelete))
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

// ------------------------------------------------------------------ stems

// stemView is one stem as listed.
type stemView struct {
	Name       string `json:"name"`
	URL        string `json:"url"`
	MIME       string `json:"mime"`
	Size       int64  `json:"size"`
	Multitrack bool   `json:"multitrack,omitempty"`
	Source     string `json:"source"`
	// Approximate: FFmpeg's centre-channel removal, not a real stem.
	Approximate bool `json:"approximate,omitempty"`
}

// stemsOf lists an item's stems. Those beside the media count only if they're inside a
// library once links are followed.
func (s *Server) stemsOf(ctx context.Context, it *library.Item) []mediaextras.Stem {
	if it.Kind != "audio" {
		return nil
	}
	mediaPath := it.Path
	if !localFileItem(it) {
		mediaPath = filepath.Join(string(filepath.Separator), "nowhere", "x")
	}
	var out []mediaextras.Stem
	uploads := filepath.Join(s.extrasRoot(), mediaextras.Key(it.ID, it.Path))
	separated := mediaextras.Separated(filepath.Join(uploads, "stems"))
	real := false
	for _, st := range mediaextras.FindStems(mediaPath, uploads) {
		if !st.Uploaded && (!localFileItem(it) || !s.Store.LibraryFile(ctx, st.Path)) {
			continue
		}
		if st.Uploaded && separated[st.Name] {
			st.Source = "separated"
		}
		if st.Name == "instrumental" {
			real = true
		}
		out = append(out, st)
	}
	// The approximate instrumental stands in only while there is no real one.
	if p := filepath.Join(uploads, mediaextras.ApproxDir, "instrumental"+mediaextras.ApproxExt); !real {
		if fi, err := os.Lstat(p); err == nil && fi.Mode().IsRegular() {
			st := mediaextras.Stem{Name: "instrumental", Path: p, Size: fi.Size(), MIME: mediaextras.StemMIME(p), Source: "approximate", Approximate: true, Uploaded: true}
			out = append([]mediaextras.Stem{st}, out...)
		}
	}
	return out
}

func stemViews(it *library.Item, stems []mediaextras.Stem, token string) []stemView {
	out := []stemView{}
	for _, st := range stems {
		out = append(out, stemView{Name: st.Name, URL: withStream(fmt.Sprintf("/api/media/%d/stems/%s", it.ID, st.Name), token), MIME: st.MIME, Size: st.Size, Multitrack: st.Multitrack, Source: st.Source, Approximate: st.Approximate})
	}
	return out
}

// GET /api/media/{id}/stems
func (s *Server) handleStems(w http.ResponseWriter, r *http.Request) {
	it := s.extrasItem(w, r)
	if it == nil {
		return
	}
	writeJSON(w, 200, map[string]any{"stems": stemViews(it, s.stemsOf(r.Context(), it), ""), "names": mediaextras.StemNames})
}

// GET /api/media/{id}/stems/{stem}: one stem, with byte ranges.
func (s *Server) handleStemFile(w http.ResponseWriter, r *http.Request) {
	it := s.extrasItem(w, r)
	if it == nil {
		return
	}
	dir := filepath.Join(s.extrasRoot(), mediaextras.Key(it.ID, it.Path))
	// "full" is the whole song, for blending against an instrumental (see api_karaoke_auto.go).
	if r.PathValue("stem") == mediaextras.ApproxFull {
		if f, mime, _, ok := s.karaokeFull(r.Context(), it); ok {
			mediaextras.TouchKaraoke(dir)
			s.serveExtra(w, r, f, mime)
			return
		}
		writeErr(w, 404, "no such stem")
		return
	}
	name := mediaextras.StemName(r.PathValue("stem"))
	if name == "" {
		writeErr(w, 404, "no such stem")
		return
	}
	for _, st := range s.stemsOf(r.Context(), it) {
		if st.Name == name {
			if st.Uploaded {
				mediaextras.TouchKaraoke(dir)
			}
			s.serveExtra(w, r, extraFile{path: st.Path, source: st.Source, library: !st.Uploaded}, st.MIME)
			return
		}
	}
	writeErr(w, 404, "no such stem")
}

// PUT /api/media/{id}/stems/{stem}: an audio file as the body. multitrack takes a
// Native Instruments .stem.mp4.
func (s *Server) handleStemUpload(w http.ResponseWriter, r *http.Request) {
	it := s.extrasItem(w, r)
	if it == nil {
		return
	}
	name := mediaextras.StemName(r.PathValue("stem"))
	if name == "" {
		writeErr(w, 400, "a stem is one of: "+strings.Join(mediaextras.StemNames, ", ")+", or multitrack")
		return
	}
	if it.Kind != "audio" {
		writeErr(w, 400, "only songs have stems")
		return
	}
	check, exts, rel := mediaextras.AudioExt, mediaextras.StemExts, mediaextras.Key(it.ID, it.Path)+"/stems/"+name
	if name == mediaextras.Multitrack {
		check, exts, rel = mediaextras.MultitrackExt, []string{".mp4"}, mediaextras.Key(it.ID, it.Path)+"/stems/"+name+".stem"
	}
	dst, size, err := mediaextras.SaveUpload(s.extrasRoot(), rel, http.MaxBytesReader(w, r.Body, mediaextras.MaxStem), mediaextras.MaxStem, check)
	if err != nil {
		uploadErr(w, err, "a stem", mediaextras.MaxStem)
		return
	}
	s.removeOthers(rel, exts, dst)
	s.forgetSeparated(filepath.Dir(dst), name)
	s.Log.InfoContext(r.Context(), "stem uploaded", "cat", "extras", "item", it.ID, "stem", name, "bytes", size)
	writeJSON(w, 200, map[string]any{"ok": true, "name": name, "size": size, "mime": mediaextras.StemMIME(dst)})
}

// forgetSeparated takes a part off the list of those a separator made: an upload has
// replaced it.
func (s *Server) forgetSeparated(stemsDir, name string) {
	list := mediaextras.Separated(stemsDir)
	if !list[name] {
		return
	}
	delete(list, name)
	names := make([]string, 0, len(list))
	for k := range list {
		names = append(names, k)
	}
	if err := os.WriteFile(filepath.Join(stemsDir, mediaextras.SeparatedList), []byte(strings.Join(names, "\n")+"\n"), 0o644); err != nil {
		s.Log.Warn("could not save the list of separated stems", "cat", "extras", "dir", stemsDir, "err", err)
	}
}

// DELETE /api/media/{id}/stems/{stem}: forgets an uploaded stem.
func (s *Server) handleStemDelete(w http.ResponseWriter, r *http.Request) {
	it := s.extrasItem(w, r)
	if it == nil {
		return
	}
	name := mediaextras.StemName(r.PathValue("stem"))
	if name == "" {
		writeErr(w, 400, "no such stem")
		return
	}
	rel, exts := mediaextras.Key(it.ID, it.Path)+"/stems/"+name, mediaextras.StemExts
	if name == mediaextras.Multitrack {
		rel, exts = rel+".stem", []string{".mp4"}
	}
	found, err := mediaextras.RemoveMatching(s.extrasRoot(), rel, exts)
	if err != nil {
		writeErr(w, 500, err.Error())
		return
	}
	if !found {
		writeErr(w, 404, "there's no uploaded stem by that name: one beside the song is removed from the folder itself")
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
