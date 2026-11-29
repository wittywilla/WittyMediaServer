// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package library

import (
	"cmp"
	"context"
	"crypto/sha1"
	"encoding/hex"
	"errors"
	"image"
	"io"
	"io/fs"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	wittycd "github.com/wittywilla/wittymediaserver/internal/cd"
	"github.com/wittywilla/wittymediaserver/internal/ffmpeg"
	"github.com/wittywilla/wittymediaserver/internal/mediatypes"
	"github.com/wittywilla/wittymediaserver/internal/midi"
)

// Music, audiobooks and podcasts: audio files are indexed from their tags
// (falling back to folder and file names), with cover art from the folder
// or the picture embedded in the file. Audiobooks use the album tag (or the
// folder) as the book and the artist as the author.

// IsAudioLibrary reports whether a library type holds audio files.
func IsAudioLibrary(t string) bool { return t == "music" || t == "audiobooks" || t == "podcasts" }

func discoverAudio(root string, step walkStep) ([]candidate, error) {
	var out, sheets, raw []candidate
	var bad unreadable
	var unnamed sniffBudget
	err := filepath.WalkDir(root, func(p string, d fs.DirEntry, err error) error {
		if err := step.next(); err != nil {
			return err
		}
		if err != nil {
			bad.note(p, err)
			return nil // unreadable folders are skipped, not fatal
		}
		name := d.Name()
		if d.IsDir() {
			if p != root && (strings.HasPrefix(name, ".") || strings.HasPrefix(name, "$") || strings.EqualFold(name, "@eaDir")) {
				return filepath.SkipDir
			}
			return nil
		}
		if wittycd.IsImageName(name) && !strings.HasPrefix(name, "._") {
			if st, err := d.Info(); err == nil && mediaEntry(root, p, d) {
				sheets = append(sheets, candidate{path: p, kind: CDKind, size: st.Size(), mtime: st.ModTime().Unix()})
			}
			return nil
		}
		if wittycd.MayBeRaw(name) && !strings.HasPrefix(name, "._") {
			if st, err := d.Info(); err == nil && st.Size()%wittycd.SectorBytes == 0 && mediaEntry(root, p, d) {
				raw = append(raw, candidate{path: p, kind: CDKind, size: st.Size(), mtime: st.ModTime().Unix()})
			}
			return nil
		}
		if strings.HasPrefix(name, "._") {
			return nil
		}
		st, err := d.Info()
		if err != nil || !mediaEntry(root, p, d) {
			return nil
		}
		if mediatypes.IsPlaylist(name) {
			out = append(out, candidate{path: p, kind: playlistKind, size: st.Size(), mtime: st.ModTime().Unix()})
			return nil
		}
		format := ""
		if !mediatypes.IsAudio(name) || !nameHolds(p, name, mediatypes.Audio) {
			f := unnamed.sniff(p, name, st.Size(), mediatypes.Audio)
			if f == nil {
				return nil
			}
			format = f.ID
		}
		out = append(out, candidate{path: p, kind: "audio", size: st.Size(), mtime: st.ModTime().Unix(), format: format})
		return nil
	})
	// CD images, and what their sheets take out of the list of songs.
	images, claimed := cdCandidates(sheets)
	out = dropClaimed(out, claimed, images)
	raw = dropClaimed(raw, claimed, images)
	return append(append(out, images...), raw...), bad.with(err)
}

// tag reads a tag case-insensitively from the format, then the audio stream.
func tag(tags []map[string]string, keys ...string) string {
	for _, m := range tags {
		for k, v := range m {
			for _, want := range keys {
				if strings.EqualFold(k, want) && strings.TrimSpace(v) != "" {
					return strings.TrimSpace(v)
				}
			}
		}
	}
	return ""
}

// advisoryTag reads a song's parental advisory, as a content rating parental controls know:
// "Explicit", "Clean", or "" when the file doesn't say. Tagging tools write it as
// ITUNESADVISORY (ID3 and Vorbis comments: 1 explicit, 2 clean), and an MP4 file's rtng atom
// comes from FFmpeg as "rating" (1 or 4 explicit, 2 clean). Elsewhere "rating" is often a
// star rating, so it is only read from MP4 files.
func advisoryTag(tags []map[string]string, path string) string {
	v := tag(tags, "itunesadvisory", "itunes_advisory", "explicit")
	if v == "" {
		switch strings.ToLower(filepath.Ext(path)) {
		case ".m4a", ".m4b", ".mp4", ".m4p", ".aac", ".alac":
			v = tag(tags, "rating")
		}
	}
	if v == "" {
		v = tag(tags, "contentrating", "content_rating")
	}
	switch strings.ToLower(strings.TrimSpace(v)) {
	case "1", "4", "explicit", "e", "true", "yes":
		return "Explicit"
	case "2", "clean", "c":
		return "Clean"
	}
	return ""
}

// num parses "3", "03" or "3/12".
func num(v string) *int {
	if i := strings.IndexByte(v, '/'); i >= 0 {
		v = v[:i]
	}
	n, err := strconv.Atoi(strings.TrimSpace(v))
	if err != nil || n <= 0 {
		return nil
	}
	return &n
}

// "01 - Title", "1. Title", "01 Title" -> track 1, "Title".
var trackPrefixRe = regexp.MustCompile(`^(\d{1,3})(?:[ ._-]+|\.\s*)(.+)$`)

func (s *Scanner) indexAudio(ctx context.Context, lib *Library, c candidate, covers map[string]string) error {
	if k := c.unchanged(); k != nil {
		if k.missing {
			return s.Store.restore(ctx, k.id)
		}
		if k.hasPoster && (k.hasDiscNo || !mayHaveDisc(c.path)) {
			return nil // unchanged
		}
	}
	existing, err := s.Store.itemByPath(ctx, lib.ID, c.path)
	if err == nil && c.same(existing, c.mtime) {
		if existing.Missing {
			return s.Store.restore(ctx, existing.ID)
		}
		// Unchanged, but scanned before a disc number was read from names or a release's
		// picture was taken as its album's cover (0.8.1-alpha): those, without reading the file.
		if existing.DiscNo == nil {
			s.fillDiscNo(ctx, existing)
		}
		if existing.Poster == "" {
			key := filepath.Dir(c.path) + "|" + existing.Album
			cover, seen := covers[key]
			if !seen {
				cover = albumCover(filepath.Dir(c.path))
				covers[key] = cover
			}
			if cover != "" {
				if err := s.Store.setPoster(ctx, existing.ID, cover); err != nil {
					s.Log.WarnContext(ctx, "could not save a poster", "file", c.path, "err", err)
				}
			}
		}
		return nil
	}
	it := &Item{LibraryID: lib.ID, Kind: "audio", Path: c.path, SizeBytes: c.size, MTime: c.mtime}
	if existing != nil {
		it.ID, it.AddedAt = existing.ID, existing.AddedAt
	}
	dir := filepath.Dir(c.path)
	base := strings.TrimSuffix(filepath.Base(c.path), filepath.Ext(c.path))

	if isMIDI(c) {
		// FFmpeg doesn't read MIDI: its length and names come from the notes themselves.
		if info, err := midi.ReadFile(c.path); err == nil {
			it.RuntimeSec, it.Title = info.Seconds, info.Title
		} else {
			s.minorFailure(ctx, "could not read a file's details", err, "file", c.path)
		}
		it.Container, it.VideoCodec = "midi", "midi"
	}
	pctx, cancel := context.WithTimeout(ctx, 30*time.Second)
	var p *ffmpeg.Probe
	perr := errNoProbe
	if !isMIDI(c) {
		p, perr = s.Tools.ProbeFile(pctx, c.path)
	}
	cancel()
	embeddedArt := false
	if perr == nil {
		it.RuntimeSec = p.Duration()
		if it.RuntimeSec <= 0 {
			// A bare stream, or a song that only says how long once it's been played.
			mctx, done := context.WithTimeout(ctx, 2*time.Minute)
			it.RuntimeSec = s.Tools.MeasureDuration(mctx, c.path)
			done()
		}
		it.Container = strings.Split(p.Format.FormatName, ",")[0]
		tags := []map[string]string{p.Format.Tags}
		for _, st := range p.Streams {
			switch st.CodecType {
			case "audio":
				if it.VideoCodec == "" {
					it.VideoCodec = st.CodecName // the audio codec, for the direct-play decision
					tags = append(tags, st.Tags)
				}
			case "video":
				if st.Disposition["attached_pic"] == 1 {
					embeddedArt = true
				}
			}
		}
		it.Title = tag(tags, "title")
		it.Artist = tag(tags, "artist", "author")
		it.Album = tag(tags, "album")
		it.AlbumArtist = tag(tags, "album_artist", "album artist", "albumartist")
		it.Track = num(tag(tags, "track", "tracknumber"))
		it.DiscNo = num(tag(tags, "disc", "discnumber"))
		it.Overview = tag(tags, "comment", "description", "synopsis")
		it.recIDs = recordingIDs(tags)
		if g := tag(tags, "genre"); g != "" {
			it.Genres = []string{g}
		}
		if it.ContentRating == "" {
			it.ContentRating = advisoryTag(tags, c.path) // parental controls keep explicit songs from kids
		}
		if y := tag(tags, "date", "year", "originaldate"); len(y) >= 4 {
			if n, err := strconv.Atoi(y[:4]); err == nil && n > 1000 {
				it.Year = &n
			}
		}
	}
	// Names from the folder layout when tags are missing:
	// Artist/Album/01 - Title.ext (music), Author/Book/01 Chapter.ext (books).
	if it.Title == "" {
		it.Title = base
		if m := trackPrefixRe.FindStringSubmatch(base); m != nil {
			it.Title = strings.TrimSpace(m[2])
			if it.Track == nil {
				it.Track = num(m[1])
			}
		}
	}
	if it.DiscNo == nil {
		it.DiscNo, it.Track = discFromName(base, dir, it.Track)
	}
	if it.Album == "" && !samePath(dir, lib.Paths...) {
		it.Album = filepath.Base(dir)
	}
	if it.AlbumArtist == "" {
		if it.Artist != "" {
			it.AlbumArtist = it.Artist
		} else if parent := filepath.Dir(dir); !samePath(parent, lib.Paths...) && !samePath(dir, lib.Paths...) {
			it.AlbumArtist = filepath.Base(parent)
		}
	}
	if it.Artist == "" {
		it.Artist = it.AlbumArtist
	}
	it.SortTitle = SortTitle(it.Title)

	// Cover: one per folder+album, shared by its tracks.
	key := dir + "|" + it.Album
	cover, seen := covers[key]
	if !seen {
		cover = albumCover(dir)
		if cover == "" && embeddedArt {
			h := sha1.Sum([]byte(key))
			name := "a-" + hex.EncodeToString(h[:10]) + ".jpg"
			out := filepath.Join(s.ImagesDir, name)
			if st, err := os.Stat(out); err == nil && st.Size() > 0 {
				cover = "cache:" + name
			} else {
				cctx, cancel := context.WithTimeout(ctx, 30*time.Second)
				if s.Tools.Still(cctx, ffmpeg.FileInput(c.path), 0, 600, out) == nil {
					if st, err := os.Stat(out); err == nil && st.Size() > 0 {
						cover = "cache:" + name
					}
				}
				cancel()
			}
		}
		covers[key] = cover
	}
	it.Poster = cover
	// What someone wrote in a .wittyaudio (the song's, or its album's) wins over the tags.
	s.applyInfo(ctx, it)
	if err := s.Store.upsertItem(ctx, it); err != nil {
		return err
	}
	return s.saveRecordingIDs(ctx, lib, it)
}

var errNoProbe = errors.New("not read by FFmpeg")

func isMIDI(c candidate) bool {
	if c.format != "" {
		return c.format == "midi"
	}
	f := mediatypes.Find(c.path, mediatypes.Audio)
	return f != nil && f.ID == "midi"
}

func samePath(p string, roots ...string) bool {
	for _, r := range roots {
		if strings.EqualFold(filepath.Clean(p), filepath.Clean(r)) {
			return true
		}
	}
	return false
}

var coverNameRe = regexp.MustCompile(`(?i)^(cover|folder|front|album|albumart.*|poster|artwork)\.(jpe?g|jfif|png|webp|gif|avif|bmp|tbn)$`)

// Release groups name an album's picture after the release, with a leading run of zeros
// that sorts it first ("000-artist-album-2cd-flac-2009.jpg", "00-artist-album.jpg"), or with
// "cover" or "front" in a longer name ("Album (Front).jpg"). Taken when no usual name is there,
// never a picture of the back, the disc or the booklet.
var (
	looseCoverRe = regexp.MustCompile(`(?i)^(0+ .*|.*\b(cover|front)\b.*)$`)
	notCoverRe   = regexp.MustCompile(`(?i)\b(back|rear|cd\d*|dis[ck]\d*|inlay|inside|inner|tray|booklet|label|matrix|obi|spine)\b`)
	pictureExtRe = regexp.MustCompile(`(?i)\.(jpe?g|jfif|png|webp)$`)
	nameWords    = strings.NewReplacer("_", " ", ".", " ", "-", " ", "(", " ", ")", " ", "[", " ", "]", " ")
)

type looseFile struct {
	path string
	size int64
}

// pictureWhole reads a picture to its end: a JPEG or PNG that decodes, a GIF, or one too large to
// decode here (taken on trust, as a cover by its usual name is). WebP and the rest aren't read.
func pictureWhole(path string) bool {
	f, err := os.Open(path)
	if err != nil {
		return false
	}
	defer f.Close()
	cfg, kind, err := image.DecodeConfig(f)
	if err != nil {
		return strings.EqualFold(filepath.Ext(path), ".webp") // not one Go reads: as it is
	}
	if cfg.Width*cfg.Height > maxThumbPixels {
		return true
	}
	if _, err := f.Seek(0, io.SeekStart); err != nil {
		return false
	}
	_, k, err := image.Decode(f)
	return err == nil && k == kind
}

func looseCover(name string) bool {
	if strings.HasPrefix(name, "._") || !pictureExtRe.MatchString(name) {
		return false
	}
	words := nameWords.Replace(strings.TrimSuffix(name, filepath.Ext(name)))
	return looseCoverRe.MatchString(words) && !notCoverRe.MatchString(words)
}

// A release's songs on more than one disc, when their tags don't say which: "201-artist-title.flac"
// (disc 2, track 1, its track tag 1 or none) or "2-01 Title.flac", or the folder they're in ("CD2",
// "Disc 2"). Without a disc number the album's songs sort 1, 1, 2, 2… across its discs.
var discTrackRe = regexp.MustCompile(`^([1-9])(?:(\d{2})|[-.](\d{2}))(?:[ ._-]|$)`)

// mayHaveDisc says a song's name or folder could give its disc, so an unchanged song with no
// disc number is looked at once more (fillDiscNo) instead of passed over.
func mayHaveDisc(path string) bool {
	base := strings.TrimSuffix(filepath.Base(path), filepath.Ext(path))
	return discTrackRe.MatchString(base) || discPartRe.MatchString(" "+filepath.Base(filepath.Dir(path))+" ")
}

// fillDiscNo gives a song scanned before its disc was read from names (0.8.1-alpha) its disc
// and its place on it, without reading the file again.
func (s *Scanner) fillDiscNo(ctx context.Context, it *Item) {
	base := strings.TrimSuffix(filepath.Base(it.Path), filepath.Ext(it.Path))
	d, t := discFromName(base, filepath.Dir(it.Path), it.Track)
	if d == nil {
		return
	}
	if _, err := s.Store.DB.ExecContext(ctx, `UPDATE items SET disc_no = ?, track = ? WHERE id = ?`, *d, t, it.ID); err != nil {
		s.Log.WarnContext(ctx, "could not save a song's disc", "file", it.Path, "err", err)
	}
}

func discFromName(base, dir string, track *int) (*int, *int) {
	if m := discTrackRe.FindStringSubmatch(base); m != nil {
		d, _ := strconv.Atoi(m[1])
		t, _ := strconv.Atoi(m[2] + m[3])
		// "1-01" always is a disc and a track; "201" only when the track tag agrees (1, or 201), so a
		// song called "101 Dalmatians" or a long album's track 101 stays as it is.
		if t > 0 && (m[3] != "" || (track != nil && (*track == t || *track == d*100+t))) {
			return &d, &t
		}
	}
	if m := discPartRe.FindStringSubmatch(" " + filepath.Base(dir) + " "); m != nil {
		if d, _ := strconv.Atoi(m[1]); d > 0 {
			return &d, track
		}
	}
	return nil, track
}

// albumCover picks the largest cover image in an album folder: some players
// leave a 200 px Folder.jpg next to a bigger
// AlbumArt_..._Large.jpg.
func albumCover(dir string) string {
	entries, err := os.ReadDir(dir)
	if err != nil {
		return ""
	}
	best, size := "", int64(0)
	var loose []looseFile
	for _, e := range entries {
		if e.IsDir() {
			continue
		}
		name := e.Name()
		usual := coverNameRe.MatchString(name)
		if !usual && !looseCover(name) {
			continue
		}
		info, err := e.Info()
		if err != nil {
			continue
		}
		if usual && info.Size() > size {
			best, size = filepath.Join(dir, name), info.Size()
		} else if !usual {
			loose = append(loose, looseFile{filepath.Join(dir, name), info.Size()})
		}
	}
	if best != "" {
		return best
	}
	// A release's picture is taken only when it is whole: some are cut short (a broken download), and
	// the art inside the songs, which the scan falls back on, is better than half a picture.
	slices.SortFunc(loose, func(a, b looseFile) int { return cmp.Compare(b.size, a.size) })
	for _, l := range loose {
		if pictureWhole(l.path) {
			return l.path
		}
	}
	return ""
}

// MIDIAudio makes the sound of a MIDI file, once, and keeps it as FLAC in the cache:
// a browser plays that as it is, and can seek in it.
func (s *Scanner) MIDIAudio(ctx context.Context, it *Item) (string, error) {
	h := sha1.Sum([]byte(it.Path + "|" + strconv.FormatInt(it.MTime, 10) + "|" + strconv.FormatInt(it.SizeBytes, 10)))
	dir := filepath.Join(s.CacheDir, "midi")
	out := filepath.Join(dir, hex.EncodeToString(h[:12])+".flac")
	if st, err := os.Stat(out); err == nil && st.Size() > 0 {
		return out, nil
	}
	midiRender.Lock()
	defer midiRender.Unlock()
	if st, err := os.Stat(out); err == nil && st.Size() > 0 {
		return out, nil
	}
	song, err := midi.ReadFile(it.Path)
	if err != nil {
		return "", err
	}
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return "", err
	}
	tmp := out + ".tmp.flac"
	defer os.Remove(tmp)
	rctx, cancel := context.WithTimeout(ctx, 10*time.Minute)
	defer cancel()
	cmd := ffmpeg.Command(rctx, s.Tools.FFmpeg, "-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-f", "s16le", "-ar", strconv.Itoa(midi.SampleRate), "-ac", "2",
		"-protocol_whitelist", "pipe", "-i", "pipe:0", "-c:a", "flac", tmp)
	in, err := cmd.StdinPipe()
	if err != nil {
		return "", err
	}
	if err := cmd.Start(); err != nil {
		return "", err
	}
	rerr := song.Render(in)
	in.Close()
	if err := cmd.Wait(); err != nil {
		return "", err
	}
	if rerr != nil {
		return "", rerr
	}
	if err := os.Rename(tmp, out); err != nil {
		return "", err
	}
	trimCache(dir, "", maxConvertedCache)
	return out, nil
}

var midiRender sync.Mutex
