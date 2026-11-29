// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/logging"
	"github.com/wittywilla/wittymediaserver/internal/p2p"
)

// A device an invite put on the list, which then never made a request (a join that failed on the
// way, an app closed before it connected), is shown as waiting, never as connected (devicesSpec in
// the web app). It doesn't wait for ever: after p2pWaitingTTL it is taken off the list, and so off
// the owner's WittyRelays, where it would otherwise stay a way in for a key that never came (#713).
// A device added while signed in at home is left alone: it may well not connect from away for
// weeks, until its owner is away.

// p2pWaitingTTL is how long a device an invite added has to make its first request.
const p2pWaitingTTL = time.Hour

// p2pWaitingSweep is how often the list is looked through for such devices.
const p2pWaitingSweep = 5 * time.Minute

// p2pStartWaitingSweep starts the sweep, once per server.
func (s *Server) p2pStartWaitingSweep() {
	s.p2p.sweepOnce.Do(func() {
		logging.Go("p2p waiting devices", func() {
			t := time.NewTicker(p2pWaitingSweep)
			defer t.Stop()
			for {
				if s.p2p.on.Load() {
					s.p2pExpireWaiting(context.Background(), time.Now())
				}
				<-t.C
			}
		}, "cat", "p2p")
	})
}

// p2pExpireWaiting takes off the list each device an invite added that hasn't made a request
// within p2pWaitingTTL of being added, and says how many.
func (s *Server) p2pExpireWaiting(ctx context.Context, now time.Time) int {
	d := &s.p2p.devices
	if err := d.ensure(ctx, s); err != nil {
		return 0
	}
	gone := 0
	for _, v := range d.list() {
		if v.How != "invite" || v.LastSeen != 0 || now.Sub(time.Unix(v.Created, 0)) < p2pWaitingTTL {
			continue
		}
		// It may have connected since the list was read.
		if cur, ok := d.get(v.ID); !ok || cur.LastSeen != 0 {
			continue
		}
		if err := s.p2pRemoveDevice(ctx, v.ID); err != nil {
			s.Log.WarnContext(ctx, "a device that never connected couldn't be taken off the list", "cat", "p2p", "device", p2p.ShortID(v.ID), "err", err)
			continue
		}
		gone++
		logging.Audit(ctx, s.Log, "a device an invite added never connected, and was taken off the list after an hour", "cat", "p2p",
			"device", p2p.ShortID(v.ID), "name", v.Name, "userId", v.UserID)
	}
	return gone
}
