// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package library

import (
	"context"
	"os"
	"path/filepath"
	"testing"
)

// The search index is made again for a library whose stamp changed. A title going missing, or
// coming back unchanged, is neither a new row nor a changed one, so the stamp stood still: a
// film put back after a restart was in the library and not in search.
func TestSearchStampSeesTitlesGoAndComeBack(t *testing.T) {
	s, lib, root := scanFixture(t)
	ctx := context.Background()
	for _, n := range []string{"one.mp3", "two.mp3"} {
		if err := os.WriteFile(filepath.Join(root, n), []byte("\xFF\xD8\xFF"), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	if err := s.scan(ctx, lib.ID); err != nil {
		t.Fatal(err)
	}
	stamp := func() SearchStamp {
		t.Helper()
		all, err := s.Store.SearchStamps(ctx)
		if err != nil {
			t.Fatal(err)
		}
		return all[lib.ID]
	}
	both := stamp()
	one := visible(t, s, lib.ID)["one.mp3"]
	if err := s.Store.markMissing(ctx, lib.ID, map[string]bool{filepath.Join(root, "two.mp3"): true}, nil); err != nil {
		t.Fatal(err)
	}
	gone := stamp()
	if gone == both {
		t.Errorf("a title went missing and the stamp is still %+v", gone)
	}
	if err := s.Store.restore(ctx, one.ID); err != nil {
		t.Fatal(err)
	}
	if back := stamp(); back == gone {
		t.Errorf("a title came back and the stamp is still %+v", back)
	} else if back != both {
		t.Errorf("the same titles as at first, another stamp: %+v, %+v", back, both)
	}
}

// Files beside a film, for a rule's "extra": the pattern ended in the folder separator, which on
// Windows is the pattern's own escape character, so it matched nothing there.
func TestLikeFolderMatchesFilesInTheFolder(t *testing.T) {
	s, _, _ := scanFixture(t)
	for _, c := range []struct {
		dir, sep, path string
		want           bool
	}{
		{`C:\m\Film 100%`, `\`, `C:\m\Film 100%\extra.mkv`, true},
		{`C:\m\Film 100%`, `\`, `C:\m\Film 1000\extra.mkv`, false},
		{`C:\m\Film`, `\`, `C:\m\Film two\x.mkv`, false},
		{`/m/Film_1`, `/`, `/m/Film_1/extra.mkv`, true},
		{`/m/Film_1`, `/`, `/m/FilmA1/extra.mkv`, false},
	} {
		var got bool
		if err := s.Store.DB.QueryRow(`SELECT ? LIKE ? ESCAPE '\'`, c.path, likeUnder(c.dir, c.sep)).Scan(&got); err != nil {
			t.Fatal(err)
		}
		if got != c.want {
			t.Errorf("%s in %s: %v", c.path, c.dir, got)
		}
	}
}
