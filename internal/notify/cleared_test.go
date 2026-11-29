// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package notify

import (
	"context"
	"testing"
)

// What has been said once isn't said again, and clearing it doesn't change that: the note of an
// update (looked for every half hour) came back, and was mailed again, each time it was cleared.
func TestClearedIsNotSaidAgain(t *testing.T) {
	ctx := context.Background()
	h := New(openDB(t), nil)
	sent := 0
	h.Out = func(int64, Note) { sent++ }
	update := Note{Kind: Server, Title: "WittyMediaServer 1.2.3 is out"}
	if got := h.Send(ctx, []int64{1, 2}, update, "server:1.2.3"); got != 2 {
		t.Fatalf("sent to %d", got)
	}
	h.Send(ctx, []int64{1}, Note{Kind: Recordings, Title: "Recorded: B"}, "")
	list, _ := h.List(ctx, 1, 0, 0)
	if len(list) != 2 {
		t.Fatalf("%+v", list)
	}
	// One cleared by itself, then everything.
	var id int64
	for _, n := range list {
		if n.Kind == Server {
			id = n.ID
		}
	}
	if err := h.Clear(ctx, 1, id); err != nil {
		t.Fatal(err)
	}
	if got := h.Send(ctx, []int64{1}, update, "server:1.2.3"); got != 0 {
		t.Errorf("cleared, and said again to %d", got)
	}
	if err := h.Clear(ctx, 2, 0); err != nil {
		t.Fatal(err)
	}
	if got := h.Send(ctx, []int64{2}, update, "server:1.2.3"); got != 0 {
		t.Errorf("everything cleared, and said again to %d", got)
	}
	if sent != 3 {
		t.Errorf("channels heard of %d, want 3", sent)
	}
	// What was cleared is gone from the list and from the bell's count.
	for _, uid := range []int64{1, 2} {
		list, _ := h.List(ctx, uid, 0, 0)
		for _, n := range list {
			if n.Kind == Server {
				t.Errorf("profile %d still lists %q", uid, n.Title)
			}
		}
	}
	if unread, latest, _ := h.Count(ctx, 2); unread != 0 || latest != 0 {
		t.Errorf("after clearing everything: %d unread, newest %d", unread, latest)
	}
	// The next version is news.
	if got := h.Send(ctx, []int64{1}, Note{Kind: Server, Title: "WittyMediaServer 1.2.4 is out"}, "server:1.2.4"); got != 1 {
		t.Errorf("the next update was said to %d", got)
	}
	// Reading everything doesn't bring a cleared one back as read.
	if err := h.MarkRead(ctx, 1, nil); err != nil {
		t.Fatal(err)
	}
	if list, _ := h.List(ctx, 1, 0, 0); len(list) != 2 {
		t.Errorf("after reading everything: %+v", list)
	}
}
