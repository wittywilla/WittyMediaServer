// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"net/http/httptest"
	"strings"

	"encoding/json"
	"fmt"
	"testing"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/auth"
	"github.com/wittywilla/wittymediaserver/internal/livetv"

	"github.com/wittywilla/wittymediaserver/internal/tuner/xmltv"
)

// programmeFixture is the credits fixture's library with a tuner channel whose guide airs one of
// its films, then a programme the library doesn't have.
func programmeFixture(t *testing.T) (*creditsFixture, int64, int64) {
	t.Helper()
	f := newCreditsFixture(t)
	db := f.ts.DB
	now := time.Now().Truncate(time.Minute).Unix()
	film, other := now-600, now+6000
	guideOnly, _ := json.Marshal(xmltv.Details{Year: 2024, Credits: []xmltv.Credit{
		{Role: "director", Name: "Ana Ruiz"}, {Role: "actor", Name: "Mara Voss", Character: "Nell"},
		{Role: "guest", Name: "Jon Ellis"}, {Role: "presenter", Name: "Kim Ode"}, {Role: "writer", Name: "Lee Park"},
	}, Stars: []xmltv.Star{{Value: "8.1/10", System: "IMDB"}}, IMDb: "tt0123456", TMDb: "tv/4242", Subtitles: []string{"EN"}, HD: true})
	useTuners(t)
	tunerChannel(t, livetv.Channel{ID: 1, Number: "4", Name: "Harbour Network", EPGID: "harbour.test", Enabled: true}, "http://provider.invalid/1.ts")
	tunerChannel(t, livetv.Channel{ID: 2, Number: "5", Name: "Pine", EPGID: "pine.test", Enabled: true}, "http://provider.invalid/2.ts")
	filmDetails, _ := json.Marshal(xmltv.Details{Year: 2001, Credits: []xmltv.Credit{{Role: "actor", Name: "Someone The Guide Says"}}})
	for _, q := range []struct {
		sql  string
		args []any
	}{
		{`INSERT INTO epg_programmes(channel, start, stop, title, descr, category, rating, extra) VALUES('harbour.test', ?, ?, 'Robot Friend', 'A robot.', 'Family', 'G', ?)`, []any{film, film + 5400, string(filmDetails)}},
		{`INSERT INTO epg_programmes(channel, start, stop, title, sub, descr, category, rating, season, episode, extra) VALUES('harbour.test', ?, ?, 'The Quiet Orchard', 'The Ledger', 'Frost.', 'Drama', 'TV-PG', 1, 3, ?)`, []any{other, other + 3600, string(guideOnly)}},
		{`INSERT INTO epg_programmes(channel, start, stop, title, sub) VALUES('pine.test', ?, ?, 'The Quiet Orchard', 'Again')`, []any{other + 86400, other + 90000}},
	} {
		if _, err := db.Exec(q.sql, q.args...); err != nil {
			t.Fatal(err)
		}
	}
	return f, film, other
}

func getProgramme(t *testing.T, f *creditsFixture, token, key string, at int64) (int, programmeInfo) {
	t.Helper()
	w := f.ts.do(t, "GET", fmt.Sprintf("/api/v1/tv/%s/programme?start=%d", key, at), token, nil)
	var info programmeInfo
	if w.Code == 200 {
		if err := json.Unmarshal(w.Body.Bytes(), &info); err != nil {
			t.Fatal(err)
		}
	}
	return w.Code, info
}

// A programme the library doesn't have: everything the guide says, the guide's own credits, and
// where else it airs.
func TestProgrammeFromTheGuide(t *testing.T) {
	f, _, other := programmeFixture(t)
	code, info := getProgramme(t, f, f.adult, "tun-1", other+60)
	if code != 200 {
		t.Fatalf("%d", code)
	}
	p := info.Programme
	if info.Channel.Key != "tun-1" || info.Channel.Number != "4" || p.Title != "The Quiet Orchard" || p.Sub != "The Ledger" || p.Desc != "Frost." ||
		p.Rating != "TV-PG" || p.Year != 2024 || *p.Season != 1 || *p.Episode != 3 || p.LengthMin != 60 || !p.HD || fmt.Sprint(p.Genres) != "[Drama]" {
		t.Fatalf("facts %+v", p)
	}
	if len(p.Scores) != 1 || p.Scores[0].Value != "8.1/10" || info.IDs["imdb"] != "tt0123456" || info.IDs["tmdb"] != "tv/4242" {
		t.Errorf("scores and ids %+v %+v", p.Scores, info.IDs)
	}
	a := info.Actions
	if a.Watch || !a.Remind || a.Reminded || a.Open || a.WatchLater || info.Library != nil {
		t.Errorf("a programme later, not in the library: %+v %+v", a, info.Library)
	}
	c := info.Credits
	if c == nil || len(c.Cast) != 2 || c.Cast[0].Name != "Mara Voss" || c.Cast[0].Character != "Nell" || c.Cast[1].Character != "Presenter" ||
		len(c.Guests) != 1 || c.Cast[0].Source != "guide" || c.Cast[0].PersonID != 0 {
		t.Fatalf("cast %+v", c)
	}
	if len(c.Crew) != 2 || c.Crew[0].Department != "directing" || c.Crew[0].People[0].Name != "Ana Ruiz" || c.Crew[1].Department != "writing" {
		t.Errorf("crew %+v", c.Crew)
	}
	if len(info.Schedule) != 2 || !info.Schedule[0].This || info.Schedule[0].Key != "tun-1" || info.Schedule[1].Key != "tun-2" || info.Schedule[1].Sub != "Again" {
		t.Errorf("schedule %+v", info.Schedule)
	}
	if info.Trailers == nil {
		t.Error("trailers is always a list")
	}
}

// A title the library has: its credits, its page and Watch later, over what the guide says.
func TestProgrammeFromTheLibrary(t *testing.T) {
	f, film, _ := programmeFixture(t)
	code, info := getProgramme(t, f, f.adult, "tun-1", film)
	if code != 200 {
		t.Fatalf("%d", code)
	}
	if info.Library == nil || info.Library.ItemID != f.film.ID || !info.Actions.Open || !info.Actions.WatchLater || info.Actions.InList || !info.Actions.Watch || info.Actions.Remind {
		t.Fatalf("library %+v actions %+v", info.Library, info.Actions)
	}
	if c := info.Credits; c == nil || len(c.Cast) != 2 || c.Cast[0].Name != "Ana Lima" || c.Cast[0].PersonID != f.ana {
		t.Fatalf("the library's credits: %+v", info.Credits)
	}
	if w := f.ts.do(t, "POST", "/api/v1/collections/watch-later/items", f.adult, map[string]any{"items": []int64{f.film.ID}}); w.Code != 200 && w.Code != 204 {
		t.Fatalf("watch later: %d %s", w.Code, w.Body)
	}
	if _, info = getProgramme(t, f, f.adult, "tun-1", film); !info.Actions.InList {
		t.Errorf("on Watch later: %+v", info.Actions)
	}
}

func TestProgrammeRefusals(t *testing.T) {
	f, film, other := programmeFixture(t)
	for _, c := range []struct {
		token, key string
		at         int64
		want       int
	}{
		{f.adult, "tun-1", other + 7200, 404},                         // nothing on then
		{f.adult, "tun-9", other, 404},                                // no such channel
		{f.adult, "nope", other, 400},                                 // not a channel key
		{f.adult, "tun-1", 0, 400},                                    // no start
		{f.adult, "tun-1", time.Now().AddDate(0, 0, -40).Unix(), 404}, // older than any guide keeps
		{f.kid, "tun-1", film, 404},                                   // a profile without tuner channels
		{"", "tun-1", film, 401},
	} {
		if code, _ := getProgramme(t, f, c.token, c.key, c.at); code != c.want {
			t.Errorf("%s @%d: %d, want %d", c.key, c.at, code, c.want)
		}
	}
}

// A recording carries what opens its More info, for someone who may watch its channel.
func TestRecordingsOpenMoreInfo(t *testing.T) {
	call, _, alice, _, s := recordingServer(t)
	start := time.Now().Add(-2 * time.Hour).Truncate(time.Minute).Unix()
	if code, body := call("POST", "/api/recordings", alice, schedule("tun-1", time.Now().Add(6*time.Hour).Unix(), "Later")); code != 200 ||
		!strings.Contains(body, `"channelKey":"tun-1"`) || !strings.Contains(body, `"programme":"tun-1@`) {
		t.Fatalf("scheduling: %d %s", code, body)
	}
	var uid int64
	if err := s.DB.QueryRow(`SELECT user_id FROM recordings LIMIT 1`).Scan(&uid); err != nil {
		t.Fatal(err)
	}
	if _, err := s.DB.Exec(`INSERT INTO recordings(user_id, channel_id, title, start, stop, status, created_at) VALUES(?, 1, 'Done', ?, ?, 'done', 1)`, uid, start, start+1800); err != nil {
		t.Fatal(err)
	}
	list := func() []map[string]any {
		code, body := call("GET", "/api/recordings", alice, "")
		var out []map[string]any
		if code != 200 || json.Unmarshal([]byte(body), &out) != nil || len(out) != 2 {
			t.Fatalf("%d %s", code, body)
		}
		return out
	}
	for _, x := range list() {
		if x["channelKey"] != "tun-1" || x["programme"] != fmt.Sprintf("tun-1@%d", int64(x["start"].(float64))) {
			t.Errorf("%+v", x)
		}
	}
	// A channel turned off is one nobody may watch now: nothing points at it.
	changeTunerChannel(s, 1, func(c *livetv.Channel) { c.Enabled = false })
	for _, x := range list() {
		if _, ok := x["channelKey"]; ok || x["programme"] != nil {
			t.Errorf("a channel they can't watch: %+v", x)
		}
	}
}

// creditsFixture is a library with people in it, some of them only in what a child may not see.
type creditsFixture struct {
	ts                *testServer
	adult, kid        string
	film, grownUp, ep *library.Item
	show              *library.Show
	ana, grown, guest int64
}

func newCreditsFixture(t *testing.T) *creditsFixture {
	t.Helper()
	ts := newTestServer(t)
	f := &creditsFixture{ts: ts}
	ctx := t.Context()
	root := t.TempDir()
	films, tv := ts.library(t, "movies", root), ts.library(t, "shows", filepath.Join(root, "tv"))
	y1, y2 := 2001, 2010
	f.film = ts.item(t, &library.Item{LibraryID: films, Kind: "video", Path: filepath.Join(root, "robot.mkv"), Title: "Robot Friend", Year: &y1, ContentRating: "G"})
	f.grownUp = ts.item(t, &library.Item{LibraryID: films, Kind: "video", Path: filepath.Join(root, "heist.mkv"), Title: "The Heist", Year: &y2, ContentRating: "R"})
	f.show = &library.Show{LibraryID: tv, Path: filepath.Join(root, "tv", "Harbour"), Title: "Harbour", SortTitle: "Harbour", ContentRating: "TV-G"}
	if err := ts.Store.UpsertShow(ctx, f.show); err != nil {
		t.Fatal(err)
	}
	s2, e1 := 2, 1
	f.ep = ts.item(t, &library.Item{LibraryID: tv, Kind: "video", Path: filepath.Join(root, "tv", "Harbour", "s02e01.mkv"), Title: "Storm", ShowID: &f.show.ID, Season: &s2, Episode: &e1})
	must := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
	}
	must(ts.Store.SetCredits(ctx, library.TargetItem, f.film.ID, library.CreditsTMDB, []library.CreditIn{
		{Name: "Ana Lima", IDs: library.PersonIDs{TMDB: "77"}, Role: library.RoleCast, Character: "Bolt (voice)", Photo: "https://image.tmdb.org/t/p/w185/ana.jpg"},
		{Name: "Sam Reed", Role: library.RoleCast, Character: "Max", Order: 1},
		{Name: "Dee Signer", Role: library.RoleCrew, Department: "Art", Job: "Set Decoration"},
		{Name: "Ana Lima", IDs: library.PersonIDs{TMDB: "77"}, Role: library.RoleCrew, Department: "Directing", Job: "Director"},
	}))
	must(ts.Store.SetCredits(ctx, library.TargetItem, f.grownUp.ID, library.CreditsNFO, []library.CreditIn{
		{Name: "Ana Lima", IDs: library.PersonIDs{TMDB: "77"}, Role: library.RoleCast, Character: "The Boss"},
		{Name: "Only Grown Ups", Role: library.RoleCast, Character: "Henchman"},
	}))
	must(ts.Store.SetCredits(ctx, library.TargetShow, f.show.ID, library.CreditsTVDB, []library.CreditIn{{Name: "Captain Regular", Role: library.RoleCast, Character: "Captain"}}))
	must(ts.Store.SetCredits(ctx, library.TargetItem, f.ep.ID, library.CreditsTMDB, []library.CreditIn{{Name: "Guest Diver", Role: library.RoleGuest, Character: "Diver"}}))
	ts.user(t, "boss", "adult", true, "")
	_, f.adult = ts.user(t, "bob", "adult", false, "")
	_, f.kid = ts.user(t, "kid", "kids", false, "")
	for name, into := range map[string]*int64{"ana lima": &f.ana, "only grown ups": &f.grown, "guest diver": &f.guest} {
		if err := ts.DB.QueryRowContext(ctx, `SELECT id FROM people WHERE key = ?`, name).Scan(into); err != nil {
			t.Fatal(name, err)
		}
	}
	return f
}

func TestCreditsRoutes(t *testing.T) {
	f := newCreditsFixture(t)
	ts := f.ts
	var c library.Credits
	w := ts.do(t, "GET", fmt.Sprintf("/api/v1/items/%d/credits", f.film.ID), f.kid, nil)
	if w.Code != 200 || json.Unmarshal(w.Body.Bytes(), &c) != nil {
		t.Fatalf("%d %s", w.Code, w.Body)
	}
	if len(c.Cast) != 2 || c.Cast[0].Name != "Ana Lima" || !c.Cast[0].HasPhoto || len(c.Crew) != 2 || c.Crew[0].Department != "directing" || c.Crew[1].Label != "Art" {
		t.Errorf("credits: %+v", c)
	}
	if w := ts.do(t, "GET", fmt.Sprintf("/api/v1/items/%d/credits", f.grownUp.ID), f.kid, nil); w.Code != 404 {
		t.Errorf("a hidden film's credits: %d", w.Code)
	}
	w = ts.do(t, "GET", fmt.Sprintf("/api/v1/shows/%d/credits?season=2", f.show.ID), f.adult, nil)
	if w.Code != 200 || json.Unmarshal(w.Body.Bytes(), &c) != nil || len(c.Cast) != 1 || len(c.Guests) != 1 || c.Guests[0].Name != "Guest Diver" {
		t.Errorf("season credits: %d %s", w.Code, w.Body)
	}
	if w := ts.do(t, "GET", fmt.Sprintf("/api/v1/shows/%d/credits?season=x", f.show.ID), f.adult, nil); w.Code != 400 {
		t.Errorf("a season that isn't a number: %d", w.Code)
	}
	w = ts.do(t, "GET", fmt.Sprintf("/api/v1/items/%d/credits", f.ep.ID), f.adult, nil)
	if json.Unmarshal(w.Body.Bytes(), &c) != nil || len(c.Cast) != 1 || c.Cast[0].Name != "Captain Regular" || len(c.Guests) != 1 {
		t.Errorf("an episode: the show's cast and its own guest: %s", w.Body)
	}

	// A person: their titles, within the limits.
	var p struct {
		Person      library.Person      `json:"person"`
		Filmography library.Filmography `json:"filmography"`
	}
	w = ts.do(t, "GET", fmt.Sprintf("/api/v1/people/%d", f.ana), f.adult, nil)
	if w.Code != 200 || json.Unmarshal(w.Body.Bytes(), &p) != nil {
		t.Fatalf("%d %s", w.Code, w.Body)
	}
	if p.Person.Name != "Ana Lima" || p.Person.IDs.TMDB != "77" || len(p.Filmography.Groups) != 2 || len(p.Filmography.Groups[0].Titles) != 2 {
		t.Errorf("person: %s", w.Body)
	}
	if strings.Contains(w.Body.String(), "image.tmdb.org") {
		t.Error("where a picture comes from is never sent: it is served through /people/{id}/photo")
	}
	w = ts.do(t, "GET", fmt.Sprintf("/api/v1/people/%d", f.ana), f.kid, nil)
	if w.Code != 200 || strings.Contains(w.Body.String(), "Heist") || strings.Contains(w.Body.String(), "The Boss") {
		t.Errorf("a kid sees Ana's R film: %s", w.Body)
	}
	for _, path := range []string{fmt.Sprintf("/api/v1/people/%d", f.grown), fmt.Sprintf("/api/v1/people/%d/photo", f.grown), "/api/v1/people/999999"} {
		if w := ts.do(t, "GET", path, f.kid, nil); w.Code != 404 {
			t.Errorf("%s for a kid: %d", path, w.Code)
		}
	}
	if w := ts.do(t, "GET", fmt.Sprintf("/api/v1/people/%d/photo", f.guest), f.adult, nil); w.Code != 404 {
		t.Errorf("a person with no photo: %d", w.Code)
	}
	var found struct {
		People []library.FoundPerson `json:"people"`
	}
	w = ts.do(t, "GET", "/api/v1/people?search=grown", f.kid, nil)
	if json.Unmarshal(w.Body.Bytes(), &found) != nil || len(found.People) != 0 {
		t.Errorf("search finds a person only in hidden titles: %s", w.Body)
	}
	w = ts.do(t, "GET", "/api/v1/people?search=lima", f.adult, nil)
	if json.Unmarshal(w.Body.Bytes(), &found) != nil || len(found.People) != 1 || found.People[0].Titles != 2 {
		t.Errorf("search: %s", w.Body)
	}
	// The library, filtered by a person.
	w = ts.do(t, "GET", fmt.Sprintf("/api/v1/browse?person=%d", f.ana), f.kid, nil)
	if !strings.Contains(w.Body.String(), "Robot Friend") || strings.Contains(w.Body.String(), "Heist") {
		t.Errorf("browse by person for a kid: %s", w.Body)
	}
}

// The person's photo is served from the image cache like a poster: a picture from the web,
// once fetched, is kept there.
func TestPersonPhoto(t *testing.T) {
	f := newCreditsFixture(t)
	const u = "https://image.tmdb.org/t/p/w185/ana.jpg"
	p := f.ts.remoteArtPath(u)
	if err := os.MkdirAll(filepath.Dir(p), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(p, logoPicture(t), 0o644); err != nil {
		t.Fatal(err)
	}
	w := f.ts.do(t, "GET", fmt.Sprintf("/api/v1/people/%d/photo", f.ana), f.kid, nil)
	if w.Code != 200 || !strings.HasPrefix(w.Header().Get("Content-Type"), "image/") {
		t.Fatalf("%d %s %s", w.Code, w.Header().Get("Content-Type"), w.Body)
	}
}
