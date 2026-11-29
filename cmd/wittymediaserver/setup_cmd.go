// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package main

import (
	"context"
	"fmt"
	"io"
	"log/slog"
	"os"
	"path/filepath"
	"strings"

	"github.com/wittywilla/wittymediaserver/internal/auth"
	"github.com/wittywilla/wittymediaserver/internal/db"
	"github.com/wittywilla/wittymediaserver/internal/library"
	"github.com/wittywilla/wittymediaserver/internal/modules"
	"github.com/wittywilla/wittymediaserver/internal/server"
	"github.com/wittywilla/wittymediaserver/internal/update"
)

const setupUsage = `wittymediaserver setup --post-update: post-update setup in a terminal, for an admin who can't reach the
web page. After the server updates to a new minor version (0.8 to 0.9), nobody can use it until every module
made for the older version is updated or removed (docs/POST-UPDATE-SETUP.md). This does the same, with the
server stopped, on the machine that runs it.

  wittymediaserver setup --post-update [-data <dir>]
                            says whether setup waits, and lists every module that needs a choice
    --update <module>       installs the version made for this server, from the catalogue (goes online)
    --remove <module>       removes it; its settings and saved data are kept for a later install
    --remove-all            removes every module that needs a choice, keeping their data
    --finish                finishes setup once no module needs a choice, so everyone can use the server

--update and --remove can be given more than once. They run in the order given, then --finish.`

// moduleManagerFor opens the data folder's modules as the server would, without starting any.
var moduleManagerFor = func(data string) *modules.Manager {
	return modules.New(modules.Config{Dir: filepath.Join(data, "modules"), Server: version, Builtins: modules.ServerManifests(), Known: true,
		CatalogURL: update.ModuleCatalog(), Transport: library.SafeClient.Transport})
}

func cmdSetup(args []string) int { return setupCommand(args, os.Stdout, os.Stderr) }

func setupCommand(args []string, stdout, stderr io.Writer) int {
	var postUpdate, removeAll, finish bool
	var updates, removes, rest []string
	for i := 0; i < len(args); i++ {
		a := args[i]
		name := strings.TrimLeft(a, "-")
		value := func() (string, bool) {
			if k, v, ok := strings.Cut(name, "="); ok {
				name = k
				return v, v != ""
			}
			if i+1 < len(args) && !strings.HasPrefix(args[i+1], "-") {
				i++
				return args[i], true
			}
			return "", false
		}
		switch {
		case name == "help" || name == "h":
			fmt.Fprintln(stdout, setupUsage)
			return 0
		case name == "post-update":
			postUpdate = true
		case name == "remove-all":
			removeAll = true
		case name == "finish":
			finish = true
		case strings.HasPrefix(name, "update"), strings.HasPrefix(name, "remove"):
			kind := name
			v, ok := value()
			if !ok || (kind != "update" && kind != "remove") {
				fmt.Fprintln(stderr, "usage: wittymediaserver setup --post-update [-data <dir>] [--update <module>] [--remove <module>] [--remove-all] [--finish]")
				return 2
			}
			if kind == "update" {
				updates = append(updates, v)
			} else {
				removes = append(removes, v)
			}
		default:
			rest = append(rest, a)
			if !strings.Contains(a, "=") && i+1 < len(args) && !strings.HasPrefix(args[i+1], "-") {
				i++
				rest = append(rest, args[i])
			}
		}
	}
	if !postUpdate {
		fmt.Fprintln(stderr, "First-time setup happens in a web browser. For setup after an update: wittymediaserver setup --post-update (--help says more).")
		return 2
	}
	env, err := doctorEnv(rest)
	if err != nil {
		fmt.Fprintln(stderr, err)
		return 2
	}
	if env.ServerUp() {
		fmt.Fprintln(stderr, "A server is running on this folder. Finish setup in a web browser at /setup/update, or stop the server first.")
		return 1
	}
	if err := dataOwnerOK(env.Data); err != nil {
		fmt.Fprintln(stderr, err)
		return 1
	}
	d, err := db.OpenExisting(env.Data, false)
	if err != nil {
		fmt.Fprintln(stderr, recoveryOpenError(env.Data, err))
		return 1
	}
	defer d.Close()
	m := moduleManagerFor(env.Data)
	defer m.Close()
	s := &server.Server{DB: d, Log: slog.New(slog.NewTextHandler(io.Discard, nil)), Version: version, Auth: &auth.Service{DB: d}, Store: &library.Store{DB: d}, Modules: m}
	ctx := context.Background()

	pending, from, list := s.PostUpdateState(ctx)
	if !pending {
		fmt.Fprintf(stdout, "Nothing waits: this server (%s) isn't waiting for setup after an update.\n", version)
		if len(list) > 0 {
			fmt.Fprintln(stdout, "These modules need a choice all the same. They are turned off; nobody else is stopped:")
			printChoices(stdout, list)
		}
		if len(updates)+len(removes) == 0 && !removeAll {
			return 0
		}
	} else {
		fmt.Fprintf(stdout, "This server was updated from %s to %s. Nobody can use it until setup is finished.\n", from, version)
	}
	if removeAll {
		for _, c := range list {
			removes = append(removes, c.ID)
		}
	}
	failed := false
	for _, id := range updates {
		fmt.Fprintln(stdout, "Updating", id, "...")
		if err := m.ReinstallNow(ctx, id); err != nil {
			fmt.Fprintln(stderr, "  That didn't work:", err)
			failed = true
			continue
		}
		fmt.Fprintln(stdout, "  Done.")
	}
	for _, id := range removes {
		kept, err := s.RemoveModuleKeepingData(ctx, id)
		if err != nil {
			fmt.Fprintln(stderr, "Couldn't remove", id+":", err)
			failed = true
			continue
		}
		fmt.Fprintln(stdout, "Removed", id+". Its settings and saved data are kept; installing it again picks them up.")
		if len(kept) > 0 {
			fmt.Fprintln(stdout, "  Kept, waiting for it to be installed again:", strings.Join(kept, ", "))
		}
	}
	if pending || len(updates)+len(removes) > 0 {
		_, _, list = s.PostUpdateState(ctx)
	}
	if len(list) == 0 {
		fmt.Fprintln(stdout, "All your modules are ready for this version.")
	} else {
		fmt.Fprintf(stdout, "%d %s still %s a choice:\n", len(list), plural(len(list), "module", "modules"), plural(len(list), "needs", "need"))
		printChoices(stdout, list)
	}
	if !finish || !pending {
		if pending && len(list) == 0 {
			fmt.Fprintln(stdout, "Run it again with --finish to let everyone use the server.")
		}
		return exitIf(failed)
	}
	left, err := s.FinishPostUpdate(ctx, nil)
	switch {
	case err != nil:
		fmt.Fprintln(stderr, "Setup couldn't be finished:", err)
		return 1
	case len(left) > 0:
		fmt.Fprintln(stderr, "Setup isn't finished: update or remove the modules above first.")
		return 1
	}
	fmt.Fprintln(stdout, "Setup is finished. Everyone can use the server once it starts.")
	return exitIf(failed)
}

func printChoices(w io.Writer, list []server.ModuleChoice) {
	for _, c := range list {
		what := ""
		switch c.Situation {
		case server.ChoiceNeedsUpdate:
			what = c.Offer + " is ready for this version: --update " + c.ID
		case server.ChoiceWithdrawn:
			what = "withdrawn by its publisher for a security problem"
			if c.Offer != "" {
				what += "; " + c.Offer + " replaces it: --update " + c.ID
			}
		case server.ChoiceOffline:
			what = "can't check for updates right now"
		case server.ChoiceRefused:
			what = c.Why
		default:
			what = "no version for this server yet"
		}
		fmt.Fprintf(w, "  %-28s %-10s %s\n", c.ID, c.Version, what)
	}
}

func plural(n int, one, other string) string {
	if n == 1 {
		return one
	}
	return other
}

func exitIf(failed bool) int {
	if failed {
		return 1
	}
	return 0
}
