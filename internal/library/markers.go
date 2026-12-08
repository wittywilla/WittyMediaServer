// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package library

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"strconv"

	"github.com/wittywilla/wittymediaserver/internal/db"
	"github.com/wittywilla/wittymediaserver/internal/ffmpeg"
	"github.com/wittywilla/wittymediaserver/internal/mediaextras"
)

// Skip markers: where the intro, recap, credits and adverts are in a video. The scan reads
// them from chapter names into the scanned column, which each scan rewrites. What an
// administrator sets goes in the manual column, which no scan touches.

// chapterMarkers reads what a file's chapter names say.
func chapterMarkers(p *ffmpeg.Probe) *mediaextras.Markers {
	var chs []mediaextras.Chapter
	for _, ch := range p.Chapters {
		a, err1 := strconv.ParseFloat(ch.Start, 64)
		b, err2 := strconv.ParseFloat(ch.End, 64)
		if err1 != nil || err2 != nil {
			continue
		}
		chs = append(chs, mediaextras.Chapter{Start: a, End: b, Title: ch.Tags["title"]})
	}
	m := mediaextras.FromChapters(chs)
	return &m
}

// SaveScannedMarkers keeps what a scan read, replacing what an earlier scan read. What an
// administrator set is left as it is.
func (s *Store) SaveScannedMarkers(ctx context.Context, id int64, m *mediaextras.Markers) error {
	if m == nil || id == 0 {
		return nil
	}
	body := ""
	if !m.Empty() {
		b, err := json.Marshal(m.ToSkipFile())
		if err != nil {
			return err
		}
		body = string(b)
	}
	_, err := s.DB.ExecContext(ctx, `INSERT INTO media_markers(item_id, scanned, updated_at) VALUES(?,?,?)
		ON CONFLICT(item_id) DO UPDATE SET scanned = excluded.scanned, updated_at = excluded.updated_at`, id, body, db.Now())
	return err
}

// StoredMarkers are an item's kept markers: what the scan read and what someone set.
type StoredMarkers struct {
	Scanned *mediaextras.Markers
	Manual  *mediaextras.Markers
	// Detected is what comparing the season's episodes by ear found.
	Detected *mediaextras.Markers
}

func decodeMarkers(s string) *mediaextras.Markers {
	if s == "" {
		return nil
	}
	var f mediaextras.SkipFile
	if json.Unmarshal([]byte(s), &f) != nil {
		return nil
	}
	m, err := f.Markers(0)
	if err != nil {
		return nil
	}
	return &m
}

// Markers reads an item's kept markers.
func (s *Store) Markers(ctx context.Context, id int64) StoredMarkers {
	var scanned, manual, detected string
	err := s.DB.QueryRowContext(ctx, `SELECT scanned, manual, detected FROM media_markers WHERE item_id = ?`, id).Scan(&scanned, &manual, &detected)
	if err != nil {
		return StoredMarkers{}
	}
	return StoredMarkers{Scanned: decodeMarkers(scanned), Manual: decodeMarkers(manual), Detected: decodeMarkers(detected)}
}

// SaveDetectedMarkers keeps what comparing episodes found for one of them, replacing what
// an earlier comparison found; nil or empty forgets it. What a scan read and what someone
// set are left as they are.
func (s *Store) SaveDetectedMarkers(ctx context.Context, id int64, m *mediaextras.Markers) error {
	body := ""
	if m != nil && !m.Empty() {
		b, err := json.Marshal(m.ToSkipFile())
		if err != nil {
			return err
		}
		body = string(b)
	}
	now := db.Now()
	_, err := s.DB.ExecContext(ctx, `INSERT INTO media_markers(item_id, detected, detected_at, updated_at) VALUES(?,?,?,?)
		ON CONFLICT(item_id) DO UPDATE SET detected = excluded.detected, detected_at = excluded.detected_at, updated_at = excluded.updated_at`, id, body, now, now)
	return err
}

// ShowsToListen are the shows of a library with an episode whose intro and credits have
// never been listened for, and that has no credits of its own from a person, a file or the
// scan, in the order they were added: the background search's work after a scan.
func (s *Store) ShowsToListen(ctx context.Context, libraryID int64) ([]int64, error) {
	rows, err := s.DB.QueryContext(ctx, `SELECT i.show_id FROM items i LEFT JOIN media_markers m ON m.item_id = i.id
		WHERE i.library_id = ? AND i.show_id IS NOT NULL AND i.kind = 'video' AND i.missing = 0 AND i.season IS NOT NULL AND i.episode IS NOT NULL
		  AND COALESCE(m.detected_at, 0) = 0 AND COALESCE(m.manual, '') NOT LIKE '%credits%' AND COALESCE(m.scanned, '') NOT LIKE '%credits%'
		GROUP BY i.show_id ORDER BY MIN(i.added_at), i.show_id`, libraryID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []int64
	for rows.Next() {
		var id int64
		if err := rows.Scan(&id); err != nil {
			return nil, err
		}
		out = append(out, id)
	}
	return out, rows.Err()
}

// SetManualMarkers keeps an administrator's markers for an item; nil forgets them, and
// the file's own come back.
func (s *Store) SetManualMarkers(ctx context.Context, id int64, m *mediaextras.Markers) error {
	if _, err := s.Item(ctx, id); err != nil {
		if errors.Is(err, sql.ErrNoRows) {
			return ErrNotFound
		}
		return err
	}
	body := ""
	if m != nil {
		b, err := json.Marshal(m.ToSkipFile())
		if err != nil {
			return err
		}
		body = string(b)
	}
	_, err := s.DB.ExecContext(ctx, `INSERT INTO media_markers(item_id, manual, updated_at) VALUES(?,?,?)
		ON CONFLICT(item_id) DO UPDATE SET manual = excluded.manual, updated_at = excluded.updated_at`, id, body, db.Now())
	return err
}

// MarkListened notes that these episodes' intros and credits were listened for, whatever was
// found: an episode with no neighbour to compare with counts too, so it isn't tried again
// after every scan. What was found is left as it is.
func (s *Store) MarkListened(ctx context.Context, ids []int64) error {
	now := db.Now()
	for _, id := range ids {
		if _, err := s.DB.ExecContext(ctx, `INSERT INTO media_markers(item_id, detected_at, updated_at) VALUES(?,?,?)
			ON CONFLICT(item_id) DO UPDATE SET detected_at = excluded.detected_at`, id, now, now); err != nil {
			return err
		}
	}
	return nil
}
