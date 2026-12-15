// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Package madelogo draws logos for WittyTV channels that have none of their own: an
// emblem (a frame with a picture for the kind of channel inside) and, by default, the
// channel's name in WittyTV's own lettering. Everything is made by this code, from plain
// shapes: no picture files, no fonts, nobody's mark. The same channel always gets the same
// design, and channels next to each other in the guide get different ones.
//
// A logo is a one-colour stencil on a transparent background, drawn white (for dark
// screens), dark (for light ones) or in its kind's colour, like the white and dark
// variants of the logos WittyTV downloads.
package madelogo

import (
	"strings"

	"github.com/wittywilla/wittymediaserver/internal/i18n"
)

// Theme is the kind of channel a logo is for: what it plays (a genre, a decade, a
// network…) or how it was made. Decade is the decade an era channel plays, as 1980.
type Theme struct {
	Kind   string `json:"kind"`
	Decade int    `json:"decade,omitempty"`
}

type themeInfo struct {
	label  string
	hue    float64 // the colour variant's hue, in degrees
	motifs []motif
}

// The kinds of channel WittyTV makes, and the pictures for each. The channel kinds come
// from how WittyTV suggests channels (channels.Suggest) and what an owner can build by
// hand; Classify in package channels tells a channel's kind from its definition.
var themes = map[string]themeInfo{
	// From the library's networks.
	"network":  {i18n.T("Network"), 210, []motif{mTower, mWaves, mDish}},
	"dayparts": {i18n.T("Network through the day"), 40, []motif{mSunrise, mSunMoon, mClock}},
	"as-aired": {i18n.T("Network as it aired"), 260, []motif{mClock, mCalendar, mDial}},
	// A decade, of everything or of one network.
	"era": {i18n.T("Decade"), 320, []motif{mDecadeRays, mDecadeStripes, mDecadeBurst}},
	// Genres.
	"comedy":      {i18n.T("Comedy"), 50, []motif{mGrin, mBurst, mWink}},
	"drama":       {i18n.T("Drama"), 350, []motif{mCurtain, mMask, mSpotlight}},
	"horror":      {i18n.T("Horror"), 0, []motif{mGhost, mBatMoon, mFangs}},
	"scifi":       {i18n.T("Science fiction"), 190, []motif{mPlanet, mRocket, mSaucer, mAtom}},
	"fantasy":     {i18n.T("Fantasy"), 280, []motif{mCastle, mGem, mSparkle}},
	"action":      {i18n.T("Action"), 20, []motif{mBolt, mChevrons, mBurst}},
	"adventure":   {i18n.T("Adventure"), 140, []motif{mCompass, mPeaks, mPin}},
	"animation":   {i18n.T("Animation"), 300, []motif{mBall, mSplat, mStar}},
	"kids":        {i18n.T("Kids"), 90, []motif{mBlocks, mBalloon, mKite}},
	"family":      {i18n.T("Family"), 30, []motif{mHouse, mHeart, mFamily}},
	"crime":       {i18n.T("Crime"), 220, []motif{mLens, mPrint, mBadge}},
	"mystery":     {i18n.T("Mystery"), 250, []motif{mKeyhole, mLens, mQuestion}},
	"thriller":    {i18n.T("Thriller"), 10, []motif{mEye, mCrosshair, mPulse}},
	"romance":     {i18n.T("Romance"), 335, []motif{mHeartPair, mRose, mRings}},
	"documentary": {i18n.T("Documentary"), 120, []motif{mAperture, mGlobe, mLeaf}},
	"western":     {i18n.T("Western"), 28, []motif{mHorseshoe, mBadge, mCactus}},
	"war":         {i18n.T("War"), 75, []motif{mWings, mStripes, mStar}},
	"history":     {i18n.T("History"), 35, []motif{mColumn, mHourglass, mScroll}},
	"music":       {i18n.T("Music"), 290, []motif{mBars, mNote, mVinyl}},
	"sport":       {i18n.T("Sport"), 100, []motif{mSportBall, mTrophy, mNet}},
	"news":        {i18n.T("News"), 205, []motif{mGlobe, mMic, mTicker}},
	"reality":     {i18n.T("Reality"), 15, []motif{mRec, mSparkle, mEye}},
	"gameshow":    {i18n.T("Game show"), 45, []motif{mDice, mWheel, mTiles}},
	"talk":        {i18n.T("Talk"), 180, []motif{mBubbles, mMic, mSofa}},
	"soap":        {i18n.T("Soap"), 310, []motif{mSoapBubbles, mHeartPair, mRose}},
	"anime":       {i18n.T("Anime"), 345, []motif{mSpeedLines, mRose, mSparkle}},
	"genre":       {i18n.T("Other genre"), 160, []motif{mStar, mSparkle, mBurst}},
	// Films and studios.
	"studio": {i18n.T("Studio"), 230, []motif{mReel, mClapper, mSpotlight}},
	"movies": {i18n.T("Movies"), 5, []motif{mFilmStrip, mPopcorn, mTicket}},
	// Picked by the owner.
	"collection": {i18n.T("Collection"), 170, []motif{mStack, mRibbon, mGem}},
	"marathon":   {i18n.T("Show marathon"), 265, []motif{mInfinity, mFastFwd, mRepeat}},
	"saturday":   {i18n.T("Saturday morning"), 55, []motif{mBowl, mCloudSun, mSplat}},
	"library":    {i18n.T("Library"), 25, []motif{mBooks, mOpenBook, mStack}},
	"discs":      {i18n.T("Discs and scenes"), 200, []motif{mDisc, mDiscStack, mPlay}},
	"clone":      {i18n.T("Following a station"), 150, []motif{mTwinScreens, mMirror, mRabbitEars}},
	// Anything else.
	"general": {i18n.T("Channel"), 215, []motif{mTV, mPlay, mStar}},
}

// Kinds lists every kind of channel there are logos for, in a fixed order.
func Kinds() []string {
	return []string{"network", "dayparts", "as-aired", "era",
		"comedy", "drama", "horror", "scifi", "fantasy", "action", "adventure", "animation", "kids", "family",
		"crime", "mystery", "thriller", "romance", "documentary", "western", "war", "history", "music", "sport",
		"news", "reality", "gameshow", "talk", "soap", "anime", "genre",
		"studio", "movies", "collection", "marathon", "saturday", "library", "discs", "clone", "general"}
}

// Label is a kind's name in words.
func Label(kind string) string { return info(kind).label }

func info(kind string) themeInfo {
	if t, ok := themes[kind]; ok {
		return t
	}
	return themes["general"]
}

// genreWords: what a genre's name says, to its kind. Earlier entries win, so "Sci-Fi &
// Fantasy" is science fiction and "Action & Adventure" is action.
var genreWords = []struct{ kind, word string }{
	{"scifi", "science fiction"}, {"scifi", "science-fiction"}, {"scifi", "sci-fi"}, {"scifi", "scifi"},
	{"gameshow", "game show"}, {"gameshow", "game-show"}, {"gameshow", "quiz"},
	{"talk", "talk"},
	{"anime", "anime"},
	{"animation", "animation"}, {"animation", "animated"}, {"animation", "cartoon"},
	{"kids", "children"}, {"kids", "kids"}, {"kids", "kid"},
	{"family", "family"},
	{"horror", "horror"}, {"horror", "supernatural"}, {"horror", "slasher"},
	{"comedy", "comedy"}, {"comedy", "sitcom"}, {"comedy", "parody"}, {"comedy", "stand-up"},
	{"crime", "crime"}, {"crime", "police"}, {"crime", "detective"},
	{"mystery", "mystery"},
	{"thriller", "thriller"}, {"thriller", "suspense"},
	{"romance", "romance"}, {"romance", "romantic"},
	{"documentary", "documentary"}, {"documentary", "docu"}, {"documentary", "nature"}, {"documentary", "biography"}, {"documentary", "science"}, {"documentary", "space"},
	{"western", "western"},
	{"war", "war"}, {"war", "military"},
	{"history", "history"}, {"history", "historical"}, {"history", "period"},
	{"music", "music"}, {"music", "concert"},
	{"sport", "sport"},
	{"news", "news"}, {"news", "current affairs"},
	{"reality", "reality"},
	{"soap", "soap"},
	{"action", "action"},
	{"adventure", "adventure"},
	{"fantasy", "fantasy"},
	{"drama", "drama"},
}

// GenreKind is the kind of logo for a genre's name; "genre" when it is none of the known ones.
func GenreKind(genre string) string {
	g := strings.ToLower(strings.TrimSpace(genre))
	for _, w := range genreWords {
		if g == w.word || strings.Contains(g, w.word) && (w.word != "war" || isWord(g, "war")) {
			return w.kind
		}
	}
	return "genre"
}

// isWord: w is a whole word in s ("war" in "war & politics", not in "award").
func isWord(s, w string) bool {
	for _, f := range strings.FieldsFunc(s, func(r rune) bool { return !(r >= 'a' && r <= 'z') }) {
		if f == w {
			return true
		}
	}
	return false
}
