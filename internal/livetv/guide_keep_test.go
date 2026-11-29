// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package livetv

import (
	"context"
	"errors"
	"fmt"
	"io"
	"strings"
	"testing"
	"testing/iotest"
	"time"
)

// guideXML is a guide for news.test: n half-hour programmes from start.
func guideXML(start time.Time, n int, title string, whole bool) string {
	var b strings.Builder
	b.WriteString(`<?xml version="1.0"?><tv><channel id="news.test"><display-name>News</display-name></channel>`)
	for i := range n {
		s := start.Add(time.Duration(i) * 30 * time.Minute)
		fmt.Fprintf(&b, `<programme start="%s" stop="%s" channel="news.test"><title>%s %d</title></programme>`,
			s.UTC().Format("20060102150405 -0700"), s.Add(30*time.Minute).UTC().Format("20060102150405 -0700"), title, i)
	}
	if whole {
		b.WriteString(`</tv>`)
	}
	return b.String()
}

// A guide that stops part way (a cut connection, a stall, broken XML) changes nothing: what was
// read of it replaced the programmes already there, a few hundred at a time, and was then thrown
// away, taking them with it. Series recordings then found nothing to record.
func TestGuideCutShortKeepsWhatWasThere(t *testing.T) {
	m, f := testManager(t)
	_, _ = addIPTV(t, f, iptvServer(t))
	ctx := context.Background()
	start := time.Now().Truncate(time.Hour)
	const n = 300 // six days and a bit, inside what is kept
	if got, _, err := m.Ingest(ctx, 1, strings.NewReader(guideXML(start, n, "Old", true))); err != nil || got != n {
		t.Fatalf("the first guide: %d %v", got, err)
	}
	count := func(like string) (c int) {
		t.Helper()
		if err := m.DB.QueryRow(`SELECT COUNT(*) FROM epg_programmes WHERE channel = 'news.test' AND title LIKE ?`, like).Scan(&c); err != nil {
			t.Fatal(err)
		}
		return c
	}
	if c := count("Old %"); c != n {
		t.Fatalf("%d programmes kept of %d", c, n)
	}
	old := guideBatchSize
	guideBatchSize = 100
	defer func() { guideBatchSize = old }()
	cut := io.MultiReader(strings.NewReader(guideXML(start, 250, "New", false)), iotest.ErrReader(errors.New("the connection was cut")))
	if _, _, err := m.Ingest(ctx, 1, cut); err == nil {
		t.Fatal("a guide cut short counted as read")
	}
	if c := count("Old %"); c != n {
		t.Errorf("%d of the %d programmes that were there are left", c, n)
	}
	if c := count("New %"); c != 0 {
		t.Errorf("%d programmes of the guide cut short were kept", c)
	}
	// Nothing half read is seen while it is read either, and a whole guide still replaces the old.
	if got, _, err := m.Ingest(ctx, 1, strings.NewReader(guideXML(start, 200, "New", true))); err != nil || got != 200 {
		t.Fatalf("the next whole guide: %d %v", got, err)
	}
	if o, nw := count("Old %"), count("New %"); o != 0 || nw != 200 {
		t.Errorf("after a whole guide: %d old, %d new", o, nw)
	}
	var odd int
	_ = m.DB.QueryRow(`SELECT COUNT(*) FROM epg_programmes WHERE channel <> 'news.test'`).Scan(&odd)
	if odd != 0 {
		t.Errorf("%d rows under another name were left", odd)
	}
}
