// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// How videos look while they play, as the account keeps it for all of a person's devices, and as the players here read
// it (player/viewPrefs.ts). The two name one thing differently: the remote that floats is a sheet to the player.

import { useEffect, useRef } from 'react'
import type { PlayerLook } from '../../sdui/screens'
import { onGlobalView, takeGlobalView, type ViewPrefs } from '../../player/viewPrefs'
import { getPlayerSettings, setPlayerSettings } from '../api/client.generated'
import type { Http } from '../api/http'
import { useChanges } from '../events'
import { useSession } from '../session'

export type KeptLook = { player?: PlayerLook; music?: Record<string, unknown> }

const SAME = ['seekBar', 'chapterMarks', 'hideAfter', 'subtitleSize', 'subtitleStyle', 'picture', 'remote', 'forcedSubs', 'discLocks', 'controls', 'scenesPause'] as const

export function toView(look: PlayerLook): Partial<ViewPrefs> {
  const out: Record<string, unknown> = {}
  for (const k of SAME) if (look[k] !== undefined) out[k] = look[k]
  if (look.remoteStyle) out.remoteStyle = look.remoteStyle === 'floating' ? 'sheet' : look.remoteStyle
  return out as Partial<ViewPrefs>
}

export function toLook(view: Partial<ViewPrefs>): PlayerLook {
  const out: Record<string, unknown> = {}
  for (const k of SAME) if (view[k] !== undefined) out[k] = view[k]
  if (view.remoteStyle) out.remoteStyle = view.remoteStyle === 'sheet' ? 'floating' : view.remoteStyle
  return out as PlayerLook
}

export const readLook = async (http: Http) => (await (await getPlayerSettings(http)).json()) as KeptLook

/** Changes some of it. The server keeps the whole, so what is kept is read first; one change waits for the one before. */
let last: Promise<unknown> = Promise.resolve()
export function changeLook(http: Http, patch: PlayerLook): Promise<KeptLook> {
  const next = last.catch(() => {}).then(async () => {
    const now = await readLook(http)
    const kept = { ...now, player: { ...now.player, ...patch } }
    await setPlayerSettings(http, kept as Parameters<typeof setPlayerSettings>[1])
    takeGlobalView(toView(kept.player))
    return kept
  })
  last = next
  return next
}

/** Keeps the players' copy in step with the account, for as long as someone is signed in. */
export function useAccountLook() {
  const { http, me } = useSession()
  const who = me?.id
  const read = useRef(() => {})
  read.current = () => { if (who) readLook(http).then((k) => takeGlobalView(toView(k.player ?? {})), () => { /* what was kept here goes on */ }) }
  useEffect(() => { read.current() }, [http, who])
  useChanges(['me'], () => read.current())
  useEffect(() => (who ? onGlobalView((patch) => {
    const look = toLook(patch)
    if (Object.keys(look).length) void changeLook(http, look).catch(() => { /* it is as chosen here, until the account can be asked */ })
  }) : undefined), [http, who])
}
