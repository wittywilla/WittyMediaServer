// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A watch party as the player host holds it: the party's own address is the player's page.
import { lazy, Suspense } from 'react'
import type { SyncLimits } from '../api/client.generated'
import type { PlayerSpec } from '../player/PlayerHost'
import { Spinner } from '../ui/parts'
import type { Seated } from './seat'

const PartyPlayer = lazy(() => import('./PartyPlayer'))

export function partySpec(here: Seated, limits: SyncLimits, offered: { id: string; title: string } | undefined, onOffered: () => void): PlayerSpec {
  const route = '/party/' + encodeURIComponent(here.room.code)
  return {
    kind: 'party', id: here.room.id, route, to: route,
    render: (view) => <Suspense fallback={view.docked ? null : <Spinner />}><PartyPlayer first={here.room} held={here.held} limits={limits} offered={offered} onOffered={onOffered} view={view} /></Suspense>,
  }
}
