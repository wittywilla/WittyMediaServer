// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"github.com/wittywilla/wittymediaserver/internal/i18n"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/backup"
	"github.com/wittywilla/wittymediaserver/internal/config"
	"github.com/wittywilla/wittymediaserver/internal/logging"
	"github.com/wittywilla/wittymediaserver/internal/sysinfo"
	"github.com/wittywilla/wittymediaserver/internal/tasks"
)

// Settings, Backup: a ZIP of the server's data and metadata, and bringing one back. One
// job at a time. Bringing one back works from first-time setup too, where there's no
// account to ask for, under the same rule as making the first account: on the home
// network, or with the setup code.

func init() { secretSettings = append(secretSettings, backupKeySetting) }

const (
	backupKeySetting      = "backupKey"
	backupScheduleSetting = "backupSchedule"
	backupLastSetting     = "backupLast"
	backupSinceSetting    = "backupSince" // when the schedule was set or changed
	backupLastErrSetting  = "backupLastError"
	backupFolderSetting   = "backupFolder"
	backupLinkLife        = 10 * time.Minute
	inspectionLife        = time.Hour
	uploadPrefix          = "wms-backup-upload-"
	// firstRunUploads is how many can wait at once from someone with no account.
	firstRunUploads = 3
)

// backupState is the job going, and what checking an archive found.
type backupState struct {
	mu         sync.Mutex
	job        backupJob
	cancel     context.CancelFunc
	inspection *backup.Inspection
	inspected  string
	checkedAt  time.Time
	links      map[string]backupLink
	poke       chan struct{}
	last       *backup.Result
	// soonest is how long a backup that's already due waits after a start or a change: a minute,
	// so not all at once as the server starts. Tests set it before the schedule starts.
	soonest time.Duration
}

type backupLink struct {
	name  string
	until time.Time
}

// backupJob is what the page shows.
type backupJob struct {
	Kind          string             `json:"kind,omitempty"` // create, inspect or restore
	Running       bool               `json:"running"`
	Phase         string             `json:"phase,omitempty"`
	Done          int64              `json:"done"`
	Total         int64              `json:"total"`
	Item          string             `json:"item,omitempty"`
	Error         string             `json:"error,omitempty"`
	NeedsPassword bool               `json:"needsPassword,omitempty"`
	Refused       bool               `json:"refused,omitempty"`
	File          string             `json:"file,omitempty"`
	Result        string             `json:"result,omitempty"`
	Problems      []string           `json:"problems,omitempty"`
	Inspection    *backup.Inspection `json:"inspection,omitempty"`
	Restarting    bool               `json:"restarting,omitempty"`
}

// backupRoutes adds the routes.
func (s *Server) backupRoutes(m *http.ServeMux) {
	m.Handle("GET /api/backup", s.adminOrFirstRun(s.handleBackupView))
	m.Handle("GET /api/backup/estimate", s.requireAdmin(s.handleBackupEstimate))
	m.Handle("POST /api/backup/create", s.requireAdmin(s.handleBackupCreate))
	m.Handle("POST /api/backup/cancel", s.adminOrFirstRun(s.handleBackupCancel))
	m.Handle("PUT /api/backup/schedule", s.requireAdmin(s.handleBackupSchedule))
	m.Handle("PUT /api/backup/folder", s.requireAdmin(s.handleBackupFolder))
	m.Handle("DELETE /api/backup/files/{name}", s.requireAdmin(s.handleBackupDelete))
	m.Handle("POST /api/backup/files/{name}/link", s.requireAdmin(s.handleBackupLink))
	m.HandleFunc("GET /api/backup/download", s.handleBackupDownload)
	m.Handle("POST /api/backup/restore/upload", s.adminOrFirstRun(s.handleBackupUpload))
	m.Handle("POST /api/backup/restore/inspect", s.adminOrFirstRun(s.handleBackupInspect))
	m.Handle("POST /api/backup/restore/start", s.adminOrFirstRun(s.handleBackupRestore))
	m.Handle("DELETE /api/backup/restore/request", s.adminOrFirstRun(s.handleBackupRestoreCancel))
	m.Handle("POST /api/backup/undo", s.requireAdmin(s.handleBackupUndo))
}

// adminOrFirstRun lets an administrator in, or, while the server has no accounts, anyone
// allowed to make the first one: a restore can bring accounts of its own, so it asks for the
// same as setup. Once there's an account it's administrators only.
func (s *Server) adminOrFirstRun(h http.HandlerFunc) http.Handler {
	admin := s.requireAdmin(h)
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if !s.Auth.NoAccounts(r.Context()) {
			admin.ServeHTTP(w, r)
			return
		}
		// A restore brings its own administrators, so it asks what setting up asks.
		if s.setupNeedsCode(r) {
			// Only a wrong code counts: the restore page sends the right one with every request
			// it makes, and counting those had its sixth refused as too many wrong codes.
			k := "setup|" + addressKey(r)
			if d := s.logins.wait(k); d > 0 {
				w.Header().Set("Retry-After", strconv.Itoa(int(d.Seconds())+1))
				writeErr(w, 429, "Too many wrong setup codes. Try again later.")
				return
			}
			if !s.setupCodeOK(r.Header.Get("X-Setup-Code")) {
				s.logins.begin(k, freeTriesPerName)
				s.Log.WarnContext(r.Context(), "restore refused: wrong setup code", "cat", "auth", "from", addressKey(r))
				writeErr(w, 403, "Restoring from another device takes the setup code. It's on the server's console (for Docker, in docker logs), and in setup-code.txt in its data folder.")
				return
			}
		}
		h(w, r)
	})
}

func (s *Server) backupFolders() backup.Folders {
	return backup.Folders{Data: s.Cfg.DataDir, Images: s.Cfg.ImagesDir, Store: s.DB.GetSetting(context.Background(), backupFolderSetting, "")}
}

// PUT /api/backup/folder {folder, current, code}: where backups are kept. It takes your own
// password (and code), as backups hold everyone's account. An empty folder is the data
// folder's own. The folder must already be there; it gets a marker file, so a drive that
// isn't plugged in later isn't mistaken for it.
func (s *Server) handleBackupFolder(w http.ResponseWriter, r *http.Request) {
	var b struct {
		Folder  string `json:"folder"`
		Current string `json:"current"`
		Code    string `json:"code"`
	}
	if err := readJSON(r, &b); err != nil {
		writeErr(w, 400, err.Error())
		return
	}
	if !s.confirmOwner(w, r, b.Current, b.Code) {
		return
	}
	ctx := r.Context()
	rules := backup.FolderRules{Data: s.Cfg.DataDir,
		Protect: []string{config.ProgramDir(), s.Cfg.CacheDir, s.Cfg.ImagesDir, s.Cfg.TranscodeDir, s.Cfg.LogDir}}
	if s.Store != nil {
		if roots, err := s.Store.LibraryRoots(ctx); err == nil {
			rules.Media = roots
		}
	}
	clean, err := backup.CheckFolder(b.Folder, rules)
	if err != nil {
		writeErr(w, 400, err.Error())
		return
	}
	if err := s.DB.SetSetting(ctx, backupFolderSetting, clean); err != nil {
		writeErr(w, 500, err.Error())
		return
	}
	s.Log.InfoContext(ctx, "the backup folder changed", "cat", "server", "folder", clean, "by", userFrom(r).Name)
	s.handleBackupView(w, r)
}

// BackupSecretSettings are the settings a backup with no password leaves out.
func BackupSecretSettings() []string { return append([]string{}, secretSettings...) }

// BackupScrubSettings are the settings a backup with no password keeps with
// the secrets inside them taken out.
func BackupScrubSettings() map[string]func(string) string {
	return map[string]func(string) string{p2pSettingKey: scrubP2PSetting}
}

// BackupSecretWords name the secrets a backup without a password leaves out, in a restore's summary.
func BackupSecretWords() map[string]string {
	return map[string]string{
		p2pSeedKey:       i18n.T("the peer-to-peer connection key, so this server's connection ID stays the same"),
		"serverId":       i18n.T("this server's identity, which the apps recognise it by"),
		"tmdbKey":        i18n.T("the TMDB key"),
		"tvdbKey":        i18n.T("the TVDB key"),
		"tvdbPin":        i18n.T("the TVDB PIN"),
		"guideKey":       i18n.T("the TV guide's key"),
		backupKeySetting: i18n.T("the password for scheduled backups"),
		p2pSettingKey:    i18n.T("the access keys of your WittyRelays"),
	}
}

// BackupStageOptions are what a restore keeps this machine's own secrets by (backup, keep_live.go).
func BackupStageOptions(o backup.StageOptions) backup.StageOptions {
	o.SecretSettings, o.ScrubSettings, o.SecretWords = BackupSecretSettings(), BackupScrubSettings(), BackupSecretWords()
	return o
}

// NoteRestore is told how the restore at this start went.
func (s *Server) NoteRestore(r *backup.Result) {
	s.backup.mu.Lock()
	s.backup.last = r
	s.backup.mu.Unlock()
}

type backupSchedule struct {
	Frequency string   `json:"frequency"` // off, daily or weekly
	Hour      int      `json:"hour"`
	Weekday   int      `json:"weekday"`
	Keep      int      `json:"keep"`
	Parts     []string `json:"parts"`
	Protected bool     `json:"protected"`
}

func (s *Server) loadBackupSchedule(ctx context.Context) backupSchedule {
	sc := backupSchedule{Frequency: "off", Hour: 3, Keep: 7, Parts: backup.DefaultParts()}
	if v := s.DB.GetSetting(ctx, backupScheduleSetting, ""); v != "" {
		if err := json.Unmarshal([]byte(v), &sc); err != nil {
			s.Log.Warn("the backup schedule can't be read", "cat", "server", "err", err)
		}
	}
	sc.Protected = s.DB.GetSetting(ctx, backupKeySetting, "") != ""
	return sc
}

type backupView struct {
	Parts  []backup.Part `json:"parts"`
	Files  []backup.Info `json:"files"`
	Folder string        `json:"folder"`
	// Chosen is the folder an administrator typed, if any, and FolderProblem why a backup
	// can't be made there now (a drive that isn't plugged in).
	Chosen        string         `json:"chosenFolder,omitempty"`
	DefaultFolder string         `json:"defaultFolder,omitempty"`
	FolderProblem string         `json:"folderProblem,omitempty"`
	Schedule      backupSchedule `json:"schedule"`
	LastAuto      int64          `json:"lastAuto,omitempty"`
	LastErr       string         `json:"lastError,omitempty"`
	Job           backupJob      `json:"job"`
	// P2PKeyNote: while connections from away are on, a backup made without a password can't keep the
	// server's connection ID, and the screen says so (p2p_key_notice.go).
	P2PKeyNote string              `json:"p2pKeyNote,omitempty"`
	Pending    *backup.Request     `json:"pending,omitempty"`
	Last       *backup.Result      `json:"last,omitempty"`
	Safety     []backup.SafetyCopy `json:"safety"`
	CanRestart bool                `json:"canRestart"`
	TwoFactor  bool                `json:"twoFactor"`
	FirstRun   bool                `json:"firstRun"`
}

// GET /api/backup: what's kept, what's scheduled and what's going on.
func (s *Server) handleBackupView(w http.ResponseWriter, r *http.Request) {
	ctx := r.Context()
	f := s.backupFolders()
	st := &s.backup
	st.mu.Lock()
	job := st.job
	st.mu.Unlock()
	v := backupView{Parts: backup.Parts(), Files: backup.List(f), Folder: f.ArchiveDir(), Chosen: f.Store, DefaultFolder: f.Dir(), Job: job, Pending: backup.Pending(f), Last: backup.Last(f), Safety: backup.SafetyCopies(f), CanRestart: s.Restart != nil}
	v.P2PKeyNote = s.p2pBackupKeyNote(r.Context())
	if u := userFrom(r); u != nil {
		v.TwoFactor = u.TwoFactor
		v.Schedule = s.loadBackupSchedule(ctx)
		if n, err := strconv.ParseInt(s.DB.GetSetting(ctx, backupLastSetting, "0"), 10, 64); err == nil {
			v.LastAuto = n
		}
		v.LastErr = s.DB.GetSetting(ctx, backupLastErrSetting, "")
		if err := f.StoreReady(); err != nil {
			v.FolderProblem = err.Error()
		}
	} else {
		v.FirstRun = true
		v.Parts, v.Folder, v.Chosen, v.DefaultFolder = backup.Parts(), "", "", ""
	}
	writeJSON(w, 200, v)
}

// GET /api/backup/estimate: about how large each part is. It walks folders, so it's
// asked for apart from the page itself.
func (s *Server) handleBackupEstimate(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, 200, map[string]any{"parts": backup.Estimate(r.Context(), s.backupFolders(), s.DB.DB)})
}

// beginBackup claims the one slot.
func (s *Server) beginBackup(kind string) (context.Context, bool) {
	st := &s.backup
	st.mu.Lock()
	defer st.mu.Unlock()
	if st.job.Running {
		return nil, false
	}
	ctx, cancel := context.WithCancel(context.Background())
	st.cancel = cancel
	st.job = backupJob{Kind: kind, Running: true, Phase: "Starting"}
	return ctx, true
}

func (s *Server) backupProgress(t *tasks.Handle) func(backup.Step) {
	st := &s.backup
	return func(p backup.Step) {
		st.mu.Lock()
		st.job.Phase, st.job.Done, st.job.Total, st.job.Item = p.Phase, p.Done, p.Total, p.Item
		st.mu.Unlock()
		if t != nil {
			t.Phase(p.Phase)
			if p.Total > 0 {
				t.Progress(p.Done, p.Total)
			}
		}
	}
}

func (s *Server) endBackup(change func(j *backupJob)) {
	st := &s.backup
	st.mu.Lock()
	st.job.Running, st.job.Phase, st.job.Item = false, "", ""
	change(&st.job)
	if st.cancel != nil {
		st.cancel()
		st.cancel = nil
	}
	st.mu.Unlock()
}

// startCreate makes a backup in the background.
func (s *Server) startCreate(parts []string, password string, key *backup.Key, auto bool, by tasks.By) error {
	ctx, ok := s.beginBackup("create")
	if !ok {
		return errBackupBusy
	}
	cancel := s.backup.cancel
	title := "Backing up"
	if auto {
		title = "Scheduled backup"
	}
	t := s.Tasks.Start(tasks.Spec{Type: tasks.TypeBackup, Title: title, Unit: "bytes", By: by, Cancel: cancel, AdminOnly: true})
	log := s.Log.With("cat", "server", "session", logging.NewID("backup"))
	logging.Go("backup", func() {
		var problems []string
		out, man, err := backup.Create(ctx, backup.Options{Folders: s.backupFolders(), Parts: parts, LiveDB: s.DB.DB, Password: password, Key: key,
			SecretSettings: BackupSecretSettings(), ScrubSettings: BackupScrubSettings(), ServerVersion: s.Version, Auto: auto, Progress: s.backupProgress(t),
			Problem: func(file, why string) {
				problems = append(problems, file+": "+why)
				t.Problem(file, why)
			}})
		if err != nil {
			if !errors.Is(err, context.Canceled) {
				log.Error("a backup failed", "err", err)
			}
			if auto {
				s.setBackupSetting(backupLastErrSetting, err.Error())
			}
			t.Finish(err)
			s.endBackup(func(j *backupJob) {
				if errors.Is(err, context.Canceled) {
					j.Error = "The backup was stopped. Nothing was kept."
				} else {
					j.Error = err.Error()
				}
			})
			return
		}
		name := filepath.Base(out)
		st, _ := os.Stat(out)
		var size int64
		if st != nil {
			size = st.Size()
		}
		log.Info("a backup was made", "name", name, "bytes", size, "protected", man.Protected, "auto", auto)
		if auto {
			s.setBackupSetting(backupLastSetting, strconv.FormatInt(time.Now().Unix(), 10))
			s.setBackupSetting(backupLastErrSetting, "")
			keep := s.loadBackupSchedule(context.Background()).Keep
			if removed := backup.Prune(s.backupFolders(), keep); len(removed) > 0 {
				log.Info("old scheduled backups were removed", "count", len(removed))
			}
		}
		result := i18n.F("Backed up {len} files.", "len", len(man.Files))
		t.Result(result)
		t.Finish(nil)
		s.endBackup(func(j *backupJob) { j.File, j.Result, j.Problems = name, result, problems })
	}, "cat", "server")
	return nil
}

func (s *Server) setBackupSetting(key, value string) {
	if err := s.DB.SetSetting(context.Background(), key, value); err != nil {
		s.Log.Warn("could not save a backup setting", "cat", "server", "key", key, "err", err)
	}
}

var errBackupBusy = errors.New("a backup or restore is already running")

// POST /api/backup/create {parts, password}
func (s *Server) handleBackupCreate(w http.ResponseWriter, r *http.Request) {
	var b struct {
		Parts    []string `json:"parts"`
		Password string   `json:"password"`
	}
	if err := readJSON(r, &b); err != nil {
		writeErr(w, 400, err.Error())
		return
	}
	parts, err := backup.CleanParts(b.Parts)
	if err != nil {
		writeErr(w, 400, err.Error())
		return
	}
	if b.Password != "" && len(b.Password) < backup.MinPassword {
		writeErr(w, 400, fmt.Sprintf("use a password of at least %d characters", backup.MinPassword))
		return
	}
	// A chosen folder on a drive that isn't plugged in: said now, rather than in the job.
	if err := s.backupFolders().StoreReady(); err != nil {
		writeErr(w, 409, err.Error())
		return
	}
	if err := s.startCreate(parts, b.Password, nil, false, byUser(userFrom(r))); err != nil {
		writeErr(w, 409, err.Error())
		return
	}
	writeJSON(w, 202, map[string]any{"started": true})
}

// POST /api/backup/cancel
func (s *Server) handleBackupCancel(w http.ResponseWriter, _ *http.Request) {
	st := &s.backup
	st.mu.Lock()
	if st.cancel != nil {
		st.cancel()
	}
	st.mu.Unlock()
	writeJSON(w, 200, map[string]any{"ok": true})
}

// DELETE /api/backup/files/{name} {password, code}: a backup is the way back from whatever a
// stolen session does to everything else, so it takes more than the session to remove one.
func (s *Server) handleBackupDelete(w http.ResponseWriter, r *http.Request) {
	if _, err := s.backupFolders().PathOf(r.PathValue("name")); err != nil {
		writeErr(w, 404, "no such backup")
		return
	}
	var body resetBody
	if err := readJSON(r, &body); err != nil {
		writeErr(w, 400, err.Error())
		return
	}
	if !s.resetAllowed(w, r, body) {
		return
	}
	if err := backup.Delete(s.backupFolders(), r.PathValue("name")); err != nil {
		writeErr(w, 404, "no such backup")
		return
	}
	s.Log.InfoContext(r.Context(), "a backup was deleted", "cat", "server", "name", r.PathValue("name"), "by", userFrom(r).Name)
	writeJSON(w, 200, map[string]any{"ok": true})
}

// POST /api/backup/files/{name}/link {password, code}: a short-lived address to download it, as
// a backup can be far too large for the app to hold in memory on its way to a file. A backup
// holds every account's password hash, and one with a password every secret on the server,
// sealed with a password whoever made it chose. So the password is asked for again here: this
// is the one way a backup leaves the server, and a stolen session mustn't be able to use it.
func (s *Server) handleBackupLink(w http.ResponseWriter, r *http.Request) {
	name := r.PathValue("name")
	if _, err := s.backupFolders().PathOf(name); err != nil {
		writeErr(w, 404, "no such backup")
		return
	}
	var body resetBody
	if err := readJSON(r, &body); err != nil {
		writeErr(w, 400, err.Error())
		return
	}
	if !s.resetAllowed(w, r, body) {
		return
	}
	b := make([]byte, 24)
	if _, err := rand.Read(b); err != nil {
		writeErr(w, 500, err.Error())
		return
	}
	token := hex.EncodeToString(b)
	st := &s.backup
	st.mu.Lock()
	if st.links == nil {
		st.links = map[string]backupLink{}
	}
	now := time.Now()
	for k, l := range st.links {
		if now.After(l.until) {
			delete(st.links, k)
		}
	}
	st.links[token] = backupLink{name: name, until: now.Add(backupLinkLife)}
	st.mu.Unlock()
	s.Log.InfoContext(r.Context(), "a backup is being downloaded", "cat", "server", "name", name, "by", userFrom(r).Name)
	writeJSON(w, 200, map[string]any{"url": "/api/backup/download?st=" + token})
}

// GET /api/backup/download?st=: the file. The ticket is the permission: one backup, for a few minutes.
func (s *Server) handleBackupDownload(w http.ResponseWriter, r *http.Request) {
	st := &s.backup
	st.mu.Lock()
	l, ok := st.links[r.URL.Query().Get("st")]
	st.mu.Unlock()
	if !ok || time.Now().After(l.until) {
		writeErr(w, 401, "this download link has run out. Press Download again")
		return
	}
	p, err := s.backupFolders().PathOf(l.name)
	if err != nil {
		writeErr(w, 404, "no such backup")
		return
	}
	f, err := os.Open(p)
	if err != nil {
		writeErr(w, 404, "no such backup")
		return
	}
	defer f.Close()
	fi, err := f.Stat()
	if err != nil {
		writeErr(w, 404, "no such backup")
		return
	}
	w.Header().Set("Content-Type", "application/zip")
	w.Header().Set("Content-Disposition", `attachment; filename="`+l.name+`"`)
	w.Header().Set("Cache-Control", "no-store")
	w.Header().Set("X-Content-Type-Options", "nosniff")
	http.ServeContent(w, r, l.name, fi.ModTime(), f)
}

// PUT /api/backup/schedule {frequency, hour, weekday, keep, parts, password, clearPassword}
func (s *Server) handleBackupSchedule(w http.ResponseWriter, r *http.Request) {
	var b struct {
		backupSchedule
		Password      string `json:"password"`
		ClearPassword bool   `json:"clearPassword"`
		// Your own password and code, to keep fewer: that removes backups at the next run.
		Current string `json:"current"`
		Code    string `json:"code"`
	}
	if err := readJSON(r, &b); err != nil {
		writeErr(w, 400, err.Error())
		return
	}
	switch b.Frequency {
	case "off", "daily", "weekly":
	default:
		writeErr(w, 400, "choose off, daily or weekly")
		return
	}
	if b.Hour < 0 || b.Hour > 23 || b.Weekday < 0 || b.Weekday > 6 {
		writeErr(w, 400, "that isn't a time")
		return
	}
	if b.Keep < 1 || b.Keep > 365 {
		writeErr(w, 400, "keep between 1 and 365 backups")
		return
	}
	parts, err := backup.CleanParts(b.Parts)
	if err != nil {
		writeErr(w, 400, err.Error())
		return
	}
	ctx := r.Context()
	if b.Keep < s.loadBackupSchedule(ctx).Keep && !s.confirmOwner(w, r, b.Current, b.Code) {
		return
	}
	sc := backupSchedule{Frequency: b.Frequency, Hour: b.Hour, Weekday: b.Weekday, Keep: b.Keep, Parts: parts}
	js, err := json.Marshal(sc)
	if err != nil {
		writeErr(w, 500, err.Error())
		return
	}
	switch {
	case b.Password != "":
		key, err := backup.DeriveKey(b.Password)
		if err != nil {
			writeErr(w, 400, err.Error())
			return
		}
		kb, err := json.Marshal(key)
		if err != nil {
			writeErr(w, 500, err.Error())
			return
		}
		if err := s.DB.SetSetting(ctx, backupKeySetting, string(kb)); err != nil {
			writeErr(w, 500, err.Error())
			return
		}
	case b.ClearPassword:
		if err := s.DB.SetSetting(ctx, backupKeySetting, ""); err != nil {
			writeErr(w, 500, err.Error())
			return
		}
	}
	// When it was set, or its times changed: what the first backup is counted from, so one
	// missed while the machine was off is caught up on (see StartBackupSchedule).
	if prev := s.loadBackupSchedule(ctx); b.Frequency != "off" && (prev.Frequency != b.Frequency || prev.Hour != b.Hour || prev.Weekday != b.Weekday ||
		s.DB.GetSetting(ctx, backupSinceSetting, "") == "") {
		if err := s.DB.SetSetting(ctx, backupSinceSetting, strconv.FormatInt(time.Now().Unix(), 10)); err != nil {
			writeErr(w, 500, err.Error())
			return
		}
	}
	if err := s.DB.SetSetting(ctx, backupScheduleSetting, string(js)); err != nil {
		writeErr(w, 500, err.Error())
		return
	}
	s.pokeBackupSchedule()
	s.Log.InfoContext(ctx, "the backup schedule changed", "cat", "server", "frequency", b.Frequency, "by", userFrom(r).Name)
	writeJSON(w, 200, s.loadBackupSchedule(ctx))
}

func (s *Server) pokeBackupSchedule() {
	st := &s.backup
	st.mu.Lock()
	ch := st.poke
	st.mu.Unlock()
	if ch != nil {
		select {
		case ch <- struct{}{}:
		default:
		}
	}
}

// nextBackup says when a schedule next falls due, after a time.
func nextBackup(sc backupSchedule, last, now time.Time) (time.Time, bool) {
	if sc.Frequency != "daily" && sc.Frequency != "weekly" {
		return time.Time{}, false
	}
	base := last
	if base.IsZero() {
		base = now
	}
	at := time.Date(base.Year(), base.Month(), base.Day(), sc.Hour, 0, 0, 0, base.Location())
	for !at.After(base) || (sc.Frequency == "weekly" && int(at.Weekday()) != sc.Weekday) {
		at = at.AddDate(0, 0, 1)
	}
	return at, true
}

// StartBackupSchedule keeps the schedule. It sleeps until something is due or the
// schedule changes, so a server with none does nothing at all.
func (s *Server) StartBackupSchedule(ctx context.Context) {
	st := &s.backup
	st.mu.Lock()
	st.poke = make(chan struct{}, 1)
	poke := st.poke
	soonest := st.soonest
	st.mu.Unlock()
	if soonest == 0 {
		soonest = time.Minute
	}
	// What a backup cut off left in the folder chosen for backups: its work folder holds a whole
	// copy of the database that no password protects, on what is often another drive or a share.
	// Now, and once more when anything a crash just left is old enough to be told from a backup
	// the command line is making this minute.
	logging.Go("backup leftovers", func() {
		backup.CleanLeftovers(s.backupFolders())
		select {
		case <-ctx.Done():
		case <-time.After(11 * time.Minute):
			backup.CleanLeftovers(s.backupFolders())
		}
	}, "cat", "server")
	logging.Loop("backup schedule", func() {
		for {
			sc := s.loadBackupSchedule(ctx)
			var last time.Time
			if n, err := strconv.ParseInt(s.DB.GetSetting(ctx, backupLastSetting, "0"), 10, 64); err == nil && n > 0 {
				last = time.Unix(n, 0)
			}
			// Before its first backup a schedule is counted from when it was set, not from now:
			// counted from now, every start put the first one off to the next time round, and a
			// machine never on at that hour never made one. A schedule from before this was
			// kept is counted from the first look at it.
			if on := sc.Frequency == "daily" || sc.Frequency == "weekly"; on && last.IsZero() {
				if n, err := strconv.ParseInt(s.DB.GetSetting(ctx, backupSinceSetting, "0"), 10, 64); err == nil && n > 0 {
					last = time.Unix(n, 0)
				} else {
					s.setBackupSetting(backupSinceSetting, strconv.FormatInt(time.Now().Unix(), 10))
				}
			}
			due, on := nextBackup(sc, last, time.Now())
			var wait <-chan time.Time
			if on {
				d := time.Until(due)
				if d < soonest {
					d = soonest
				}
				wait = time.After(d)
			}
			select {
			case <-ctx.Done():
				return
			case <-poke:
				continue
			case <-wait:
			}
			var key *backup.Key
			if v := s.DB.GetSetting(ctx, backupKeySetting, ""); v != "" {
				key = &backup.Key{}
				if err := json.Unmarshal([]byte(v), key); err != nil {
					s.Log.Error("the scheduled backup's password can't be read: no backup was made", "cat", "server", "err", err)
					s.setBackupSetting(backupLastErrSetting, i18n.T("The saved password can't be read. Set it again."))
					s.setBackupSetting(backupLastSetting, strconv.FormatInt(time.Now().Unix(), 10))
					continue
				}
			}
			if err := s.startCreate(sc.Parts, "", key, true, tasks.By{}); err != nil {
				// Something else is running: look again soon.
				select {
				case <-ctx.Done():
					return
				case <-time.After(10 * time.Minute):
				}
				continue
			}
			s.setBackupSetting(backupLastSetting, strconv.FormatInt(time.Now().Unix(), 10))
		}
	}, "cat", "server")
}

// ---------------------------------------------------------------- restoring

// POST /api/backup/restore/upload?name=: an archive from this browser, as the body. It's
// kept in the backups folder under a name of its own, and looked at when asked.
func (s *Server) handleBackupUpload(w http.ResponseWriter, r *http.Request) {
	_ = http.NewResponseController(w).SetReadDeadline(time.Time{}) // a backup can take as long as it takes
	f := s.backupFolders()
	if err := os.MkdirAll(f.Dir(), 0o700); err != nil {
		writeErr(w, 500, err.Error())
		return
	}
	// Nothing says how long a body is unless it wants to, and during first-time setup this is
	// from someone with no account. So it stops at what the disk has to spare, whatever it said.
	if free := sysinfo.FreeBytes(f.Dir()); free >= 0 {
		room := free - uploadFreeFloor
		if room <= 0 || r.ContentLength > room {
			writeErr(w, 507, fmt.Sprintf("there isn't room for this file: the drive has %d MB free, and the server keeps %d MB of that for itself", free>>20, uploadFreeFloor>>20))
			return
		}
		r.Body = http.MaxBytesReader(w, r.Body, room)
	}
	if userFrom(r) == nil {
		if backup.CountUploads(f, uploadPrefix) >= firstRunUploads {
			writeErr(w, 409, "there are already backups waiting here. Restore one, or remove them from the backups folder")
			return
		}
	}
	// A name of its own: one that was checked can't be replaced by the next to arrive.
	unique := make([]byte, 6)
	if _, err := rand.Read(unique); err != nil {
		writeErr(w, 500, err.Error())
		return
	}
	name := uploadPrefix + time.Now().Format("20060102-150405") + "-" + hex.EncodeToString(unique) + ".zip"
	dst := filepath.Join(f.Dir(), name)
	tmp, err := os.CreateTemp(f.Dir(), ".backup-upload-*.tmp")
	if err != nil {
		writeErr(w, 500, err.Error())
		return
	}
	defer func() {
		tmp.Close()
		_ = os.Remove(tmp.Name())
	}()
	_ = tmp.Chmod(0o600)
	n, err := io.Copy(tmp, r.Body)
	if err != nil {
		var tooBig *http.MaxBytesError
		if errors.As(err, &tooBig) {
			writeErr(w, 507, "there isn't room for this file on the server's drive")
			return
		}
		writeErr(w, 400, "the upload stopped part way: "+err.Error())
		return
	}
	if err := tmp.Close(); err != nil {
		writeErr(w, 500, err.Error())
		return
	}
	if err := os.Rename(tmp.Name(), dst); err != nil {
		writeErr(w, 500, err.Error())
		return
	}
	s.Log.InfoContext(r.Context(), "a backup was uploaded", "cat", "server", "name", name, "bytes", n)
	writeJSON(w, 200, map[string]any{"file": name, "size": n})
}

// POST /api/backup/restore/inspect {file, password}: checks an archive from end to end,
// in the background. Nothing changes.
func (s *Server) handleBackupInspect(w http.ResponseWriter, r *http.Request) {
	var b struct {
		File     string `json:"file"`
		Password string `json:"password"`
	}
	if err := readJSON(r, &b); err != nil {
		writeErr(w, 400, err.Error())
		return
	}
	f := s.backupFolders()
	p, err := f.PathOf(b.File)
	if err != nil {
		writeErr(w, 404, "no such backup")
		return
	}
	ctx, ok := s.beginBackup("inspect")
	if !ok {
		writeErr(w, 409, errBackupBusy.Error())
		return
	}
	st := &s.backup
	st.mu.Lock()
	cancel, old := st.cancel, st.inspection
	st.inspection, st.inspected, st.job.File = nil, "", b.File
	st.mu.Unlock()
	old.Close()
	t := s.Tasks.Start(tasks.Spec{Type: tasks.TypeBackup, Title: "Checking a backup", Unit: "bytes", By: byUser(userFrom(r)), Cancel: cancel, AdminOnly: true})
	logging.Go("backup check", func() {
		in, err := backup.Inspect(ctx, p, b.Password, f, s.backupProgress(t))
		if err != nil {
			var refusal *backup.Refusal
			refused := errors.As(err, &refusal)
			needs := backup.IsWrongPassword(err)
			if refused {
				s.Log.Warn("a backup was refused", "cat", "server", "file", b.File, "why", err.Error())
				// What was only just uploaded to be checked doesn't stay on this server.
				if strings.HasPrefix(b.File, uploadPrefix) {
					if rerr := backup.Delete(f, b.File); rerr != nil {
						s.Log.Warn("could not remove a refused upload", "cat", "server", "file", b.File, "err", rerr)
					}
				}
			}
			t.Finish(err)
			s.endBackup(func(j *backupJob) {
				j.Error, j.Refused, j.NeedsPassword = err.Error(), refused, needs
				j.Inspection = nil
			})
			return
		}
		t.Result("The backup checked out.")
		t.Finish(nil)
		st.mu.Lock()
		st.inspection, st.inspected, st.checkedAt = in, b.File, time.Now()
		st.mu.Unlock()
		s.endBackup(func(j *backupJob) {
			j.Inspection = in
			j.File = b.File
		})
		time.AfterFunc(inspectionLife, func() { s.forgetInspection(in) })
	}, "cat", "server")
	writeJSON(w, 202, map[string]any{"started": true})
}

// forgetInspection clears up one nobody went on with. An inspection holds a decrypted copy.
func (s *Server) forgetInspection(in *backup.Inspection) {
	st := &s.backup
	st.mu.Lock()
	stale := st.inspection == in && !st.job.Running
	if stale {
		st.inspection, st.inspected = nil, ""
		st.job.Inspection = nil
	}
	st.mu.Unlock()
	if stale {
		in.Close()
	}
}

// POST /api/backup/restore/start {parts, confirm: "RESTORE", password, code}. An
// administrator's password is asked for again. It's unpacked in the background, and the
// server restarts to swap it in.
func (s *Server) handleBackupRestore(w http.ResponseWriter, r *http.Request) {
	var b struct {
		resetBody
		Parts []string `json:"parts"`
	}
	if err := readJSON(r, &b); err != nil {
		writeErr(w, 400, err.Error())
		return
	}
	if b.Confirm != "RESTORE" {
		writeErr(w, 400, "type RESTORE to confirm")
		return
	}
	if userFrom(r) != nil && !s.resetAllowed(w, r, b.resetBody) {
		return
	}
	st := &s.backup
	st.mu.Lock()
	in := st.inspection
	st.mu.Unlock()
	if in == nil {
		writeErr(w, 409, "check the backup first")
		return
	}
	if _, err := backup.CleanParts(b.Parts); err != nil {
		writeErr(w, 400, err.Error())
		return
	}
	ctx, ok := s.beginBackup("restore")
	if !ok {
		writeErr(w, 409, errBackupBusy.Error())
		return
	}
	st.mu.Lock()
	cancel := st.cancel
	st.mu.Unlock()
	by := userFrom(r)
	t := s.Tasks.Start(tasks.Spec{Type: tasks.TypeBackup, Title: "Restoring a backup", Unit: "bytes", By: byUser(by), Cancel: cancel, AdminOnly: true})
	logging.Go("backup restore", func() {
		_, err := in.Stage(ctx, s.backupFolders(), BackupStageOptions(backup.StageOptions{Parts: b.Parts, LiveDB: s.DB.DB, Progress: s.backupProgress(t)}))
		if err != nil {
			t.Finish(err)
			s.endBackup(func(j *backupJob) { j.Error = err.Error() })
			return
		}
		who := ""
		if by != nil {
			who = by.Name
		}
		s.Log.Warn("a backup is about to be restored", "cat", "server", "parts", strings.Join(b.Parts, ","), "by", who)
		t.Result("Ready. The server restarts to bring it in.")
		t.Finish(nil)
		st.mu.Lock()
		st.inspection, st.inspected = nil, ""
		st.mu.Unlock()
		in.Close()
		restart := s.Restart
		s.endBackup(func(j *backupJob) { j.Restarting = restart != nil; j.Inspection = nil })
		if restart != nil {
			logging.NoteStop(logging.StopRestartSetting, "restoring a backup", who)
			time.AfterFunc(800*time.Millisecond, restart) // so the page sees this first
		}
	}, "cat", "server")
	writeJSON(w, 202, map[string]any{"started": true})
}

// DELETE /api/backup/restore/request: takes back a restore waiting for the next start.
func (s *Server) handleBackupRestoreCancel(w http.ResponseWriter, _ *http.Request) {
	found, err := backup.Cancel(s.backupFolders())
	if err != nil {
		writeErr(w, 500, err.Error())
		return
	}
	writeJSON(w, 200, map[string]any{"cancelled": found})
}

// POST /api/backup/undo {copy, password, code}: puts back what a restore replaced.
func (s *Server) handleBackupUndo(w http.ResponseWriter, r *http.Request) {
	var b resetBody
	if err := readJSON(r, &b); err != nil {
		writeErr(w, 400, err.Error())
		return
	}
	if !s.resetAllowed(w, r, b) {
		return
	}
	if err := backup.AskUndo(s.backupFolders(), b.Copy); err != nil {
		writeErr(w, 404, err.Error())
		return
	}
	s.Log.WarnContext(r.Context(), "a restore is being undone", "cat", "server", "copy", b.Copy, "by", userFrom(r).Name)
	writeJSON(w, 202, map[string]any{"restarting": s.Restart != nil})
	if s.Restart != nil {
		logging.NoteStop(logging.StopRestartSetting, "undoing a restore", userFrom(r).Name)
		time.AfterFunc(300*time.Millisecond, s.Restart)
	}
}
