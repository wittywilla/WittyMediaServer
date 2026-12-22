// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package library

import (
	"bytes"
	"context"
	"encoding/xml"
	"errors"
	"fmt"
	"github.com/wittywilla/wittymediaserver/internal/mediatypes"
	"io"
	"log/slog"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"time"
)

// Metadata is saved next to the media in the standard NFO/artwork layout that
// other media software reads, so a library can move between servers:
//
//	Movie in its own folder:    movie folder/<name>.nfo, poster.jpg, fanart.jpg
//	Movies sharing a folder:    <name>.nfo, <name>-poster.jpg, <name>-fanart.jpg
//	VIDEO_TS folder:            <folder>/movie.nfo, poster.jpg, fanart.jpg
//	TV show:                    <show>/tvshow.nfo, poster.jpg, fanart.jpg, seasonNN-poster.jpg
//	Episode:                    <name>.nfo (episodedetails), <name>-thumb.jpg
//
// NFOs we did not write are kept as <name>.nfo.bak before being replaced.

const nfoMarker = "<!-- written by WittyMediaServer -->"

// ArtPaths returns where an item's poster, backdrop and NFO live.
func ArtPaths(it *Item) (poster, backdrop, nfo string) {
	dir := filepath.Dir(it.Path)
	if it.Kind == "game" {
		// A folder of games has no one game to call its poster.jpg after.
		base := gameBaseName(filepath.Base(it.Path))
		return filepath.Join(dir, base+"-poster.jpg"), filepath.Join(dir, base+"-fanart.jpg"), filepath.Join(dir, base+".nfo")
	}
	base := strings.TrimSuffix(filepath.Base(it.Path), filepath.Ext(it.Path))
	nfo = filepath.Join(dir, base+".nfo")
	if it.ShowID != nil {
		return filepath.Join(dir, base+"-thumb.jpg"), "", nfo
	}
	if soleMedia(dir, it.Path) {
		return filepath.Join(dir, "poster.jpg"), filepath.Join(dir, "fanart.jpg"), nfo
	}
	return filepath.Join(dir, base+"-poster.jpg"), filepath.Join(dir, base+"-fanart.jpg"), nfo
}

// Endings an archived game has that are more than the last extension, and what
// marks the first part of a split RAR.
var (
	gameArchiveSuffixes = []string{".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".7z.001"}
	firstPartRe         = regexp.MustCompile(`(?i)\.part0*1\.rar$`)
)

// gameBaseName is a game file's name without its ending: "Game (USA).tar.gz",
// "Game (USA).part1.rar" and "Game (USA).7z" are all "Game (USA)".
func gameBaseName(name string) string {
	low := strings.ToLower(name)
	for _, s := range gameArchiveSuffixes {
		if strings.HasSuffix(low, s) {
			return name[:len(name)-len(s)]
		}
	}
	if at := firstPartRe.FindStringIndex(name); at != nil {
		return name[:at[0]]
	}
	return strings.TrimSuffix(name, filepath.Ext(name))
}

// soleMedia reports whether p is the only video/disc file in dir.
func soleMedia(dir, p string) bool {
	entries, err := os.ReadDir(dir)
	if err != nil {
		return false
	}
	for _, e := range entries {
		if e.IsDir() || strings.EqualFold(filepath.Join(dir, e.Name()), p) {
			continue
		}
		if mediatypes.IsVideo(e.Name()) || mediatypes.IsDiscImage(e.Name()) {
			return false
		}
	}
	return true
}

// LoadImage reads an artwork reference: a URL, a "cache:" name or a path.
// References can come from sidecar files anyone with access to a media folder
// wrote, and what is read here gets saved beside the media, so it only ever
// reads pictures: from the internet, the artwork cache or a library folder.
func (s *Scanner) LoadImage(ctx context.Context, ref string) ([]byte, error) {
	var b []byte
	var err error
	switch {
	case ref == "":
		return nil, errors.New("no image")
	case strings.HasPrefix(ref, "cache:"):
		name := strings.TrimPrefix(ref, "cache:")
		if name == "" || name != filepath.Base(name) || strings.ContainsAny(name, `/\:`) {
			return nil, errors.New("not an artwork name")
		}
		b, err = readPlain(filepath.Join(s.ImagesDir, name))
	case isRemote(ref):
		b, err = fetchPicture(ctx, ref)
	default:
		f, st, oerr := s.Store.OpenLibraryFile(ctx, ref)
		if oerr != nil {
			return nil, errors.New("artwork outside the libraries")
		}
		defer f.Close()
		if st.Size() > maxPictureRead { // the same limit as a download
			return nil, errors.New("image too large")
		}
		b, err = io.ReadAll(io.LimitReader(f, maxPictureRead))
	}
	if err != nil {
		return nil, err
	}
	if !isPicture(b) {
		return nil, errors.New("not a picture")
	}
	return b, nil
}

// fetchPicture downloads an image from the internet.
func fetchPicture(ctx context.Context, ref string) ([]byte, error) {
	cctx, cancel := context.WithTimeout(ctx, 30*time.Second)
	defer cancel()
	req, err := http.NewRequestWithContext(cctx, "GET", ref, nil)
	if err != nil {
		return nil, err
	}
	res, err := SafeClient.Do(req)
	if err != nil {
		return nil, err
	}
	defer res.Body.Close()
	if res.StatusCode != 200 {
		return nil, fmt.Errorf("image fetch: %s", res.Status)
	}
	return io.ReadAll(io.LimitReader(res.Body, maxPictureRead))
}

// maxPictureRead is the largest picture read to be stored.
const maxPictureRead = 20 << 20

// writeArt stores image bytes at dst (unless dst already is the source).
func (s *Scanner) writeArt(ctx context.Context, ref, dst string) error {
	if dst == "" || ref == "" || filepath.Clean(ref) == filepath.Clean(dst) {
		return nil
	}
	b, err := s.LoadImage(ctx, ref)
	if err != nil {
		return err
	}
	if err := writeBeside(dst, b, s.Store.Roots(ctx)); err != nil {
		return err
	}
	s.Store.savedBeside(ctx, dst)
	return nil
}

// writeNFO replaces a file beside the media in one step, so a crash or a full
// disk can't leave someone's NFO cut short.
func writeNFO(path string, doc any, roots []string) error {
	if old, err := readPlain(path); err == nil && !bytes.Contains(old, []byte(nfoMarker)) {
		if _, err := os.Lstat(path + ".bak"); os.IsNotExist(err) {
			// Saving goes on regardless, so their own file is about to go.
			if err := writeBeside(path+".bak", old, roots); err != nil {
				slog.Default().Warn("could not keep a copy of an NFO before replacing it", "cat", "library", "file", path, "err", err)
			}
		}
	}
	b, err := xml.MarshalIndent(doc, "", "  ")
	if err != nil {
		return err
	}
	out := []byte(xml.Header + nfoMarker + "\n")
	out = append(out, b...)
	out = append(out, '\n')
	return writeBeside(path, out, roots)
}

// nfoIsOurs: this server wrote this NFO, so it holds what a match said, not what a person typed.
func nfoIsOurs(path string) bool {
	b, err := readPlain(path)
	return err == nil && bytes.Contains(b, []byte(nfoMarker))
}

type nfoUniqueID struct {
	Type    string `xml:"type,attr"`
	Default bool   `xml:"default,attr,omitempty"`
	ID      string `xml:",chardata"`
}

type nfoMovieOut struct {
	XMLName   xml.Name      `xml:"movie"`
	Title     string        `xml:"title"`
	SortTitle string        `xml:"sorttitle,omitempty"`
	Year      int           `xml:"year,omitempty"`
	Plot      string        `xml:"plot,omitempty"`
	Tagline   string        `xml:"tagline,omitempty"`
	Runtime   int           `xml:"runtime,omitempty"`
	MPAA      string        `xml:"mpaa,omitempty"`
	Rating    float64       `xml:"rating,omitempty"`
	Genres    []string      `xml:"genre"`
	Studio    string        `xml:"studio,omitempty"`
	UniqueIDs []nfoUniqueID `xml:"uniqueid"`
	Thumb     string        `xml:"thumb,omitempty"`
	Fanart    *struct {
		Thumb string `xml:"thumb"`
	} `xml:"fanart,omitempty"`
	nfoCrewOut
	Actors []nfoActorOut `xml:"actor"`
}

type nfoEpisodeOut struct {
	XMLName   xml.Name      `xml:"episodedetails"`
	Title     string        `xml:"title"`
	ShowTitle string        `xml:"showtitle,omitempty"`
	Season    int           `xml:"season"`
	Episode   int           `xml:"episode"`
	Plot      string        `xml:"plot,omitempty"`
	Aired     string        `xml:"aired,omitempty"`
	Runtime   int           `xml:"runtime,omitempty"`
	Rating    float64       `xml:"rating,omitempty"`
	UniqueIDs []nfoUniqueID `xml:"uniqueid"`
	nfoCrewOut
	Actors []nfoActorOut `xml:"actor"`
}

type nfoShowOut struct {
	XMLName      xml.Name      `xml:"tvshow"`
	Title        string        `xml:"title"`
	SortTitle    string        `xml:"sorttitle,omitempty"`
	Year         int           `xml:"year,omitempty"`
	Plot         string        `xml:"plot,omitempty"`
	MPAA         string        `xml:"mpaa,omitempty"`
	Rating       float64       `xml:"rating,omitempty"`
	Genres       []string      `xml:"genre"`
	Studio       string        `xml:"studio,omitempty"`
	Status       string        `xml:"status,omitempty"`
	UniqueIDs    []nfoUniqueID `xml:"uniqueid"`
	TVDBIDCompat string        `xml:"tvdbid,omitempty"`
	nfoCrewOut
	Actors []nfoActorOut `xml:"actor"`
}

func deref(p *int) int {
	if p == nil {
		return 0
	}
	return *p
}

func derefF(p *float64) float64 {
	if p == nil {
		return 0
	}
	return *p
}

// SaveItemMetadata writes the item's NFO and artwork beside it. Artwork is
// copied to the standard names and the item is pointed at the local files,
// so other servers (and a rescan) see the same pictures.
func (s *Scanner) SaveItemMetadata(ctx context.Context, it *Item) error {
	if s.Store.libraryReadOnly(ctx, it.LibraryID) {
		return nil
	}
	posterPath, backdropPath, nfoPath := ArtPaths(it)
	var errs []error
	if it.Poster != "" && !IsMadePoster(it.Poster) {
		if err := s.writeArt(ctx, it.Poster, posterPath); err != nil {
			errs = append(errs, err)
		} else {
			it.Poster = posterPath
		}
	}
	if backdropPath != "" && it.Backdrop != "" {
		if err := s.writeArt(ctx, it.Backdrop, backdropPath); err != nil {
			errs = append(errs, err)
		} else {
			it.Backdrop = backdropPath
		}
	}
	var ids []nfoUniqueID
	if it.ProviderID != "" && it.Provider != "" {
		ids = append(ids, nfoUniqueID{Type: it.Provider, Default: true, ID: it.ProviderID})
	}
	actors, crew, err := s.Store.nfoPeopleOfItem(ctx, it)
	if err != nil {
		errs = append(errs, err) // the rest is still worth writing
	}
	var doc any
	if it.ShowID != nil {
		doc = nfoEpisodeOut{Title: it.Title, ShowTitle: it.ShowTitle, Season: deref(it.Season), Episode: deref(it.Episode),
			Plot: it.Overview, Aired: it.Aired, Runtime: int(it.RuntimeSec / 60), Rating: derefF(it.Rating), UniqueIDs: ids, nfoCrewOut: crew, Actors: actors}
	} else {
		m := nfoMovieOut{Title: it.Title, Year: deref(it.Year), Plot: it.Overview, Tagline: it.Tagline, Runtime: int(it.RuntimeSec / 60),
			MPAA: it.ContentRating, Rating: derefF(it.Rating), Genres: it.Genres, Studio: it.Studio, UniqueIDs: ids, nfoCrewOut: crew, Actors: actors}
		if it.SortTitle != "" && it.SortTitle != it.Title {
			m.SortTitle = it.SortTitle
		}
		if isRemote(it.Poster) {
			m.Thumb = it.Poster
		}
		doc = m
	}
	if err := writeNFO(nfoPath, doc, s.Store.Roots(ctx)); err != nil {
		errs = append(errs, err)
	} else {
		s.Store.savedBeside(ctx, nfoPath)
	}
	return errors.Join(errs...)
}

// SaveShowMetadata writes tvshow.nfo and show/season artwork into the show folder.
func (s *Scanner) SaveShowMetadata(ctx context.Context, sh *Show) error {
	if s.Store.libraryReadOnly(ctx, sh.LibraryID) {
		return nil
	}
	var errs []error
	if sh.Poster != "" {
		dst := filepath.Join(sh.Path, "poster.jpg")
		if err := s.writeArt(ctx, sh.Poster, dst); err != nil {
			errs = append(errs, err)
		} else {
			sh.Poster = dst
		}
	}
	if sh.Backdrop != "" {
		dst := filepath.Join(sh.Path, "fanart.jpg")
		if err := s.writeArt(ctx, sh.Backdrop, dst); err != nil {
			errs = append(errs, err)
		} else {
			sh.Backdrop = dst
		}
	}
	if seasons, err := s.Store.Seasons(ctx, sh.ID, 0, nil); err == nil {
		for _, se := range seasons {
			if se.Poster == "" {
				continue
			}
			name := fmt.Sprintf("season%02d-poster.jpg", se.Number)
			if se.Number == 0 {
				name = "season-specials-poster.jpg"
			}
			dst := filepath.Join(sh.Path, name)
			if err := s.writeArt(ctx, se.Poster, dst); err == nil {
				_ = s.Store.SetSeasonPoster(ctx, sh.ID, se.Number, dst, true)
			}
		}
	}
	actors, crew, err := s.Store.nfoPeopleOfShow(ctx, sh)
	if err != nil {
		errs = append(errs, err)
	}
	doc := nfoShowOut{Title: sh.Title, Year: deref(sh.Year), Plot: sh.Overview, MPAA: sh.ContentRating, Rating: derefF(sh.Rating),
		Genres: sh.Genres, Studio: sh.Network, Status: sh.Status, nfoCrewOut: crew, Actors: actors}
	if sh.SortTitle != "" && sh.SortTitle != sh.Title {
		doc.SortTitle = sh.SortTitle
	}
	if sh.Provider != "" && sh.ProviderID != "" {
		doc.UniqueIDs = []nfoUniqueID{{Type: sh.Provider, Default: true, ID: sh.ProviderID}}
		if sh.Provider == "tvdb" {
			doc.TVDBIDCompat = sh.ProviderID
		}
	}
	if err := writeNFO(filepath.Join(sh.Path, "tvshow.nfo"), doc, s.Store.Roots(ctx)); err != nil {
		errs = append(errs, err)
	} else {
		s.Store.savedBeside(ctx, filepath.Join(sh.Path, "tvshow.nfo"))
	}
	return errors.Join(errs...)
}

// saveOnScan writes metadata for newly indexed items when enabled and the
// item has no NFO yet (existing NFOs are the user's and are never touched
// by a scan).
func (s *Scanner) saveOnScan(ctx context.Context, it *Item) {
	if s.SaveMeta == nil || !s.SaveMeta() {
		return
	}
	_, _, nfo := ArtPaths(it)
	if _, err := os.Stat(nfo); err == nil {
		return
	}
	if err := s.SaveItemMetadata(ctx, it); err != nil {
		s.minorFailure(ctx, "could not save metadata beside the media", err, "file", it.Path)
	}
}

func (s *Scanner) saveShowOnScan(ctx context.Context, sh *Show) {
	if s.SaveMeta == nil || !s.SaveMeta() {
		return
	}
	if _, err := os.Stat(filepath.Join(sh.Path, "tvshow.nfo")); err == nil {
		return
	}
	if err := s.SaveShowMetadata(ctx, sh); err != nil {
		s.minorFailure(ctx, "could not save metadata beside the media", err, "dir", sh.Path)
	}
	_ = s.Store.UpsertShow(ctx, sh)
}
