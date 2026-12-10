// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Package server wires the HTTP API, streaming endpoints and the web UI.
package server

import (
	"bufio"
	"context"
	"encoding/json"
	"errors"
	"io"
	"io/fs"
	"log/slog"
	"net"
	"net/http"
	"net/url"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/auth"
	"github.com/wittywilla/wittymediaserver/internal/bdsession"
	"github.com/wittywilla/wittymediaserver/internal/bufpool"
	"github.com/wittywilla/wittymediaserver/internal/channels"
	"github.com/wittywilla/wittymediaserver/internal/config"
	"github.com/wittywilla/wittymediaserver/internal/db"
	"github.com/wittywilla/wittymediaserver/internal/diagnose"
	"github.com/wittywilla/wittymediaserver/internal/dvdsession"
	"github.com/wittywilla/wittymediaserver/internal/ffmpeg"
	"github.com/wittywilla/wittymediaserver/internal/hls"
	"github.com/wittywilla/wittymediaserver/internal/identity"
	"github.com/wittywilla/wittymediaserver/internal/library"
	"github.com/wittywilla/wittymediaserver/internal/libtranscode"
	"github.com/wittywilla/wittymediaserver/internal/livetv"
	"github.com/wittywilla/wittymediaserver/internal/logging"
	"github.com/wittywilla/wittymediaserver/internal/metrics"
	modmgr "github.com/wittywilla/wittymediaserver/internal/modules"
	"github.com/wittywilla/wittymediaserver/internal/notify"
	"github.com/wittywilla/wittymediaserver/internal/portmap"
	"github.com/wittywilla/wittymediaserver/internal/remote"
	"github.com/wittywilla/wittymediaserver/internal/separator"
	"github.com/wittywilla/wittymediaserver/internal/tasks"
	"github.com/wittywilla/wittymediaserver/internal/themes"
	"github.com/wittywilla/wittymediaserver/internal/update"
)

type Server struct {
	// parental is what parental controls remember between requests (parental.go).
	parental parentalState

	cds     cdDiscs
	Cfg     *config.Config
	DB      *db.DB
	Log     *slog.Logger
	Tools   *ffmpeg.Tools
	Store   *library.Store
	Scanner *library.Scanner
	Auth    *auth.Service
	HLS     *hls.Manager
	DVD     *dvdsession.Manager
	BD      *bdsession.Manager
	Themes  *themes.Manager
	Web     fs.FS
	Version string
	// Tasks is every background job; see api_tasks.go. Made in Handler.
	Tasks *tasks.Registry
	// LibConvert converts libraries' files ahead of time. Nil without FFmpeg.
	LibConvert  *libtranscode.Engine
	taskStore   *tasks.SQLStore
	taskStreams taskStreamCounts
	// notes are each profile's notifications, and noteOut sends an administrator's on to
	// the channels they set up; see api_notify.go. Made in Handler.
	notes                    *notify.Hub
	noteOut                  *notify.Sender
	streamEnd, streamEndInit sync.Once
	streamEndCh              chan struct{}
	// Metrics watches the machine; see api_metrics.go. Made in Handler.
	Metrics       *metrics.Collector
	gpus          metrics.GPUReader
	streams       streamTracker
	metricStreams taskStreamCounts
	reports       reportCache
	driveHealth   struct {
		sync.Mutex
		at   time.Time
		list []DriveHealthView
	}
	Logs    *logging.Logger
	Crashes *logging.CrashGuard // crash reports; nil when they can't be kept
	// Instance is this run's random id, given out by /api/health so that a second start on
	// the same data folder knows it's this server answering. Not a secret.
	Instance string
	logMods  logModules // how each module is logged
	// metaFolder is the editable metadata folder's export, running or last run.
	metaFolder metaFolderJob
	repair     repairState // Settings, Repair
	backup     backupState // Settings, Backup
	health     healthState // Settings, Library health
	// BundleExtras adds files to the support bundle (WittyDiagnoser's reports).
	BundleExtras func() []logging.BundleFile
	Update       *update.Updater // nil: this build can't update itself
	Restart      func()          // stops the server and starts it again; nil when it can't
	Modules      *modmgr.Manager // nil: modules can't be updated here
	ModuleStores *modmgr.Stores  // the store's pages; nil with Modules
	// Discovery announces the server on the home network; nil when it can't
	// be reached from other devices.
	Discovery interface{ Refresh() }
	HTTPS     *remote.HTTPS     // the HTTPS port; nil until StartRemote
	Conns     *remote.ConnLimit // open connections on both ports; nil for none
	Mapper    *portmap.Keeper   // automatic port mapping; nil until StartRemote
	// Channels and Live TV (see api_channels.go, api_tuners.go).
	Channels   *channels.Store
	TV         *livetv.Manager
	silent     sync.Map  // tuner channels whose sound can't be decoded here
	logoMisses sync.Map  // channel logos and sites that gave nothing lately, and when to try again
	lyricsDown sync.Map  // online lyrics sources that couldn't be reached lately, and when: see askOnline
	sdui       sduiState // ui_config.json and recent renders: see api_sdui.go

	mux        *http.ServeMux
	logins     loginLimiter
	loginSlots chan struct{} // password checks are slow on purpose: only so many at once
	clientLogs clientLogLimiter
	// moduleReports: one browser's reports of a module failing count once an hour.
	moduleReports moduleReportGate
	probes        struct {
		sync.Mutex
		m map[string]*ffmpeg.Probe
	}
	stream      streamTokens
	radio       radioLive
	pair        pairings
	connect     connectOffers       // a code and a link for one device: api_connect.go
	introJob    introJob            // finding intros by ear: one run at a time
	credits     creditsSearch       // finding credits after scans (credits_auto.go)
	convertJobs convertJobs         // converting to and from .wittyinfo and .wittyaudio: one run of each at a time
	mediaJobs   mediaJobs           // stems and canvases being made: one at a time
	karaoke     karaokeAuto         // the separator found, and who asked for what lately
	sepInstall  separatorInstall    // Demucs being installed with one press
	sepWorker   separator.Worker    // the installed Demucs, kept running between songs
	search      searchState         // the one search's index (search.go)
	kLib        karaokeLibraryState // the whole music library separated in the background, if asked
	subtitles   subtitleFiles
	idOnce      sync.Once
	id          *identity.Identity
	idErr       error
	netState    atomic.Pointer[netState]
	applyMu     sync.Mutex // one change of the remote access settings at a time
	reach       reachTest
	outside     outsideSeen
	p2p         p2pState // peer-to-peer connections: see api_p2p.go
	routerMu    sync.Mutex
	router      *portmap.Probe // the latest "check my router"

	// setupFinished caches that first run is over: once it is, nothing about it is asked again.
	setupFinished atomic.Bool
	// postUpdate caches whether post-update setup waits (post_update.go); postUpdateMu works it out once.
	postUpdate   atomic.Int32
	postUpdateMu sync.Mutex
	// moduleFitForTest stands in for the module manager's view of what needs a choice, in tests.
	moduleFitForTest moduleFit
	setupCode        string
	setupCodeOnce    sync.Once
	audioSlots       chan struct{}  // audio transcodes running at once
	radioChecks      sync.WaitGroup // "check every station" runs on its own
	diagOnce         sync.Once
	diag             *diagnose.Manager // WittyDiagnoser, started when first wanted
	logoOnce         sync.Once
	logoSvc          *library.Logos // the logo service, made when first wanted
	// When the guide last told it about tuner channels: see noteTunerLogos.
	tunerLogosNoted atomic.Int64

	// WittyRemote and watch parties: see api_remote_control.go and api_syncplay.go.
	remoteCtl remoteCtl
	watch     watchParties
	// What sign-ins have open, ended when they end: see live_ends.go.
	open openStreams

	// Module API 5 (module_routes.go): the routes of the modules in use.
	modRouting *moduleRouting
	// integrations stands in for Modules.Integrations in tests.
	integrations func() ([]modmgr.InUse, uint64)
	// The host API's state (host_api.go): live sessions modules report, their events and tasks.
	modSessions moduleSessions
	hostEvMu    sync.Mutex
	hostEv      *hostEventLog
	modTasksMu  sync.Mutex
	modTasks    map[string]*tasks.Handle
	// hostModsForTest stands in for Modules in the host API's tests.
	hostModsForTest hostModules

	// Work the server started on its own, which Close ends and waits for: see background.
	bgMu     sync.Mutex
	bgWork   sync.WaitGroup
	bgCtx    context.Context
	bgStop   context.CancelFunc
	bgClosed bool
}

type ctxKey int

const (
	userKey ctxKey = iota + 1
	tokenKey
	clientKey
)

func userFrom(r *http.Request) *auth.User {
	u, _ := r.Context().Value(userKey).(*auth.User)
	return u
}

// tokenFrom is the token this request was signed in with.
func tokenFrom(r *http.Request) string {
	t, _ := r.Context().Value(tokenKey).(string)
	return t
}

// StartMetadata wakes the services that follow scans, and brings in anything added
// before they existed. The server's own start calls it once.
func (s *Server) StartMetadata() {
	s.applyTimeZone(context.Background())
	logging.Go("statistics", func() { s.Metrics.Run(context.Background()) }, "cat", "server")
	s.startNotifications(context.Background())
	s.startKaraokeLibrary()
	s.Scanner.OnScanned = func() {
		logging.Go("channel suggestions", func() { // ready before the channels page asks
			if err := s.Channels.WarmSuggestions(context.Background()); err != nil {
				s.Log.Warn("could not make channel suggestions", "cat", "channels", "err", err)
			}
		}, "cat", "channels")
		s.logos().Kick()
		s.Scanner.KickListings()
		s.hostEvents().publish("scan.finished", nil) // modules of API 5 hear of it (host_api.go)
	}
	after := s.Scanner.AfterScan
	s.Scanner.AfterScan = func(id int64) {
		if after != nil {
			after(id)
		}
		s.kickMusicMatch(id)
		s.afterModuleScan(id)
		s.kickSearch() // the scanned library's part of the search index, rebuilt
		s.noteNewEpisodes(id)
		s.findCreditsAfterScan(id)
	}
	s.kickSearch() // the search index, read from every library once
	if s.DB.GetSetting(context.Background(), "music.linksMatched", "") == "" {
		s.kickMusicMatch(0) // songs and videos scanned before links existed
	}
	logging.Go("metadata start", func() {
		ctx := context.Background()
		if err := s.Store.SyncBrands(ctx); err != nil {
			s.Log.WarnContext(ctx, "could not update studios and networks", "cat", "library", "err", err)
		}
		s.logos().Kick()
		s.Scanner.KickListings()
	}, "cat", "library")
}

// Handler builds the root handler.
func (s *Server) Handler() http.Handler {
	s.mux = http.NewServeMux()
	m := s.mux

	// Public
	m.HandleFunc("GET /api/status", s.handleStatus)
	m.HandleFunc("POST /api/setup", s.handleSetup)
	m.HandleFunc("POST /api/login", s.handleLogin)
	m.HandleFunc("POST /api/logout", s.handleLogout)
	m.HandleFunc("GET /api/profiles", s.handleProfiles)
	m.HandleFunc("GET /api/themes", s.handleThemes)
	m.HandleFunc("GET /api/themes/{id}/download", s.handleThemeDownload)
	m.HandleFunc("GET /api/themes/{id}/{file...}", s.handleThemeFile)
	m.HandleFunc("GET /api/health", s.handleHealth)
	m.HandleFunc("GET /api/capabilities", s.handleCapabilities)
	m.HandleFunc("POST /api/identity", s.handleIdentity)
	m.HandleFunc("GET /api/themes/{id}/tokens.json", s.handleThemeTokens)
	m.HandleFunc("POST /api/pair/start", s.handlePairStart)
	m.HandleFunc("POST /api/pair/poll", s.handlePairPoll)
	m.HandleFunc("POST /api/pair/redeem", s.handlePairRedeem)
	m.HandleFunc("POST /api/connect/hello", s.handleConnectHello)
	m.HandleFunc("POST /api/connect/answer", s.handleConnectAnswer)
	m.HandleFunc("POST /api/auth/pair", s.handleAuthPairStart)
	m.HandleFunc("GET /api/auth/pair/{session}", s.handleAuthPairPoll)
	m.HandleFunc("GET /api/auth/pair/{session}/pin", s.handleAuthPairPIN)

	// Authenticated
	a := s.requireUser
	m.Handle("GET /api/me", a(s.handleMe))
	m.Handle("GET /api/me/ui", a(s.handleGetUI))
	m.Handle("PUT /api/me/ui", a(s.handlePutUI))
	m.Handle("GET /api/me/streaming", a(s.handleGetStreaming))
	m.Handle("PUT /api/me/streaming", a(s.handlePutStreaming))
	m.Handle("GET /api/users/{id}/stream-limits", s.requireAdmin(s.handleGetStreamLimits))
	m.Handle("PUT /api/users/{id}/stream-limits", s.requireAdmin(s.handlePutStreamLimits))
	m.Handle("GET /api/home", a(s.handleHome))
	m.Handle("GET /api/libraries", a(s.handleLibraries))
	m.Handle("POST /api/libraries", s.requireAdmin(s.handleCreateLibrary))
	m.Handle("PUT /api/libraries/{id}", s.requireAdmin(s.handleUpdateLibrary))
	m.Handle("DELETE /api/libraries/{id}", s.requireAdmin(s.handleDeleteLibrary))
	m.Handle("POST /api/libraries/{id}/scan", s.requireAdmin(s.handleScan))
	m.Handle("PUT /api/libraries/{id}/nfo", s.requireAdmin(s.handleLibraryNFO))
	m.Handle("PUT /api/libraries/{id}/read-only", s.requireAdmin(s.handleLibraryReadOnly))
	m.Handle("POST /api/libraries/{id}/purge-metadata", s.requireAdmin(s.handlePurgeMetadata))
	m.Handle("GET /api/libraries/{id}/scan", a(s.handleScanProgress))
	m.Handle("POST /api/libraries/{id}/forget-metadata", s.requireAdmin(s.handleForgetMetadata))
	m.Handle("POST /api/libraries/forget-metadata", s.requireAdmin(s.handleForgetAllMetadata))
	m.Handle("GET /api/genres", a(s.handleGenres))
	m.Handle("GET /api/items", a(s.handleItems))
	m.Handle("GET /api/logos/status", a(s.handleLogoStatus))
	m.Handle("PUT /api/logos/consent", s.requireAdmin(s.handleLogoConsent))
	m.Handle("POST /api/logos/lookup", a(s.handleLogoLookup))
	m.Handle("GET /api/logos/credits", a(s.handleLogoCredits))
	m.Handle("GET /api/artwork/credits", a(s.handleArtworkCredits))
	m.Handle("GET /api/logos", s.requireAdmin(s.handleLogoList))
	m.Handle("GET /api/logos/preview", s.requireAdmin(s.handleLogoPreview))
	m.Handle("GET /api/logos/{id}/image", a(s.handleLogoImage))
	m.Handle("GET /api/logos/{id}/candidates", s.requireAdmin(s.handleLogoCandidates))
	m.Handle("PUT /api/logos/{id}", s.requireAdmin(s.handleLogoChange))
	m.Handle("PUT /api/logos/{id}/upload", s.requireAdmin(s.handleLogoUpload))
	m.Handle("GET /api/logos/{id}", s.requireAdmin(s.handleLogoGet))
	m.Handle("PUT /api/logos/{id}/drawing", s.requireAdmin(s.handleLogoDrawing))
	m.Handle("PUT /api/logos/{id}/own/{variant}", s.requireAdmin(s.handleLogoOwn))
	m.Handle("DELETE /api/logos/{id}/own/{variant}", s.requireAdmin(s.handleLogoOwnRemove))
	m.Handle("GET /api/brands", a(s.handleBrands))
	m.Handle("GET /api/browse", a(s.handleBrowse))
	m.Handle("GET /api/browse/facets", a(s.handleBrowseFacets))
	m.Handle("GET /api/browse/shelves", a(s.handleBrowseShelves))
	m.Handle("PUT /api/browse/categories", s.requireAdmin(s.handleCategoriesPut))
	m.Handle("GET /api/views", a(s.handleViews))
	m.Handle("POST /api/views", a(s.handleViewSave))
	m.Handle("PUT /api/views/{id}", a(s.handleViewSave))
	m.Handle("DELETE /api/views/{id}", a(s.handleViewDelete))
	m.Handle("GET /api/views/{id}/titles", a(s.handleViewTitles))
	m.Handle("GET /api/listings/status", a(s.handleListingStatus))
	m.Handle("PUT /api/listings/settings", s.requireAdmin(s.handleListingSettings))
	m.Handle("POST /api/listings/refresh", s.requireAdmin(s.handleListingRefresh))
	m.Handle("GET /api/meta/removed", s.requireAdmin(s.handleMetaRemoved))
	m.Handle("POST /api/meta/removed/restore", s.requireAdmin(s.handleMetaRestore))
	m.Handle("POST /api/meta/undo", s.requireAdmin(s.handleMetaUndo))
	m.Handle("GET /api/meta/history", s.requireAdmin(s.handleMetaHistory))
	m.Handle("POST /api/meta/bulk", s.requireAdmin(s.handleMetaBulk))
	m.Handle("GET /api/meta/show/{id}/episodes", s.requireAdmin(s.handleEpisodesList))
	m.Handle("PUT /api/meta/show/{id}/episodes", s.requireAdmin(s.handleEpisodesRemap))
	m.Handle("GET /api/meta/{target}/{id}", s.requireAdmin(s.handleMetaGet))
	m.Handle("PUT /api/meta/{target}/{id}", s.requireAdmin(s.handleMetaPut))
	m.Handle("DELETE /api/meta/{target}/{id}", s.requireAdmin(s.handleMetaDelete))
	m.Handle("POST /api/meta/{target}/{id}/revert", s.requireAdmin(s.handleMetaRevert))
	m.Handle("POST /api/meta/{target}/{id}/search", s.requireAdmin(s.handleMetaSearch))
	m.Handle("POST /api/meta/{target}/{id}/preview", s.requireAdmin(s.handleMetaPreview))
	m.Handle("POST /api/meta/{target}/{id}/match", s.requireAdmin(s.handleMetaMatch))
	m.Handle("DELETE /api/meta/{target}/{id}/match", s.requireAdmin(s.handleMetaUnmatch))
	m.Handle("POST /api/meta/{target}/{id}/refresh", s.requireAdmin(s.handleMetaRefresh))
	m.Handle("POST /api/meta/{target}/{id}/suggest", s.requireAdmin(s.handleMetaSuggest))
	m.Handle("POST /api/meta/{target}/{id}/leave", s.requireAdmin(s.handleMetaLeave))
	m.Handle("GET /api/meta/{target}/{id}/artwork", s.requireAdmin(s.handleMetaArtwork))
	m.Handle("PUT /api/meta/{target}/{id}/art/{kind}", s.requireAdmin(s.handleMetaArtUpload))
	m.Handle("POST /api/meta/{target}/{id}/frame", s.requireAdmin(s.handleMetaFrame))
	m.Handle("POST /api/meta/{target}/{id}/titleposter", s.requireAdmin(s.handleMetaTitlePoster))
	m.Handle("GET /api/meta/{target}/{id}/art/{kind}", a(s.handleTitleArt))
	m.Handle("POST /api/meta/{target}/{id}/link", s.requireAdmin(s.handleMetaLink))
	m.Handle("DELETE /api/meta/{target}/{id}/link", s.requireAdmin(s.handleMetaUnlink))
	m.Handle("POST /api/meta/{target}/{id}/move", s.requireAdmin(s.handleMetaMove))
	m.Handle("GET /api/meta/{target}/{id}/listings", a(s.handleTitleListings))
	m.Handle("GET /api/meta/{target}/{id}/attached", a(s.handleTitleAttached))
	m.Handle("GET /api/match/queue", s.requireAdmin(s.handleMatchQueue))
	m.Handle("POST /api/match/accept", s.requireAdmin(s.handleMatchAccept))
	m.Handle("POST /api/match/suggest-all", s.requireAdmin(s.handleSuggestAll))
	m.Handle("GET /api/match/suggest-all", s.requireAdmin(s.handleSuggestProgress))
	m.Handle("DELETE /api/match/suggest-all", s.requireAdmin(s.handleSuggestStop))
	m.Handle("GET /api/match/rules", s.requireAdmin(s.handleMatchRules))
	m.Handle("PUT /api/match/rules", s.requireAdmin(s.handleMatchRulesPut))
	m.Handle("POST /api/match/rules/try", s.requireAdmin(s.handleMatchRulesTry))
	m.Handle("GET /api/items/{id}", a(s.handleItem))
	m.Handle("PUT /api/items/{id}", s.requireAdmin(s.handleUpdateItem))
	m.Handle("GET /api/items/{id}/poster", a(s.handlePoster))
	m.Handle("GET /api/items/{id}/artwork", s.requireAdmin(s.handleArtwork))
	m.Handle("GET /api/items/{id}/recommend", a(s.handleRecommend))
	m.Handle("GET /api/items/{id}/disc/thumb/{ttn}/{n}", a(s.handleDiscThumb))
	m.Handle("GET /api/items/{id}/scene/{sec}", a(s.handleSceneThumb))
	m.Handle("GET /api/artwork/preview", s.requireAdmin(s.handleArtPreview))
	m.Handle("GET /api/prefs", a(s.handlePrefs))
	m.Handle("POST /api/themes", s.requireAdmin(s.handleThemeUpload))
	m.Handle("POST /api/themes/mine", a(s.handleThemeImportMine))
	m.Handle("POST /api/themes/custom", s.requireAdmin(s.handleThemeCustom))
	m.Handle("DELETE /api/themes/{id}", s.requireAdmin(s.handleThemeDelete))
	m.Handle("GET /api/shows", a(s.handleShows))
	m.Handle("GET /api/shows/genres", a(s.handleShowGenres))
	m.Handle("GET /api/shows/networks", a(s.handleNetworks))
	m.Handle("GET /api/shows/{id}", a(s.handleShow))
	m.Handle("PUT /api/shows/{id}", s.requireAdmin(s.handleUpdateShow))
	m.Handle("PUT /api/shows/{id}/view", s.requireAdmin(s.handleShowView))
	m.Handle("GET /api/shows/{id}/artwork", s.requireAdmin(s.handleArtwork))
	m.Handle("GET /api/shows/{id}/art/{kind}", a(s.handleShowArt))
	m.Handle("GET /api/items/{id}/backdrop", a(s.handleBackdrop))
	m.Handle("POST /api/items/{id}/progress", a(s.handleProgress))
	m.Handle("DELETE /api/items/{id}/progress", a(s.handleClearProgress))
	m.Handle("POST /api/pair/info", a(s.handlePairInfo))
	m.Handle("POST /api/pair/approve", a(s.handlePairApprove))
	m.Handle("POST /api/pair/deny", a(s.handlePairDeny))
	m.Handle("POST /api/pair/invite", a(s.handlePairInvite))
	m.Handle("GET /api/connect", a(s.handleConnectStatus))
	m.Handle("POST /api/connect/offer", a(s.handleConnectOffer))
	m.Handle("GET /api/connect/offer", a(s.handleConnectOfferState))
	m.Handle("DELETE /api/connect/offer", a(s.handleConnectCancel))
	m.Handle("GET /api/auth/pair/{session}/info", a(s.handleAuthPairInfo))
	m.Handle("POST /api/auth/pair/{session}/approve", a(s.handleAuthPairApprove))
	m.Handle("POST /api/auth/pair/{session}/deny", a(s.handleAuthPairDeny))
	m.Handle("GET /api/playback/profiles", a(s.handlePlaybackProfiles))
	m.Handle("GET /api/playback/speedtest", a(s.handleSpeedTest))
	m.Handle("GET /api/media-types", a(s.handleMediaTypes))
	m.Handle("POST /api/items/{id}/playback", a(s.handlePlayback))
	m.Handle("POST /api/items/{id}/stream-token", a(s.handleItemStreamToken))
	m.Handle("GET /api/items/{id}/subtitles/{file}", a(s.handleItemSubtitle))
	m.Handle("GET /api/items/{id}/play", a(s.handlePlayInfo))
	m.Handle("GET /api/items/{id}/file", a(s.handleFile))
	m.Handle("GET /api/items/{id}/stream", a(s.handleAudioStream))
	s.cdRoutes(s.needing("wittycd", m))
	m.Handle("GET /api/cd-covers/{release}", s.requireAdmin(s.handleCDCover))
	m.Handle("GET /api/items/{id}/book", a(s.handleBookInfo))
	m.Handle("GET /api/items/{id}/page/{n}", a(s.handleComicPage))
	m.Handle("GET /api/items/{id}/epub/{file...}", a(s.handleEPUBFile))
	m.Handle("GET /api/items/{id}/annotations", a(s.handleAnnotations))
	m.Handle("POST /api/items/{id}/annotations", a(s.handleAddAnnotation))
	m.Handle("PUT /api/annotations/{aid}", a(s.handleUpdateAnnotation))
	m.Handle("DELETE /api/annotations/{aid}", a(s.handleDeleteAnnotation))
	m.Handle("GET /api/items/{id}/search", a(s.handleBookSearch))
	m.Handle("GET /api/dictionary", a(s.handleDictionary))
	m.Handle("GET /api/music/albums", a(s.handleAlbums))
	m.Handle("GET /api/music/artists", a(s.handleArtists))
	m.Handle("GET /api/music/tracks", a(s.handleTracks))
	m.Handle("GET /api/music/home", a(s.handleMusicHome))
	m.Handle("GET /api/music/songs", a(s.handleMusicSongs))
	m.Handle("GET /api/music/likes", a(s.handleMusicLikes))
	m.Handle("GET /api/music/radio/{id}", a(s.handleMusicRadio))
	m.Handle("GET /api/music/loudness/{id}", a(s.handleMusicLoudness))
	m.Handle("GET /api/music/extras/{id}", a(s.handleMusicExtras))
	m.Handle("GET /api/music/extras/{id}/file", a(s.handleMusicExtraFile))
	m.Handle("GET /api/music/artist", a(s.handleMusicArtist))
	m.Handle("GET /api/music/artist-photo", a(s.handleArtistPhoto))
	m.Handle("GET /api/music/lyrics/{id}", a(s.handleLyrics))
	m.Handle("PUT /api/music/lyrics/{id}/offset", a(s.handleLyricsOffset))
	m.Handle("POST /api/music/lyrics/{id}/search", s.requireAdmin(s.handleLyricsSearch))
	m.Handle("PUT /api/music/lyrics/{id}", s.requireAdmin(s.handleLyricsSave))
	m.Handle("DELETE /api/music/lyrics/{id}", s.requireAdmin(s.handleLyricsForget))
	m.Handle("DELETE /api/music/lyrics-cache", s.requireAdmin(s.handleLyricsClearCache))
	m.Handle("GET /api/music/links", s.requireAdmin(s.handleMusicLinkSuggestions))
	m.Handle("PUT /api/music/links", s.requireAdmin(s.handleMusicLinkTie))
	m.Handle("DELETE /api/music/links", s.requireAdmin(s.handleMusicLinkUntie))
	m.Handle("POST /api/music/links/match", s.requireAdmin(s.handleMusicLinkMatch))
	m.Handle("GET /api/music/links/{id}", a(s.handleMusicLinks))
	m.Handle("GET /api/music/videos", a(s.handleMusicVideos))
	m.Handle("GET /api/music/links/{id}/candidates", s.requireAdmin(s.handleMusicLinkCandidates))
	m.Handle("GET /api/podcasts", a(s.handlePodcasts))
	m.Handle("GET /api/podcasts/search", s.requireAdmin(s.handlePodcastSearch))
	m.Handle("POST /api/podcasts", s.requireAdmin(s.handleSubscribe))
	m.Handle("PUT /api/podcasts/{id}", s.requireAdmin(s.handleUpdatePodcast))
	m.Handle("POST /api/podcasts/{id}/refresh", s.requireAdmin(s.handleRefreshPodcast))
	m.Handle("DELETE /api/podcasts/{id}", s.requireAdmin(s.handleUnsubscribe))
	m.Handle("POST /api/items/{id}/download", s.requireAdmin(s.handleDownloadEpisode))
	m.Handle("POST /api/items/{id}/dvd", a(s.handleDVDOpen))
	m.Handle("GET /api/dvd/{sid}", a(s.handleDVDGet))
	m.Handle("POST /api/dvd/{sid}/action", a(s.handleDVDAction))
	m.Handle("DELETE /api/dvd/{sid}", a(s.handleDVDClose))
	m.Handle("GET /api/dvd/{sid}/menu/{serial}/overlay.png", a(s.handleDVDOverlay))
	m.Handle("GET /api/dvd/{sid}/menu/{serial}/highlight/{n}", a(s.handleDVDHighlight))
	m.Handle("GET /api/dvd/{sid}/menu/{serial}/effect/{n}", a(s.handleDVDEffect))
	m.Handle("GET /api/dvd/{sid}/sound/{n}", a(s.handleDVDSound))
	m.Handle("GET /api/dvd/{sid}/bdj", a(s.handleBDJPoll))
	m.Handle("GET /api/dvd/{sid}/bdj/frame/{n}", a(s.handleBDJFrame))
	m.Handle("GET /api/bdj/status", s.requireAdmin(s.handleBDJStatus))
	m.Handle("GET /api/dvd/{sid}/still/{name}", a(s.handleDVDStill))
	m.Handle("GET /api/dvd/{sid}/subs", a(s.handleDVDSubs))
	m.Handle("GET /api/dvd/{sid}/sub/{name}", a(s.handleDVDSub))
	m.Handle("GET /api/hls/{id}/master.m3u8", a(s.handleHLSMaster))
	m.Handle("GET /api/hls/{id}/subs/{file}", a(s.handleHLSSubtitle))
	m.Handle("GET /api/hls/{id}/playlist.m3u8", a(s.handleHLSPlaylist))
	m.Handle("GET /api/hls/{id}/seg/{n}", a(s.handleHLSSegment))
	m.Handle("DELETE /api/hls/{id}", a(s.handleHLSStop))
	m.Handle("GET /api/hls/{id}/work", a(s.handleHLSWork))
	m.Handle("PUT /api/hls/{id}/rate", a(s.handleHLSRate))
	m.Handle("GET /api/settings", s.requireAdmin(s.handleGetSettings))
	m.Handle("PUT /api/settings", s.requireAdmin(s.handlePutSettings))
	m.Handle("GET /api/about", a(s.handleAbout))
	m.Handle("GET /api/licenses", a(s.handleLicenses))
	m.Handle("GET /api/licenses/{id}", a(s.handleLicenseText))
	m.Handle("GET /api/legal", http.HandlerFunc(s.handleLegal))
	m.Handle("GET /api/legal/notices", http.HandlerFunc(s.handleLegalNotices))
	m.Handle("POST /api/legal/acknowledge", s.requireAdmin(s.handleLegalAcknowledge))
	m.Handle("GET /api/branding/logo", http.HandlerFunc(s.handleLogo))
	m.Handle("PUT /api/branding/logo", s.requireAdmin(s.handleSetLogo))
	m.Handle("DELETE /api/branding/logo", s.requireAdmin(s.handleDeleteLogo))
	m.Handle("GET /api/system", s.requireAdmin(s.handleSystem))
	m.Handle("GET /api/users", a(s.handleUsers))       // filtered by who may manage whom
	m.Handle("POST /api/users", a(s.handleCreateUser)) // adults may add Kids profiles
	m.Handle("DELETE /api/users/{id}", a(s.handleDeleteUser))
	m.Handle("PUT /api/users/{id}/access", a(s.handleUserAccess))
	m.Handle("PUT /api/users/{id}/profile", a(s.handleUserProfile))
	m.Handle("PUT /api/users/{id}/password", a(s.handlePassword))
	m.Handle("GET /api/fs", s.requireAdmin(s.handleFS))
	m.Handle("POST /api/fs/pick", s.requireAdmin(s.handlePickFolder))
	m.Handle("POST /api/metadata/test", s.requireAdmin(s.handleMetadataTest))
	m.Handle("GET /api/agents", s.requireAdmin(s.handleAgents))
	m.Handle("PUT /api/agents", s.requireAdmin(s.handlePutAgents))
	m.Handle("POST /api/agents/test", s.requireAdmin(s.handleTestAgent))
	m.Handle("GET /api/logs", s.requireAdmin(s.handleLogs))
	m.Handle("PUT /api/logs", s.requireAdmin(s.handlePutLogs))
	m.Handle("GET /api/logs/files/{name}", s.requireAdmin(s.handleLogFile))
	m.Handle("POST /api/logs/open", s.requireAdmin(s.handleOpenLogs))
	m.Handle("POST /api/logs/client", a(s.handleClientLog))
	m.Handle("GET /api/logs/entries", s.requireAdmin(s.handleLogEntries))
	m.Handle("GET /api/logs/summary", s.requireAdmin(s.handleSummary))
	m.Handle("GET /api/logs/crashes", s.requireAdmin(s.handleCrashes))
	m.Handle("GET /api/logs/crashes/{id}", s.requireAdmin(s.handleCrash))
	m.Handle("POST /api/logs/crashes/{id}/seen", s.requireAdmin(s.handleCrashSeen))
	m.Handle("DELETE /api/logs/crashes/{id}", s.requireAdmin(s.handleCrashDelete))
	m.Handle("GET /api/logs/crashes/{id}/{part}", s.requireAdmin(s.handleCrashPart))
	m.Handle("POST /api/logs/save", s.requireAdmin(s.handleSaveEvidence))
	m.Handle("GET /api/logs/bundle", s.requireAdmin(s.handleBundle))
	m.Handle("GET /api/logs/bundle/preview", s.requireAdmin(s.handleBundlePreview))
	m.Handle("GET /api/data-location", s.requireAdmin(s.handleDataLocation))
	m.Handle("POST /api/data-location", s.requireAdmin(s.handleDataLocationSet))
	m.Handle("POST /api/data-location/check", s.requireAdmin(s.handleDataLocationCheck))
	m.Handle("DELETE /api/data-location/request", s.requireAdmin(s.handleDataLocationCancel))
	m.Handle("POST /api/data-location/old/delete", s.requireAdmin(s.handleDataLocationDeleteOld))
	m.Handle("GET /api/data-location/progress", s.requireAdmin(s.handleDataLocationProgress))
	m.Handle("GET /api/reset", s.requireAdmin(s.handleResetView))
	m.Handle("POST /api/reset", s.requireAdmin(s.handleReset))
	m.Handle("POST /api/reset/restore", s.requireAdmin(s.handleResetRestore))
	m.Handle("DELETE /api/reset/request", s.requireAdmin(s.handleResetCancel))
	m.Handle("POST /api/reset/copies/delete", s.requireAdmin(s.handleResetCopyDelete))
	m.Handle("GET /api/update", s.requireAdmin(s.handleUpdate))
	m.Handle("POST /api/update/check", s.requireAdmin(s.handleUpdateCheck))
	m.Handle("POST /api/update/apply", s.requireAdmin(s.handleUpdateApply))
	m.Handle("POST /api/update/installer", s.requireAdmin(s.handleUpdateInstaller))
	m.Handle("GET /api/update/installer", s.requireAdmin(s.handleUpdateInstallerFile))
	m.Handle("GET /api/modules", s.requireAdmin(s.handleModules))
	s.moduleOverrideRoutes(m)
	m.Handle("POST /api/modules/check", s.requireAdmin(s.handleModulesCheck))
	m.Handle("POST /api/modules/{id}/install", s.requireAdmin(s.handleModuleInstall))
	m.Handle("POST /api/modules/{id}/rollback", s.requireAdmin(s.handleModuleRollback))
	m.Handle("GET /api/modules/{id}/versions", s.requireAdmin(s.handleModuleVersions))
	m.Handle("POST /api/modules/{id}/pin", s.requireAdmin(s.handleModulePin))
	m.Handle("DELETE /api/modules/{id}/pin", s.requireAdmin(s.handleModuleUnpin))
	m.Handle("PUT /api/modules/{id}/autoupdate", s.requireAdmin(s.handleModuleAutoUpdate))
	m.Handle("POST /api/modules/{id}/latest", s.requireAdmin(s.handleModuleLatest))
	m.Handle("PUT /api/modules/{id}/source", s.requireAdmin(s.handleModuleSource))
	m.Handle("DELETE /api/modules/{id}/source", s.requireAdmin(s.handleModuleSourceClear))
	m.Handle("GET /api/modules/{id}/icon", a(s.handleModuleIcon))
	m.Handle("GET /api/modules/{id}/notices", a(s.handleModuleNotices))
	m.Handle("GET /api/module-store/{id}/{key}", a(s.handleModuleStoreGet))
	m.Handle("PUT /api/module-store/{id}/{key}", a(s.handleModuleStorePut))
	m.Handle("POST /api/modules/{id}/add", s.requireAdmin(s.handleModuleAdd))
	m.Handle("POST /api/modules/{id}/remove", s.requireAdmin(s.handleModuleRemove))
	m.Handle("POST /api/modules/{id}/enable", s.requireAdmin(s.handleModuleEnable))
	m.Handle("POST /api/modules/{id}/disable", s.requireAdmin(s.handleModuleDisable))
	s.moduleStoreRoutes(m)
	m.Handle("PUT /api/modules/installed", s.requireAdmin(s.handleModulesInstalled))
	m.Handle("GET /api/modules/libraries", s.requireUser(s.handleModulesLibraries))
	m.Handle("PUT /api/modules/libraries/{type}/label", s.requireAdmin(s.handleModuleLibraryLabel))
	// A bundle runs in the browser of whoever is reading, so these are for anyone signed in.
	m.Handle("GET /api/modules/web", s.requireUser(s.handleModulesWeb))
	m.Handle("GET /api/modules/{id}/web/{version}/{path...}", s.requireUser(s.handleModuleWebFile))
	m.Handle("POST /api/modules/{id}/failed", s.requireUser(s.handleModuleFailed))
	// A module's own routes (module API 5): who may call each is checked in module_routes.go.
	m.HandleFunc("/api/modules/{id}/{path...}", s.handleModuleRoute)
	m.Handle("GET /api/module-images/{module}/{name}", s.requireUser(s.handleModuleImage))
	s.remoteRoutes(m)
	s.notifyRoutes(m)
	s.taskRoutes(m)
	s.streams.init(s)
	s.libTranscodeRoutes(m)
	s.metricsRoutes(m)

	// WittyPhotos
	m.Handle("GET /api/photos/months", a(s.handlePhotoMonths))
	m.Handle("GET /api/photos/list", a(s.handlePhotoList))
	m.Handle("GET /api/photos/folders", a(s.handlePhotoFolders))
	m.Handle("GET /api/photos/map", a(s.handlePhotoMap))
	m.Handle("GET /api/photos/ai", a(s.handlePhotoAI))
	m.Handle("GET /api/photos/{id}", a(s.handlePhotoDetail))
	m.Handle("GET /api/items/{id}/image", a(s.handleItemImage))
	m.Handle("GET /api/items/{id}/original", a(s.handleOriginal))
	m.Handle("GET /api/items/{id}/motion", a(s.handleMotion))
	m.Handle("POST /api/libraries/{id}/upload", a(s.handleUpload))

	// WittyShorts and WittyChannels
	m.Handle("GET /api/creators", a(s.handleCreators))
	m.Handle("GET /api/creators/{id}", a(s.handleCreator))
	m.Handle("PUT /api/creators/{id}", s.requireAdmin(s.handleUpdateCreator))
	m.Handle("GET /api/creators/{id}/art/{kind}", a(s.handleCreatorArt))
	m.Handle("PUT /api/creators/{id}/subscribe", a(s.handleSubscribe2))
	m.Handle("GET /api/videos", a(s.handleVideos))
	m.Handle("GET /api/videos/feed", a(s.handleVideoFeed))
	m.Handle("GET /api/videos/tags", a(s.handleVideoTags))
	m.Handle("GET /api/videos/{id}", a(s.handleVideo))
	m.Handle("PUT /api/videos/{id}", s.requireAdmin(s.handleEditVideo))
	m.Handle("GET /api/videos/{id}/related", a(s.handleVideoRelated))

	// On any item: likes, comments and views
	m.Handle("PUT /api/items/{id}/reaction", a(s.handleReaction))
	m.Handle("POST /api/items/{id}/view", a(s.handleView))
	m.Handle("GET /api/items/{id}/comments", a(s.handleComments))
	m.Handle("POST /api/items/{id}/comments", a(s.handleAddComment))
	m.Handle("PUT /api/comments/{cid}", a(s.handleEditComment))
	m.Handle("DELETE /api/comments/{cid}", a(s.handleDeleteComment))

	// Collections and smart playlists
	m.Handle("GET /api/collections", a(s.handleCollections))
	m.Handle("POST /api/collections", a(s.handleCreateCollection))
	m.Handle("POST /api/collections/preview", a(s.handlePreviewRule))
	m.Handle("GET /api/collections/holding", a(s.handleCollectionsHolding))
	m.Handle("POST /api/collections/watch-later/items", a(s.handleWatchLaterAdd))
	m.Handle("DELETE /api/collections/watch-later/items", a(s.handleWatchLaterRemove))
	m.Handle("GET /api/collections/{id}", a(s.handleCollection))
	m.Handle("PUT /api/collections/{id}", a(s.handleUpdateCollection))
	m.Handle("DELETE /api/collections/{id}", a(s.handleDeleteCollection))
	m.Handle("POST /api/collections/{id}/items", a(s.handleCollectionAdd))
	m.Handle("DELETE /api/collections/{id}/items", a(s.handleCollectionRemove))

	// Internet radio
	m.Handle("GET /api/radio", a(s.handleRadioList))
	m.Handle("POST /api/radio", s.requireAdmin(s.handleRadioAdd))
	m.Handle("POST /api/radio/import", s.requireAdmin(s.handleRadioImport))
	m.Handle("POST /api/radio/check", s.requireAdmin(s.handleRadioCheckAll))
	m.Handle("GET /api/radio/directory/search", s.requireAdmin(s.handleRadioDirectorySearch))
	m.Handle("GET /api/radio/directory/browse", s.requireAdmin(s.handleRadioDirectoryBrowse))
	m.Handle("POST /api/radio/directory/add", s.requireAdmin(s.handleRadioDirectoryAdd))
	m.Handle("GET /api/radio/{id}", a(s.handleRadioGet))
	m.Handle("DELETE /api/radio/{id}", s.requireAdmin(s.handleRadioRemove))
	m.Handle("GET /api/radio/{id}/now", a(s.handleRadioNow))
	m.Handle("POST /api/radio/{id}/check", s.requireAdmin(s.handleRadioCheck))
	m.Handle("POST /api/radio/{id}/lookup", s.requireAdmin(s.handleRadioLookup))
	m.Handle("GET /api/radio/{id}/stream", a(s.handleRadioStream))
	m.Handle("GET /api/radio/{id}/hls", a(s.handleRadioHLS))

	// Year in review and recommendations, from this account's own record
	m.Handle("GET /api/me/review", a(s.handleReview))
	m.Handle("DELETE /api/me/history", a(s.handleClearHistory))
	m.Handle("GET /api/me/recommended", a(s.handleRecommended))

	// Links that share with someone without an account
	m.Handle("GET /api/shares", a(s.handleShares))
	m.Handle("POST /api/shares", a(s.handleCreateShare))
	m.Handle("DELETE /api/shares/{id}", a(s.handleDeleteShare))
	m.HandleFunc("GET /api/share/{token}", s.handleShareOpen)
	m.HandleFunc("GET /api/share/{token}/image/{id}", s.handleShareImage)
	m.HandleFunc("GET /api/share/{token}/original/{id}", s.handleShareOriginal)
	m.HandleFunc("GET /api/share/{token}/play/{id}", s.handleSharePlay)
	m.HandleFunc("GET /api/share/{token}/file/{id}", s.handleShareFile)
	m.HandleFunc("GET /api/share/{token}/hls/{id}/playlist.m3u8", s.handleShareHLSPlaylist)
	m.HandleFunc("GET /api/share/{token}/hls/{id}/seg/{n}", s.handleShareHLSSegment)

	s.channelRoutes(m)
	s.useScanModules()
	s.diagnoseRoutes(m)
	s.metaFolderRoutes(m)
	s.parentalRoutes(m)
	s.repairRoutes(m)
	s.networkRoutes(m)
	s.backupRoutes(m)
	s.healthRoutes(m)
	s.sduiRoutes(m)
	s.themeRoutes(m)
	s.mediaExtrasRoutes(m)
	s.wittyinfoRoutes(m)
	s.wittyinfoConvertRoutes(m)
	s.peopleRoutes(m)
	s.karaokeRoutes(m)
	s.separatorInstallRoutes(m)
	s.remoteControlRoutes(m)
	s.syncplayRoutes(m)
	s.p2pRoutes(m)
	s.setupRoutes(m)
	s.postUpdateRoutes(m)

	// Web UI (SPA)
	m.Handle("/", s.spa())

	s.audioSlots = make(chan struct{}, 2*max(s.Cfg.MaxTranscode, 1))
	s.loginSlots = make(chan struct{}, loginConcurrency())
	s.reloadNet(context.Background())
	return s.identify(s.limits(s.logging(s.headers(s.gate(s.setupGate(s.versioned(s.cors(s.csrf(s.compressLists(m))))))))))
}

// ---------------------------------------------------------------------------
// Middleware
// ---------------------------------------------------------------------------

// Limits on what a client can make the server hold on to while it sends a
// request: uploads (a theme, a logo) are the largest bodies there are.
const (
	maxRequestBody  = 32 << 20
	requestBodyTime = 2 * time.Minute
)

func (s *Server) limits(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodGet && r.Method != http.MethodHead {
			limitBody(w, r, s.bigUploadPath(r))
		}
		g := newWriteGuard(w, r.URL.Path)
		defer g.finish()
		next.ServeHTTP(g, r)
	})
}

// logging gives every request an ID that ties together whatever it logs, catches
// panics, and records requests that fail. A request that goes well costs a clock
// reading and is only written when the owner asks for that detail.
func (s *Server) logging(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		id := logging.NewID("r")
		w.Header().Set("X-Request-Id", id)
		ctx := logging.WithRequest(r.Context(), id)
		start := time.Now()
		sw := &statusWriter{ResponseWriter: w, code: 200}
		defer func() {
			if p := recover(); p != nil {
				if p == http.ErrAbortHandler { //nolint:errorlint // the standard library's sentinel
					panic(p)
				}
				logging.ReportPanic("web request", p, "cat", "http", "m", r.Method, "p", redactPath(r.URL.Path), "req", id)
				if !sw.wrote {
					writeErr(sw, 500, "Something went wrong on the server. It is in the log, under request "+id+".")
				}
			}
			s.logRequest(r, id, sw, start)
		}()
		next.ServeHTTP(sw, r.WithContext(ctx))
	})
}

// quietPaths are asked for constantly and would only bury everything else.
func quietPath(p string) bool {
	return strings.HasPrefix(p, "/assets/") || p == "/api/logs/entries" || p == "/api/health" || p == "/api/logs/client"
}

func (s *Server) logRequest(r *http.Request, id string, sw *statusWriter, start time.Time) {
	if s.Logs == nil {
		return
	}
	var lv slog.Level
	switch {
	case sw.code >= 500:
		lv = slog.LevelError
		if sw.code == 502 || sw.code == 503 || sw.code == 504 || sw.code == 501 {
			lv = slog.LevelWarn // waiting for something else, or a feature this system lacks
		}
		// Before first-time setup is finished, every app route answers 503 setup_required (setupGate): that's the
		// expected answer, not a fault to look into (#494).
		if sw.code == 503 && (!s.setupComplete(r.Context()) || s.postUpdatePending(r.Context())) {
			lv = slog.LevelInfo
		}
	case sw.code >= 400:
		lv = slog.LevelInfo
	default:
		lv = slog.LevelDebug
	}
	// The viewer left (closed the page, moved on) before the answer was ready: what failed
	// was only the waiting, not the server, so it is no error to look into.
	left := sw.code >= 500 && errors.Is(r.Context().Err(), context.Canceled)
	if left {
		lv = slog.LevelInfo
	}
	// While the flight recorder is on, every request goes there, whatever the level says.
	if !s.Logs.Accepts("http", lv) && !s.Logs.FlightRecorderOn() || quietPath(r.URL.Path) && lv < slog.LevelWarn {
		return
	}
	ip := ""
	if p := clientIP(r); p != nil {
		ip = p.String()
	}
	ctx := logging.WithRequest(r.Context(), id)
	if sess := s.mediaSession(r.URL.Path); sess != "" {
		ctx = logging.WithSession(ctx, sess)
	}
	args := []any{"cat", "http", "from", ip, "m", r.Method, "p", redactPath(r.URL.Path), "q", redactQuery(r.URL.RawQuery), "s", sw.code, "ms", time.Since(start).Milliseconds()}
	if sw.errBody != nil {
		args = append(args, "err", string(sw.errBody))
	}
	if left {
		args = append(args, "left", true)
	}
	s.Log.Log(ctx, lv, "http", args...)
}

// mediaSession is sessionFromPath, except that a disc's streams log under the
// disc's session, and their requests should show up beside the rest of it.
func (s *Server) mediaSession(p string) string {
	sess := sessionFromPath(p)
	if strings.HasPrefix(p, "/api/hls/") && s.HLS != nil {
		if h := s.HLS.Get(sess); h != nil {
			return h.LogSession()
		}
	}
	return sess
}

// sessionFromPath finds the session a media address belongs to, so the requests
// of a playback show up beside everything else about it.
func sessionFromPath(p string) string {
	for _, prefix := range []string{"/api/hls/", "/api/dvd/"} {
		if rest, ok := strings.CutPrefix(p, prefix); ok {
			if i := strings.IndexByte(rest, '/'); i >= 0 {
				rest = rest[:i]
			}
			return logging.ValidSession(rest)
		}
	}
	return ""
}

// statusWriter notes how a request went. It stays out of the way of the fast
// paths: Unwrap for the response controller and ReadFrom for sending files with
// the system's own copy.
type statusWriter struct {
	http.ResponseWriter
	code    int
	wrote   bool
	errBody []byte // the start of what a failed request said
}

func (w *statusWriter) WriteHeader(c int) {
	if !w.wrote {
		w.code, w.wrote = c, true
	}
	w.ResponseWriter.WriteHeader(c)
}

func (w *statusWriter) Write(b []byte) (int, error) {
	if !w.wrote {
		w.wrote = true
	}
	if w.code >= 400 && w.errBody == nil {
		n := min(len(b), 300)
		w.errBody = append([]byte(nil), b[:n]...)
	}
	return w.ResponseWriter.Write(b)
}

func (w *statusWriter) ReadFrom(r io.Reader) (int64, error) {
	w.wrote = true
	return io.Copy(w.ResponseWriter, r)
}

func (w *statusWriter) Unwrap() http.ResponseWriter { return w.ResponseWriter }

// Hijack lets a WebSocket through when request logging is on (a module's streaming routes).
func (w *statusWriter) Hijack() (net.Conn, *bufio.ReadWriter, error) {
	return http.NewResponseController(w.ResponseWriter).Hijack()
}
func (w *statusWriter) Flush() {
	w.wrote = true
	if f, ok := w.ResponseWriter.(http.Flusher); ok {
		f.Flush()
	}
}

// redactQuery hides session tokens (media URLs carry one) so logs, which
// people attach to bug reports, never hold a working login.
func redactQuery(q string) string {
	if q == "" {
		return q
	}
	v, err := url.ParseQuery(q)
	if err != nil {
		return "(unreadable)"
	}
	// u: a part of a radio station. Sealed, but long, and of no use to anyone reading.
	// The rest are what the log's own net calls secret (logging.Redact), which looks for them
	// after a "?" or "&": a query by itself has neither before its first name, so a pairing's
	// check (k) or a watch party's seat (member) standing first went into the log as it was.
	changed := false
	for _, k := range secretQueryNames {
		if v.Has(k) {
			v.Set(k, "REDACTED")
			changed = true
		}
	}
	if !changed && !strings.Contains(q, "%") {
		return q // as it was sent, in its own order
	}
	return v.Encode()
}

// secretQueryNames are the query parameters that sign someone in, seat them or prove something.
var secretQueryNames = []string{"token", "st", "u", "k", "member", "code", "sid", "session", "sign", "hash", "ticket", "key", "secret", "password", "pin", "otp"}

// headers sets the browser protections every response gets: no MIME
// sniffing, no framing by other sites (clickjacking), no full URLs in
// Referer headers, and for the app itself a policy that only runs its own
// scripts.
func (s *Server) headers(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		h := w.Header()
		h.Set("X-Content-Type-Options", "nosniff")
		h.Set("Referrer-Policy", "same-origin")
		h.Set("X-Frame-Options", "SAMEORIGIN")
		if strings.HasPrefix(r.URL.Path, "/api/") {
			// Nothing the API sends is a page: whatever a file, feed or stream
			// turns out to hold, opening its address can't run it on this site.
			// Handlers with their own needs replace this.
			h.Set("Content-Security-Policy", apiCSP)
		} else {
			h.Set("Content-Security-Policy", appCSPFor(r))
			h.Set("Cross-Origin-Opener-Policy", "same-origin")
			h.Set("Permissions-Policy", appPermissions)
		}
		// Behind a proxy this server trusts, there's no TLS to see: it has the proxy's word.
		if c := clientFrom(r); r.TLS != nil && r.TLS.ServerName != "" || c.Proxied && c.Secure {
			h.Set("Strict-Transport-Security", hsts)
		}
		next.ServeHTTP(w, r)
	})
}

// hsts: a browser that used HTTPS here keeps using it. Only a week: an owner who
// turns HTTPS off again should not be locked out of their own server for long.
const hsts = "max-age=604800"

// appCSP: the web UI's own scripts only; artwork and podcast images may come
// from the internet, media and workers from blobs (HLS, PDF).
const appCSP = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data: blob: https:; " +
	"media-src 'self' blob:; connect-src 'self'; worker-src 'self' blob:; font-src 'self' data:; frame-src 'self'; " +
	"object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'self'"

// appPermissions: browser features the app has no use for. Whatever a bundle or a bug tried,
// it can't ask for the camera. Gamepads, full screen and picture-in-picture stay.
const appPermissions = "camera=(), microphone=(), geolocation=(), payment=(), usb=(), serial=(), bluetooth=(), hid=(), midi=(), display-capture=(), browsing-topics=()"

// apiCSP: a sandbox with no scripts, for everything under /api/.
const apiCSP = "default-src 'none'; frame-ancestors 'self'; sandbox"

// CORS: other apps (the mobile app, tools) may call the API with a bearer
// token, and the mobile app's own origins may also sign in. Cookies are never
// honoured across origins, and a web page elsewhere that carries no real token
// gets no answer it can read, so it can't list the profiles of a server it finds
// on the network of whoever is looking at it.
func (s *Server) cors(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if o := r.Header.Get("Origin"); o != "" && s.crossOrigin(r) && s.corsAllowed(r, o) {
			w.Header().Set("Access-Control-Allow-Origin", o)
			w.Header().Set("Access-Control-Allow-Headers", "Authorization, Content-Type, X-WMS-Token, X-WMS-Quality, X-WMS-Playback-Rate, If-Match, If-None-Match, "+
				"X-WMS-Platform, X-WMS-Form-Factor, X-WMS-Viewport, X-WMS-Locale, X-WMS-Capabilities, "+pairSecretHeader)
			w.Header().Set("Access-Control-Expose-Headers", "ETag")
			w.Header().Set("Access-Control-Allow-Methods", "GET, POST, PUT, DELETE, OPTIONS")
			w.Header().Set("Vary", "Origin")
		}
		if r.Method == http.MethodOptions {
			w.WriteHeader(204)
			return
		}
		next.ServeHTTP(w, r)
	})
}

// appOrigins are where the mobile app's pages come from. They are only ever
// the app itself: nothing on the internet can have these origins.
var appOrigins = map[string]bool{"capacitor://localhost": true, "ionic://localhost": true, "https://localhost": true}

func (s *Server) corsAllowed(r *http.Request, origin string) bool {
	if appOrigins[origin] {
		return true
	}
	// A preflight can't carry the token. The request it asks about is judged by its own.
	if r.Method == http.MethodOptions {
		h := strings.ToLower(r.Header.Get("Access-Control-Request-Headers"))
		return strings.Contains(h, "authorization") || strings.Contains(h, "x-wms-token")
	}
	return s.tokenInHeader(r)
}

// tokenInHeader: the request names, in a header, a token that belongs to a session here.
// Merely having the header proves nothing: any page can send "Authorization: x", and
// there are routes that need no sign-in and go by where the request came from.
func (s *Server) tokenInHeader(r *http.Request) bool {
	var toks []string
	if h := r.Header.Get("Authorization"); len(h) > 7 && strings.EqualFold(h[:7], "bearer ") {
		toks = append(toks, strings.TrimSpace(h[7:]))
	}
	if x := r.Header.Get("X-WMS-Token"); x != "" {
		toks = append(toks, x)
	}
	for _, tok := range toks {
		var err error
		if auth.IsStreamToken(tok) {
			_, err = s.Auth.ResolveStream(r.Context(), tok, r)
		} else {
			_, err = s.Auth.Resolve(r.Context(), tok)
		}
		if err == nil {
			return true
		}
	}
	return false
}

// csrf refuses state-changing requests that come from another origin (a form or
// script on another page), unless they hold a real token in a header, which a
// page elsewhere can't have taken from a cookie. Apps and the mobile client pass.
func (s *Server) csrf(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.Method {
		case http.MethodGet, http.MethodHead, http.MethodOptions:
			next.ServeHTTP(w, r)
			return
		}
		if s.crossOrigin(r) && !appOrigins[r.Header.Get("Origin")] && !s.tokenInHeader(r) {
			writeErr(w, 403, "cross-site request refused")
			return
		}
		next.ServeHTTP(w, r)
	})
}

// crossOrigin: the browser says the request comes from another origin. The
// page's own address is what the browser asked for, what a trusted proxy says
// it asked for, or the server's outside address.
func (s *Server) crossOrigin(r *http.Request) bool {
	public := ""
	if st := s.netState.Load(); st != nil {
		public = st.publicHost
	}
	return fromElsewhere(r, public)
}

func fromElsewhere(r *http.Request, publicHost string) bool {
	switch r.Header.Get("Sec-Fetch-Site") {
	case "same-origin", "none":
		return false
	case "same-site", "cross-site":
		return true
	}
	o := r.Header.Get("Origin")
	if o == "" || o == "null" {
		return o == "null"
	}
	u, err := url.Parse(o)
	if err != nil {
		return true
	}
	if strings.EqualFold(u.Host, r.Host) || strings.EqualFold(u.Host, clientFrom(r).ForwardedHost) {
		return false
	}
	return publicHost == "" || !strings.EqualFold(u.Host, publicHost)
}

func (s *Server) resolveUser(r *http.Request) *auth.User {
	u, _ := s.signedIn(r)
	return u
}

// signedIn finds the account and the token that signed this request in.
func (s *Server) signedIn(r *http.Request) (*auth.User, string) {
	// The first token that belongs to a session here wins (a stale cookie
	// must not hide a valid token).
	for i, tok := range auth.Tokens(r) {
		if i >= 4 {
			break
		}
		var u *auth.User
		var err error
		if auth.IsStreamToken(tok) {
			u, err = s.Auth.ResolveStream(r.Context(), tok, r)
		} else {
			u, err = s.Auth.Resolve(r.Context(), tok)
		}
		if err == nil && s.sessionCountsHere(r, u) {
			return u, tok
		}
	}
	return nil, ""
}

// sessionCountsHere: a sign-in with no password works only at home, as signing in does.
func (s *Server) sessionCountsHere(r *http.Request, u *auth.User) bool {
	return (!u.HomeOnly || clientFrom(r).Where.AtHome()) && remoteAllowed(r, u)
}

func (s *Server) requireUser(h http.HandlerFunc) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		u, tok := s.signedIn(r)
		if u == nil {
			u = s.resolveStream(r) // media addresses only; see stream_tokens.go
		}
		if u == nil {
			writeErr(w, 401, "authentication required")
			return
		}
		s.touchSession(r, tok)
		// What this profile may do, and whether it may play anything now (parental.go).
		w, r, done, ok := s.parentalGate(w, r, u)
		if !ok {
			return
		}
		if done != nil {
			defer done()
		}
		// A file sent to this account isn't for a cache in front of the server to keep for
		// the next person to ask for that address. Handlers that say more replace this.
		w.Header().Set("Cache-Control", "private")
		ctx := context.WithValue(context.WithValue(r.Context(), userKey, u), tokenKey, tok)
		// A page this account was given in the last few seconds is reused for the same request
		// (api_sdui.go, recentRenderFor); a change it makes, such as Watch later or Mark watched,
		// is something the next page must show. Forgotten before, and again after, so a page put
		// together while the change was being made isn't kept either.
		changes := r.Method != http.MethodGet && r.Method != http.MethodHead && r.Method != http.MethodOptions
		if changes {
			s.forgetRecent(u.ID)
		}
		h(w, r.WithContext(ctx))
		if changes {
			s.forgetRecent(u.ID)
		}
	})
}

func (s *Server) requireAdmin(h http.HandlerFunc) http.Handler {
	return s.requireUser(func(w http.ResponseWriter, r *http.Request) {
		if !userFrom(r).IsAdmin {
			writeErr(w, 403, "admin only")
			return
		}
		h(w, r)
	})
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

func writeJSON(w http.ResponseWriter, code int, v any) {
	w.Header().Set("Content-Type", "application/json; charset=utf-8")
	w.Header().Set("Cache-Control", "no-store")
	// Into memory first, which the encoder would do anyway: a value it can't write is then an
	// error someone can see, not a success with nothing in it.
	// The buffer is borrowed: nearly every answer the API gives comes through here.
	b := bufpool.Get()
	defer bufpool.Put(b)
	if err := json.NewEncoder(b).Encode(v); err != nil {
		slog.Error("an answer could not be written", "cat", "http", "err", err)
		w.WriteHeader(500)
		_, _ = w.Write([]byte(`{"error":"Something went wrong on the server. It is in the log."}` + "\n"))
		return
	}
	w.WriteHeader(code)
	_, _ = w.Write(b.Bytes())
}

func writeErr(w http.ResponseWriter, code int, msg string) {
	writeJSON(w, code, map[string]any{"error": msg})
}

func readJSON(r *http.Request, v any) error {
	return readJSONUpTo(r, v, maxJSONBody)
}

// readJSONUpTo is readJSON for the few requests that are longer than most.
func readJSONUpTo(r *http.Request, v any, limit int64) error {
	defer r.Body.Close()
	dec := json.NewDecoder(io.LimitReader(r.Body, limit))
	if err := dec.Decode(v); err != nil && !errors.Is(err, io.EOF) {
		return err
	}
	return nil
}

func pathInt(r *http.Request, name string) (int64, bool) {
	n, err := strconv.ParseInt(r.PathValue(name), 10, 64)
	return n, err == nil
}

func qInt(r *http.Request, name string, def int) int {
	if v := r.URL.Query().Get(name); v != "" {
		if n, err := strconv.Atoi(v); err == nil {
			return n
		}
	}
	return def
}

func qBool(r *http.Request, name string) bool {
	v := strings.ToLower(r.URL.Query().Get(name))
	return v == "1" || v == "true" || v == "yes"
}
