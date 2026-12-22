// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"encoding/json"
	"io"
	"net/http"
	"slices"
	"strconv"
	"strings"
)

// A module's own setup steps (integration.json web.setup): what was done or skipped is remembered as
// <module>.<step>@<version>, so a module that raises a step's version is set up again.

const settingModuleSetupDone = "moduleSetupDone"

func moduleStepKey(module, id string, version int) string {
	return module + "." + id + "@" + strconv.Itoa(max(version, 1))
}

func (s *Server) moduleStepsDone(ctx context.Context) []string {
	var out []string
	for _, k := range strings.Split(s.DB.GetSetting(ctx, settingModuleSetupDone, ""), ",") {
		if k != "" {
			out = append(out, k)
		}
	}
	return out
}

// hostSetupDone records that a step of the calling module's was done or skipped: POST
// /host/v1/setup/{id}, on behalf of an administrator. Only a step the module declares, at the version it declares.
func (s *Server) hostSetupDone(w http.ResponseWriter, r *http.Request, module string) {
	u, _, err := s.onBehalf(r)
	if err != nil || u == nil || !u.IsAdmin {
		writeJSON(w, 403, map[string]string{"error": "setup is an administrator's"})
		return
	}
	id := r.PathValue("id")
	integ := s.hostMods().Integration(module)
	version := 0
	found := false
	if integ != nil && integ.Web != nil {
		for _, st := range integ.Web.Setup {
			if st.ID == id {
				version, found = st.Version, true
			}
		}
	}
	if !found {
		writeJSON(w, 404, map[string]string{"error": "the module has no setup step " + strconv.Quote(id)})
		return
	}
	var in struct {
		Skip bool `json:"skip"`
	}
	if r.ContentLength != 0 {
		if err := json.NewDecoder(io.LimitReader(r.Body, 1<<10)).Decode(&in); err != nil {
			writeJSON(w, 400, map[string]string{"error": "a step's end is {skip}"})
			return
		}
	}
	ctx := r.Context()
	if err := s.recordModuleStep(ctx, module, id, version); err != nil {
		writeJSON(w, 500, map[string]string{"error": err.Error()})
		return
	}
	action := "setup-done"
	if in.Skip {
		action = "setup-skipped"
	}
	s.writeAudit(ctx, u, module+" "+action, module, action, "", id)
	w.WriteHeader(204)
}

// hostSetupState says which of the calling module's setup steps are done (or skipped) at the
// version it declares: GET /host/v1/setup, {"done": [ids]}.
func (s *Server) hostSetupState(w http.ResponseWriter, r *http.Request, module string) {
	done := []string{}
	if integ := s.hostMods().Integration(module); integ != nil && integ.Web != nil {
		have := s.moduleStepsDone(r.Context())
		for _, st := range integ.Web.Setup {
			if slices.Contains(have, moduleStepKey(module, st.ID, st.Version)) {
				done = append(done, st.ID)
			}
		}
	}
	writeJSON(w, 200, map[string]any{"done": done})
}

// POST /api/setup/module-steps/skip {module, step, done}: an administrator puts off a module's
// setup step (the "Dismiss" of its notice on Home, the command setup.skip), or, with done, went
// through it in first-run setup, where the module draws the step itself and may never say so.
// Only a step the module in use declares, at the version it declares.
func (s *Server) handleModuleStepSkip(w http.ResponseWriter, r *http.Request) {
	var in struct {
		Module string `json:"module"`
		Step   string `json:"step"`
		Done   bool   `json:"done"`
	}
	if err := json.NewDecoder(io.LimitReader(r.Body, 1<<10)).Decode(&in); err != nil || in.Module == "" || in.Step == "" {
		writeErr(w, 400, "a step is {module, step}")
		return
	}
	ctx := r.Context()
	if in.Module == tunerModule && in.Step == wittyTVLookStep {
		// The server's own question about WittyTuner, not a step the module declares.
		if err := s.wittyTVLookAnswered(ctx); err != nil {
			writeErr(w, 500, err.Error())
			return
		}
		w.WriteHeader(204)
		return
	}
	version, found := s.moduleStepVersion(in.Module, in.Step)
	if !found {
		writeErr(w, 404, "no module in use has that setup step")
		return
	}
	if err := s.recordModuleStep(ctx, in.Module, in.Step, version); err != nil {
		writeErr(w, 500, err.Error())
		return
	}
	action := "setup-skipped"
	if in.Done {
		action = "setup-done"
	}
	s.writeAudit(ctx, userFrom(r), in.Module+" "+action, in.Module, action, "", in.Step)
	w.WriteHeader(204)
}

// moduleStepVersion is the version of a setup step a module in use declares, if it declares it.
func (s *Server) moduleStepVersion(module, step string) (int, bool) {
	if s.hostModsForTest == nil && s.Modules == nil {
		return 0, false
	}
	integ := s.hostMods().Integration(module)
	if integ == nil || integ.Web == nil {
		return 0, false
	}
	for _, st := range integ.Web.Setup {
		if st.ID == step {
			return st.Version, true
		}
	}
	return 0, false
}

// recordModuleStep remembers a module's step as done (or skipped) at a version.
func (s *Server) recordModuleStep(ctx context.Context, module, id string, version int) error {
	done := slices.DeleteFunc(s.moduleStepsDone(ctx), func(k string) bool { return strings.HasPrefix(k, module+"."+id+"@") })
	return s.DB.SetSetting(ctx, settingModuleSetupDone, strings.Join(append(done, moduleStepKey(module, id, version)), ","))
}
