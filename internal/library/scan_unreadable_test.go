// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package library

import (
	"context"
	"errors"
	"io/fs"
	"os"
	"path/filepath"
	"runtime"
	"testing"
)

// A folder inside a library that can't be listed during a scan (a share that dropped after the
// scan began, a folder whose permissions changed) says nothing about what it holds: its titles
// were marked missing, as if every file in it had been deleted.
func TestFolderThatCantBeListedKeepsItsItems(t *testing.T) {
	if runtime.GOOS == "windows" || os.Getuid() == 0 {
		t.Skip("needs a folder this user can't list")
	}
	s, lib, root := scanFixture(t)
	ctx := context.Background()
	sub := filepath.Join(root, "shelf")
	if err := os.MkdirAll(sub, 0o755); err != nil {
		t.Fatal(err)
	}
	for _, p := range []string{filepath.Join(root, "one.mp3"), filepath.Join(sub, "two.mp3"), filepath.Join(sub, "three.mp3")} {
		if err := os.WriteFile(p, []byte("\xFF\xD8\xFF"), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	if err := s.scan(ctx, lib.ID); err != nil {
		t.Fatal(err)
	}
	if n := len(visible(t, s, lib.ID)); n != 3 {
		t.Fatalf("found %d songs", n)
	}
	if err := os.Chmod(sub, 0); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = os.Chmod(sub, 0o755) })
	if err := s.scan(ctx, lib.ID); err != nil {
		t.Fatal(err)
	}
	if n := len(visible(t, s, lib.ID)); n != 3 {
		t.Errorf("%d books left while a folder can't be listed", n)
	}
	// Readable again with a file really gone: that one, and only that one, is missing.
	if err := os.Chmod(sub, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.Remove(filepath.Join(sub, "three.mp3")); err != nil {
		t.Fatal(err)
	}
	if err := s.scan(ctx, lib.ID); err != nil {
		t.Fatal(err)
	}
	if got := visible(t, s, lib.ID); len(got) != 2 || got["three.mp3"] != nil {
		t.Errorf("after the folder is back: %d books", len(got))
	}
}

// What a walk couldn't open is remembered by where it is; a folder that has gone since its
// parent was listed isn't one of them (what it held is gone with it).
func TestUnreadableRemembersWhere(t *testing.T) {
	var bad unreadable
	bad.note("/lib/a", fs.ErrPermission)
	bad.note("/lib/gone", &fs.PathError{Op: "open", Path: "/lib/gone", Err: fs.ErrNotExist})
	bad.note("/lib/b", errors.New("input/output error"))
	var ue *unreadError
	if err := bad.with(nil); !errors.As(err, &ue) || len(ue.paths) != 2 || ue.paths[0] != "/lib/a" || ue.paths[1] != "/lib/b" {
		t.Errorf("%v %+v", err, ue)
	}
}
