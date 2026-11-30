// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package library

import (
	"context"
	"encoding/json"
	"fmt"
	"math"
	"sort"
	"strings"
	"sync"
)

// Files that end early: a copy cut off part way (an interrupted download or transfer) still gives its
// whole length in its header. Its picture really ends sooner, so a channel that scheduled it by the
// header showed its card for the rest, and a join past the end made a broken segment players failed
// on. The scan reads where the picture ends (ffmpeg.Tools.LastPacket) and keeps that as the length;
// the files are listed in Library health (HealthEndsEarly), by path, in one setting (no new column:
// the 0.8 and 0.9 lines number their database changes apart).

// endsEarlySetting holds {path: {end, says}} as JSON.
const endsEarlySetting = "libraryEndsEarly"

// EndsEarly is where a file's picture really ends, and the length its header gives (seconds).
type EndsEarly struct {
	End  float64 `json:"end"`
	Says float64 `json:"says"`
}

// IsCutShort says a picture that ends at end, in a file whose header says says, ends early: by more
// than 10 seconds and more than 2% (a header a moment longer than its streams is usual).
func IsCutShort(end, says float64) bool {
	return end > 0 && says > 0 && says-end > math.Max(10, says*0.02)
}

var endsEarlyMu sync.Mutex

// NoteEndsEarly records that the file at path ends early (or, with e nil, that it doesn't).
func (s *Store) NoteEndsEarly(ctx context.Context, path string, e *EndsEarly) error {
	endsEarlyMu.Lock()
	defer endsEarlyMu.Unlock()
	all := s.endsEarly(ctx)
	if e == nil {
		if _, ok := all[path]; !ok {
			return nil
		}
		delete(all, path)
	} else {
		if old, ok := all[path]; ok && old == *e {
			return nil
		}
		all[path] = *e
	}
	b, err := json.Marshal(all)
	if err != nil {
		return err
	}
	return s.DB.SetSetting(ctx, endsEarlySetting, string(b))
}

// SetPlayableLength keeps a file's real length as its item's length, so channels schedule what it holds.
func (s *Store) SetPlayableLength(ctx context.Context, id int64, sec float64) error {
	_, err := s.DB.ExecContext(ctx, `UPDATE items SET runtime_sec = ? WHERE id = ? AND runtime_sec > ?`, sec, id, sec)
	return err
}

// FileEndsEarly says whether the file at path is known to end early, and where.
func (s *Store) FileEndsEarly(ctx context.Context, path string) (EndsEarly, bool) {
	e, ok := s.endsEarly(ctx)[path]
	return e, ok
}

func (s *Store) endsEarly(ctx context.Context) map[string]EndsEarly {
	all := map[string]EndsEarly{}
	if raw := s.DB.GetSetting(ctx, endsEarlySetting, ""); raw != "" {
		_ = json.Unmarshal([]byte(raw), &all)
	}
	return all
}

// clock writes seconds as h:mm:ss or m:ss.
func clock(sec float64) string {
	t := int(math.Round(sec))
	if t >= 3600 {
		return fmt.Sprintf("%d:%02d:%02d", t/3600, t/60%60, t%60)
	}
	return fmt.Sprintf("%d:%02d", t/60, t%60)
}

// endsEarlyRows: the titles whose files end early, with where their picture ends and what the header says.
func (h *healthRun) endsEarlyRows() ([]HealthRow, error) {
	all := h.s.Store.endsEarly(h.ctx)
	if len(all) == 0 {
		return nil, nil
	}
	paths := make([]string, 0, len(all))
	for p := range all {
		paths = append(paths, p)
	}
	sort.Strings(paths)
	where, args := h.in("i.library_id")
	marks := strings.TrimSuffix(strings.Repeat("?,", len(paths)), ",")
	for _, p := range paths {
		args = append(args, p)
	}
	rows, err := h.s.Store.DB.QueryContext(h.ctx, `SELECT i.id, i.library_id, i.title, i.path FROM items i
		WHERE i.missing = 0 AND `+where+` AND i.path IN (`+marks+`) ORDER BY i.library_id, i.sort_title COLLATE NOCASE`, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []HealthRow
	for rows.Next() {
		var r HealthRow
		if err := rows.Scan(&r.ID, &r.LibraryID, &r.Title, &r.Path); err != nil {
			return nil, err
		}
		if _, ok := h.types[r.LibraryID]; !ok || h.scanning[r.LibraryID] {
			continue
		}
		e := all[r.Path]
		r.Target, r.Key = TargetItem, rowKey(HealthEndsEarly, TargetItem, r.ID)
		r.Detail = clock(e.End) + " / " + clock(e.Says)
		r.Fixes = []string{FixProbe, FixOpen, FixSetAside}
		out = append(out, r)
	}
	return out, rows.Err()
}
