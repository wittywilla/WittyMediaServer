// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package config

import (
	"os"
	"path/filepath"
	"testing"
)

func TestConfigFile(t *testing.T) {
	dir := t.TempDir()
	file := filepath.Join(dir, FileName)
	if err := os.WriteFile(file, []byte(`{"portable": true, "dataDir": "d", "metadataDir": "art", "listen": ":1234", "maxTranscodes": 2, "openBrowser": false}`), 0o644); err != nil {
		t.Fatal(err)
	}
	t.Setenv("WMS_DATA_DIR", "")
	t.Setenv("WMS_LISTEN", "")
	c, err := Parse([]string{"-config", file})
	if err != nil {
		t.Fatal(err)
	}
	if c.DataDir != filepath.Join(dir, "d") {
		t.Errorf("data dir %q: relative paths must be relative to the config file", c.DataDir)
	}
	if c.ImagesDir != filepath.Join(dir, "art") || c.Listen != ":1234" || c.MaxTranscode != 2 || c.OpenBrowser || !c.Portable {
		t.Errorf("file values not applied: %+v", c)
	}
	if c.LogDir != filepath.Join(dir, "d", "logs") {
		t.Errorf("log dir %q should default inside the data dir", c.LogDir)
	}

	// Environment beats the file, flags beat both.
	t.Setenv("WMS_LISTEN", ":5555")
	c, _ = Parse([]string{"-config", file})
	if c.Listen != ":5555" {
		t.Errorf("env did not override the file: %s", c.Listen)
	}
	c, _ = Parse([]string{"-config", file, "-listen", ":7777"})
	if c.Listen != ":7777" {
		t.Errorf("flag did not override env: %s", c.Listen)
	}
}

func TestConfigTypo(t *testing.T) {
	file := filepath.Join(t.TempDir(), FileName)
	_ = os.WriteFile(file, []byte(`{"lisen": ":1"}`), 0o644)
	if _, err := Parse([]string{"-config", file}); err == nil {
		t.Fatal("an unknown setting should be reported, not ignored")
	}
}

func TestMaxConnections(t *testing.T) {
	dir := t.TempDir()
	load := func(args ...string) (*Config, error) { return Parse(append([]string{"-data", dir}, args...)) }
	t.Setenv("WMS_CONFIG", "")
	c, err := load()
	if err != nil || c.MaxConnections != DefaultConnections {
		t.Fatalf("%+v %v", c, err)
	}
	if c, err := load("-max-connections", "5000"); err != nil || c.MaxConnections != 5000 {
		t.Fatalf("%+v %v", c, err)
	}
	t.Setenv("WMS_MAX_CONNECTIONS", "300")
	if c, err := load(); err != nil || c.MaxConnections != 300 {
		t.Fatalf("%+v %v", c, err)
	}
	if _, err := load("-max-connections", "5"); err == nil {
		t.Error("too few to use the server at all")
	}
}

// The peer-to-peer port set on the machine, as a container's image does: by default none (the server
// chooses one), from the variable or the flag, and only a port that can be one.
func TestP2PPort(t *testing.T) {
	dir := t.TempDir()
	load := func(args ...string) (*Config, error) { return Parse(append([]string{"-data", dir}, args...)) }
	t.Setenv("WMS_CONFIG", "")
	t.Setenv("WMS_P2P_PORT", "")
	if c, err := load(); err != nil || c.P2PPort != 0 {
		t.Fatalf("%+v %v", c, err)
	}
	t.Setenv("WMS_P2P_PORT", "9796")
	if c, err := load(); err != nil || c.P2PPort != 9796 {
		t.Fatalf("%+v %v", c, err)
	}
	if c, err := load("-p2p-port", "40000"); err != nil || c.P2PPort != 40000 {
		t.Fatalf("%+v %v", c, err)
	}
	if _, err := load("-p2p-port", "80"); err == nil {
		t.Error("a port below 1024")
	}
}

// A relative -data is the folder it names from where the server started, written out in full,
// so a helper that starts somewhere else still finds it (#721).
func TestRelativeDataFolderIsMadeFull(t *testing.T) {
	root := t.TempDir()
	start := filepath.Join(root, "bin")
	if err := os.MkdirAll(start, 0o750); err != nil {
		t.Fatal(err)
	}
	t.Chdir(start)
	for _, k := range []string{"WMS_CONFIG", "WMS_DATA_DIR", "WMS_TRANSCODE_DIR", "WMS_CACHE_DIR", "WMS_METADATA_DIR", "WMS_LOG_DIR"} {
		t.Setenv(k, "")
	}
	c, err := ParseOnly([]string{"-data", filepath.Join("..", "data"), "-log-dir", "logs"})
	if err != nil {
		t.Fatal(err)
	}
	want := filepath.Join(root, "data")
	got, _ := filepath.EvalSymlinks(filepath.Dir(c.DataDir))
	wantDir, _ := filepath.EvalSymlinks(root)
	if !filepath.IsAbs(c.DataDir) || filepath.Base(c.DataDir) != "data" || got != wantDir {
		t.Errorf("data folder %q, want %q", c.DataDir, want)
	}
	for name, p := range map[string]string{"transcode": c.TranscodeDir, "cache": c.CacheDir, "images": c.ImagesDir, "logs": c.LogDir} {
		if !filepath.IsAbs(p) {
			t.Errorf("%s folder %q isn't a full path", name, p)
		}
	}
}
