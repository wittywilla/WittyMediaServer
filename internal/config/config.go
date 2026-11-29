// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Package config resolves the server's launch settings. They come, from
// weakest to strongest, from built-in defaults, a JSON config file
// (wms.json), environment variables and command-line flags.
//
// The config file is looked for in this order:
//
//  1. -config <file> or WMS_CONFIG
//  2. wms.json next to the program: portable mode. Relative paths and the
//     default data folder are then inside the program's folder, so the
//     whole server can live on a USB stick or in one folder.
//  3. the platform's config folder (see UserConfigFile), and on Linux/BSD
//     /etc/wittymediaserver/wms.json for system services, or on FreeBSD
//     /usr/local/etc/wittymediaserver/wms.json.
//
// Relative paths inside a config file are relative to the file itself.
//
// The port also comes from settings.ini (settings.go), the plain file a person changes by hand
// or from Settings → Network. The address is, strongest first: -listen, WMS_LISTEN, "listen" in
// wms.json, the port in settings.ini, and DefaultPort.
package config

import (
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"

	"github.com/wittywilla/wittymediaserver/internal/layout"
)

// How many connections can be open at once. A household is nowhere near this: a browser opens
// 6 per server at most, plus a socket per tab, and that many is the fewest that makes sense.
const (
	DefaultConnections = 2048
	minConnections     = 16
)

type Config struct {
	DataDir      string
	Listen       string
	FFmpegPath   string
	FFprobePath  string
	JavaPath     string // the Java for Blu-ray menus; "" finds it. Never a web setting: see handleBDJStatus
	TranscodeDir string
	CacheDir     string
	ImagesDir    string // downloaded and generated artwork ("metadata media")
	LogDir       string
	LogLevel     string
	PublicURL    string // optional external URL used in generated links
	// RemoteAccess turns remote access on regardless of Settings, for servers
	// nobody can reach from a home network first (a rented server).
	RemoteAccess bool
	// SetupFromHome lets the first account be made from the home network without the
	// setup code. Off, only the server's own desktop goes without it.
	SetupFromHome bool
	// AllowNetworkPaths lets settings from another device name network shares and device paths.
	// Reaching one signs in there with the server's own account.
	AllowNetworkPaths bool
	// GamingCustomCores lets custom game cores be turned on in Settings. It is set only on the
	// machine: a core is a program, and a web session must not be able to decide to run one.
	GamingCustomCores bool
	// StemSeparator is a program the owner installed that separates a song into its parts
	// (Demucs, Spleeter): its command line, with {input} and {output}. "" is off. Like
	// custom cores it is set only on the machine: it names a program to run, and a web
	// session must not be able to choose one.
	StemSeparator  string
	TrustedProxies string // reverse proxies whose forwarded headers are believed, added to those in Settings
	Dev            bool   // serve the web UI from web/dist on disk instead of the embedded copy
	MaxTranscode   int
	// MaxConnections is how many connections can be open at once, on both ports together.
	MaxConnections int
	// P2PPort is the peer-to-peer port (UDP and TCP) when it is set on the machine; 0 lets the server choose one
	// when peer to peer is first turned on. A container sets it (the image: 9796), as only a port known in
	// advance can be published.
	P2PPort     int
	WatchStdin  bool // exit when stdin closes (used by the tray launcher)
	OpenBrowser bool // open the setup page on first start (desktops only)

	ConfigFile string // the file that was loaded ("" = none)
	Portable   bool
	// DataFrom says where DataDir came from: one of the DataFrom constants (location.go).
	DataFrom string

	// ListenFrom says where Listen came from: FromFlag, FromEnv, FromConfig, FromSettings or
	// FromDefault. SettingsFile is the settings.ini that set it, with FromSettings.
	ListenFrom   string
	SettingsFile string
	// SettingsProblems are lines of the settings files that were skipped, for the log and
	// Settings → Network to show.
	SettingsProblems []string
}

// File is the JSON config file. Every field is optional.
type File struct {
	Portable          bool   `json:"portable,omitempty"`
	Listen            string `json:"listen,omitempty"`
	DataDir           string `json:"dataDir,omitempty"`
	CacheDir          string `json:"cacheDir,omitempty"`
	MetadataDir       string `json:"metadataDir,omitempty"`
	TranscodeDir      string `json:"transcodeDir,omitempty"`
	LogDir            string `json:"logDir,omitempty"`
	LogLevel          string `json:"logLevel,omitempty"`
	FFmpeg            string `json:"ffmpeg,omitempty"`
	FFprobe           string `json:"ffprobe,omitempty"`
	JavaPath          string `json:"javaPath,omitempty"`
	MaxTranscodes     int    `json:"maxTranscodes,omitempty"`
	MaxConnections    int    `json:"maxConnections,omitempty"`
	P2PPort           int    `json:"p2pPort,omitempty"`
	PublicURL         string `json:"publicUrl,omitempty"`
	RemoteAccess      bool   `json:"remoteAccess,omitempty"`
	SetupFromHome     bool   `json:"setupFromHome,omitempty"`
	AllowNetworkPaths bool   `json:"allowNetworkPaths,omitempty"`
	GamingCustomCores bool   `json:"gamingCustomCores,omitempty"`
	StemSeparator     string `json:"stemSeparator,omitempty"`
	TrustedProxies    string `json:"trustedProxies,omitempty"`
	OpenBrowser       *bool  `json:"openBrowser,omitempty"`
}

const (
	DefaultPort = 9797
	FileName    = "wms.json"
)

// DefaultDataDir is the data folder used when no flag, environment variable or config file
// names one: see resolveDefault.
func DefaultDataDir() string { d, _, _ := resolveDefault(); return d }

// resolveDefault finds the data folder when nothing on the command line or in a config file
// names one, and says where it came from. In order:
//
//  1. WMS_DATA_DIR
//  2. /config in a container, and a package's service folder for root: these stay as they were
//  3. the pointer that setup or Settings wrote (PointerFile), when there is one
//  4. a data folder with a database in the install folder (the install folder chosen in setup,
//     on a copy that was carried to another computer without its pointer)
//  5. the platform's own folder (PlatformDataDir): where every desktop install kept its data
//     before setup asked, and where a new one starts until setup moves it
//
// The error is for a pointer that can't be read or whose folder isn't there: a drive that isn't
// connected must not quietly become a new, empty server.
func resolveDefault() (string, string, error) {
	if v := os.Getenv("WMS_DATA_DIR"); v != "" {
		return v, DataFromEnv, nil
	}
	// Containers: a conventional /config volume.
	if st, err := os.Stat("/config"); err == nil && st.IsDir() && runtime.GOOS != "windows" {
		return "/config", DataFromContainer, nil
	}
	// Root using the command line of a packaged server means the service's library, not one of its own.
	if d := serviceDataDir(); d != "" {
		return d, DataFromService, nil
	}
	p, err := ReadPointer()
	if err != nil {
		return PlatformDataDir(), DataFromDefault, err
	}
	if p != nil {
		if !dirExists(p.DataDir) {
			return p.DataDir, DataFromPointer, fmt.Errorf("WittyMediaServer's data folder, %s, isn't there. If it's on a drive that isn't connected, connect it and start again. To start again with no data instead, delete %s", p.DataDir, PointerFile())
		}
		return p.DataDir, DataFromPointer, nil
	}
	if d := InstallDataDir(); exists(filepath.Join(d, "wms.db")) {
		return d, DataFromInstall, nil
	}
	return PlatformDataDir(), DataFromDefault, nil
}

// PlatformDataDir is the platform's own data folder, where every desktop install kept its data
// before setup asked: %LOCALAPPDATA%\WittyMediaServer, ~/Library/Application Support/WittyMediaServer,
// ~/.local/share/wittymediaserver. A server on it keeps using it until someone moves it.
func PlatformDataDir() string {
	switch runtime.GOOS {
	case "windows":
		if v := os.Getenv("LOCALAPPDATA"); v != "" {
			return filepath.Join(v, "WittyMediaServer")
		}
	case "darwin":
		if h, err := os.UserHomeDir(); err == nil {
			return filepath.Join(h, "Library", "Application Support", "WittyMediaServer")
		}
	default:
		if v := os.Getenv("XDG_DATA_HOME"); v != "" {
			return filepath.Join(v, "wittymediaserver")
		}
		if h, err := os.UserHomeDir(); err == nil {
			return filepath.Join(h, ".local", "share", "wittymediaserver")
		}
	}
	return "wms-data"
}

// serviceDataDir is where a package's service keeps its data, for root's command line. "" when
// this isn't root, or the service's folder isn't there.
func serviceDataDir() string {
	if os.Geteuid() != 0 {
		return ""
	}
	d := ""
	switch layout.Current().Kind {
	case layout.KindDeb, layout.KindRPM:
		d = "/var/lib/wittymediaserver"
	case layout.KindFreeBSD:
		d = "/var/db/wittymediaserver"
	}
	if d == "" {
		return ""
	}
	if st, err := os.Stat(d); err != nil || !st.IsDir() {
		return ""
	}
	return d
}

// UserConfigFile is where the config file lives when it is not portable:
// %APPDATA%\WittyMediaServer\wms.json on Windows, ~/Library/Application
// Support/WittyMediaServer/wms.json on macOS, $XDG_CONFIG_HOME (or
// ~/.config)/wittymediaserver/wms.json elsewhere.
func UserConfigFile() string {
	switch runtime.GOOS {
	case "windows":
		if v := os.Getenv("APPDATA"); v != "" {
			return filepath.Join(v, "WittyMediaServer", FileName)
		}
	case "darwin":
		if h, err := os.UserHomeDir(); err == nil {
			return filepath.Join(h, "Library", "Application Support", "WittyMediaServer", FileName)
		}
	default:
		if v := os.Getenv("XDG_CONFIG_HOME"); v != "" {
			return filepath.Join(v, "wittymediaserver", FileName)
		}
		if h, err := os.UserHomeDir(); err == nil {
			return filepath.Join(h, ".config", "wittymediaserver", FileName)
		}
	}
	return FileName
}

// ProgramDir is the program's top folder: where wms.json and a portable data folder
// are, whichever program of the package is asking.
func ProgramDir() string { return layout.Current().Root }

// findFile returns the config file to load and whether it makes the server
// portable.
func findFile(explicit string) (string, bool) {
	if explicit != "" {
		return explicit, false
	}
	if v := os.Getenv("WMS_CONFIG"); v != "" {
		return v, false
	}
	if p := filepath.Join(ProgramDir(), FileName); exists(p) {
		return p, true
	}
	if p := UserConfigFile(); exists(p) {
		return p, false
	}
	if runtime.GOOS == "freebsd" {
		if p := "/usr/local/etc/wittymediaserver/" + FileName; exists(p) {
			return p, false
		}
	}
	if runtime.GOOS != "windows" && runtime.GOOS != "darwin" {
		if p := "/etc/wittymediaserver/" + FileName; exists(p) {
			return p, false
		}
	}
	return "", false
}

func exists(p string) bool {
	st, err := os.Stat(p)
	return err == nil && !st.IsDir()
}

// LoadFile reads and checks a config file.
func LoadFile(path string) (*File, error) {
	b, err := os.ReadFile(path)
	if err != nil {
		return nil, err
	}
	var f File
	dec := json.NewDecoder(strings.NewReader(string(b)))
	dec.DisallowUnknownFields() // a typo in a setting name should not be silently ignored
	if err := dec.Decode(&f); err != nil {
		return nil, fmt.Errorf("%s: %w", path, err)
	}
	return &f, nil
}

func env(key, def string) string {
	if v := os.Getenv(key); v != "" {
		return v
	}
	return def
}

// Parse builds a Config from the config file, the environment and the
// command line arguments.
func Parse(args []string) (*Config, error) {
	c, err := ParseOnly(args)
	if err != nil {
		return nil, err
	}
	if err := c.MakeFolders(); err != nil {
		return nil, err
	}
	return c, nil
}

// MakeFolders makes the folders the server keeps things in, those that are missing kept
// private. Parse does it; so does the start of a server after a reset or a restore has
// moved them all away (issue #66), and nothing it writes then should need a restart.
func (c *Config) MakeFolders() error {
	for _, d := range []string{c.DataDir, c.TranscodeDir, c.CacheDir, c.ImagesDir, c.LogDir} {
		_, missing := os.Stat(d)
		if err := os.MkdirAll(d, 0o750); err != nil {
			return err
		}
		if os.IsNotExist(missing) {
			if err := makePrivate(d); err != nil {
				return err
			}
		}
	}
	return nil
}

// ParseOnly is Parse with nothing made on disk, for commands that only look, or that have
// something to check first.
func ParseOnly(args []string) (*Config, error) {
	// The config file is found first: its values become the flag defaults.
	explicit := ""
	for i, a := range args {
		switch {
		case a == "-config" || a == "--config":
			if i+1 < len(args) {
				explicit = args[i+1]
			}
		case strings.HasPrefix(a, "-config=") || strings.HasPrefix(a, "--config="):
			explicit = a[strings.Index(a, "=")+1:]
		}
	}
	path, portable := findFile(explicit)
	f := &File{}
	if path != "" {
		var err error
		if f, err = LoadFile(path); err != nil {
			return nil, err
		}
		portable = portable || f.Portable
	}
	base := ProgramDir()
	if path != "" {
		if abs, err := filepath.Abs(path); err == nil {
			path = abs
		}
		base = filepath.Dir(path)
	}
	rel := func(p string) string {
		if p == "" || filepath.IsAbs(p) {
			return p
		}
		return filepath.Join(base, p)
	}
	or := func(a, b string) string {
		if a != "" {
			return a
		}
		return b
	}

	dataDef, dataFrom, dataErr := resolveDefault()
	if portable && os.Getenv("WMS_DATA_DIR") == "" {
		dataDef, dataFrom, dataErr = filepath.Join(base, "data"), DataFromPortable, nil
	}
	maxDef := 4
	if f.MaxTranscodes > 0 {
		maxDef = f.MaxTranscodes
	}
	if v, err := strconv.Atoi(os.Getenv("WMS_MAX_TRANSCODES")); err == nil && v > 0 {
		maxDef = v
	}
	connDef := DefaultConnections
	if f.MaxConnections != 0 {
		connDef = f.MaxConnections
	}
	if v, err := strconv.Atoi(os.Getenv("WMS_MAX_CONNECTIONS")); err == nil && v != 0 {
		connDef = v
	}
	p2pDef := f.P2PPort
	if v, err := strconv.Atoi(os.Getenv("WMS_P2P_PORT")); err == nil && v != 0 {
		p2pDef = v
	}
	openDef := f.OpenBrowser == nil || *f.OpenBrowser

	c := &Config{ConfigFile: path, Portable: portable}
	fs := flag.NewFlagSet(layout.ServerCommand, flag.ContinueOnError)
	var configFlag string
	fs.StringVar(&configFlag, "config", "", "config file (WMS_CONFIG); see Help in the app, Config file and folders")
	fs.StringVar(&c.DataDir, "data", env("WMS_DATA_DIR", or(rel(f.DataDir), dataDef)), "data directory (WMS_DATA_DIR)")
	fs.StringVar(&c.Listen, "listen", "", "listen address (WMS_LISTEN); default: the port in settings.ini, or :"+strconv.Itoa(DefaultPort))
	fs.StringVar(&c.FFmpegPath, "ffmpeg", env("WMS_FFMPEG", rel(f.FFmpeg)), "path to ffmpeg (WMS_FFMPEG); default: bundled or PATH")
	fs.StringVar(&c.FFprobePath, "ffprobe", env("WMS_FFPROBE", rel(f.FFprobe)), "path to ffprobe (WMS_FFPROBE)")
	fs.StringVar(&c.JavaPath, "java", env("WMS_JAVA", rel(f.JavaPath)), "Java folder or program for Blu-ray menus (WMS_JAVA); default: found by itself")
	fs.StringVar(&c.LogLevel, "log", env("WMS_LOG", or(f.LogLevel, "info")), "log level: debug|info|warn|error")
	fs.StringVar(&c.LogDir, "log-dir", env("WMS_LOG_DIR", rel(f.LogDir)), "folder for log files (WMS_LOG_DIR); default <data>/logs")
	fs.StringVar(&c.PublicURL, "public-url", env("WMS_PUBLIC_URL", f.PublicURL), "external base URL")
	fs.StringVar(&c.StemSeparator, "stem-separator", env("WMS_STEM_SEPARATOR", f.StemSeparator), "a program that separates a song into stems, with {input} and {output}, such as: demucs --two-stems vocals -o {output} {input} (WMS_STEM_SEPARATOR)")
	fs.BoolVar(&c.GamingCustomCores, "gaming-custom-cores", f.GamingCustomCores || os.Getenv("WMS_GAMING_CUSTOM_CORES") == "1", "let custom game cores be turned on in Settings (WMS_GAMING_CUSTOM_CORES=1)")
	fs.BoolVar(&c.SetupFromHome, "setup-from-home", f.SetupFromHome || os.Getenv("WMS_SETUP_FROM_HOME") == "1", "let anyone on the home network make the first account, without the setup code (WMS_SETUP_FROM_HOME=1)")
	fs.BoolVar(&c.AllowNetworkPaths, "allow-network-paths", f.AllowNetworkPaths || os.Getenv("WMS_ALLOW_NETWORK_PATHS") == "1", "let settings changed from another device name network shares, such as \\\\nas\\media (WMS_ALLOW_NETWORK_PATHS=1)")
	fs.BoolVar(&c.RemoteAccess, "remote-access", f.RemoteAccess || os.Getenv("WMS_REMOTE_ACCESS") == "1", "allow connections from outside the home network (WMS_REMOTE_ACCESS=1); normally set in Settings")
	fs.StringVar(&c.TrustedProxies, "trusted-proxies", env("WMS_TRUSTED_PROXIES", f.TrustedProxies), "reverse proxies whose X-Forwarded-For is believed: addresses or networks, comma separated (WMS_TRUSTED_PROXIES)")
	fs.BoolVar(&c.Dev, "dev", os.Getenv("WMS_DEV") == "1", "serve web UI from ./web/dist on disk")
	fs.BoolVar(&c.WatchStdin, "watch-stdin", os.Getenv("WMS_WATCH_STDIN") == "1", "shut down when stdin closes (parent process control)")
	fs.BoolVar(&c.OpenBrowser, "open-browser", openDef && os.Getenv("WMS_NO_BROWSER") != "1", "open the setup page in the browser on first start")
	fs.IntVar(&c.MaxTranscode, "max-transcodes", maxDef, "maximum concurrent transcodes")
	fs.IntVar(&c.MaxConnections, "max-connections", connDef, "maximum connections open at once, for the whole server (WMS_MAX_CONNECTIONS)")
	fs.IntVar(&c.P2PPort, "p2p-port", p2pDef, "port for private connections away from home, UDP and TCP (WMS_P2P_PORT); default: one chosen when they are first turned on")
	if err := fs.Parse(args); err != nil {
		return nil, err
	}
	dataGiven := false
	fs.Visit(func(fl *flag.Flag) { dataGiven = dataGiven || fl.Name == "data" })
	switch {
	case dataGiven:
		c.DataFrom = DataFromFlag
	case os.Getenv("WMS_DATA_DIR") != "":
		c.DataFrom = DataFromEnv
	case f.DataDir != "":
		c.DataFrom = DataFromConfig
	default:
		if dataErr != nil {
			return nil, dataErr
		}
		c.DataFrom = dataFrom
	}
	// A relative folder (-data ..\data) is taken from where the server was started, once: helpers
	// and modules start in folders of their own, where the same words would name somewhere else.
	c.DataDir = absPath(c.DataDir)
	c.LogDir = absPath(c.LogDir)
	if err := c.resolveListen(fs, f); err != nil {
		return nil, err
	}
	if c.MaxTranscode < 1 {
		return nil, errors.New("max-transcodes must be at least 1")
	}
	if c.MaxConnections < minConnections {
		return nil, fmt.Errorf("max-connections must be at least %d: a single browser can use that many", minConnections)
	}
	if c.P2PPort != 0 && (c.P2PPort < 1024 || c.P2PPort > 65535) {
		return nil, errors.New("p2p-port must be between 1024 and 65535")
	}
	c.TranscodeDir = absPath(env("WMS_TRANSCODE_DIR", or(rel(f.TranscodeDir), filepath.Join(c.DataDir, "transcode"))))
	c.CacheDir = absPath(env("WMS_CACHE_DIR", or(rel(f.CacheDir), filepath.Join(c.DataDir, "cache"))))
	c.ImagesDir = absPath(env("WMS_METADATA_DIR", or(rel(f.MetadataDir), filepath.Join(c.CacheDir, "images"))))
	c.LogDir = or(c.LogDir, filepath.Join(c.DataDir, "logs"))
	return c, nil
}

// absPath is p as a full path, from the folder the server started in; "" stays "".
func absPath(p string) string {
	if p == "" || filepath.IsAbs(p) {
		return p
	}
	if a, err := filepath.Abs(p); err == nil {
		return a
	}
	return p
}

// resolveListen settles the address: -listen, WMS_LISTEN, "listen" in the config file, the port
// in a settings.ini, or the default. Only the last two are what Settings → Network can change.
func (c *Config) resolveListen(fs *flag.FlagSet, f *File) error {
	given := false
	fs.Visit(func(fl *flag.Flag) { given = given || fl.Name == "listen" })
	// Read whatever wins, so a typo in it is reported before anyone relies on the file.
	port, file, problems := settingsPort(c.DataDir)
	c.SettingsProblems = problems
	switch {
	case given:
		if c.Listen == "" {
			return errors.New("-listen needs an address, such as :9797")
		}
		c.ListenFrom = FromFlag
	case os.Getenv("WMS_LISTEN") != "":
		c.Listen, c.ListenFrom = os.Getenv("WMS_LISTEN"), FromEnv
	// ":9797" is what `config init` wrote before 0.7.0, when that was the only place for the port.
	// It says nothing settings.ini doesn't, so it doesn't stand in the way of Settings.
	case f.Listen != "" && f.Listen != ":"+strconv.Itoa(DefaultPort):
		c.Listen, c.ListenFrom = f.Listen, FromConfig
	default:
		if port != 0 {
			c.Listen, c.ListenFrom, c.SettingsFile = ":"+strconv.Itoa(port), FromSettings, file
		} else {
			c.Listen, c.ListenFrom = ":"+strconv.Itoa(DefaultPort), FromDefault
		}
	}
	return nil
}

// Example is a starting point written by `wittymediaserver config init`. The port isn't in it:
// it's in settings.ini, where Settings → Network can change it too.
const Example = `{
  "portable": false,
  "dataDir": "",
  "metadataDir": "",
  "cacheDir": "",
  "transcodeDir": "",
  "logDir": "",
  "logLevel": "info",
  "ffmpeg": "",
  "ffprobe": "",
  "maxTranscodes": 4,
  "publicUrl": "",
  "remoteAccess": false,
  "trustedProxies": "",
  "openBrowser": true
}
`
