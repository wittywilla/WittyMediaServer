// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A title's canvas, and whether this device should show it (rules.ts).
import { useCallback, useEffect, useMemo, useState, useSyncExternalStore } from 'react'
import { useUserPref } from '../../ui/userPrefs'
import { getCanvas, getItem, type Canvas, type ItemCanvas } from '../api/client.generated'
import type { Http } from '../api/http'
import { ALBUM_SAMPLE, albumPick, canvasBlocked, wantsListing, type Device } from './rules'

type Nav = Navigator & { connection?: { saveData?: boolean; addEventListener?: (t: string, f: () => void) => void; removeEventListener?: (t: string, f: () => void) => void }; deviceMemory?: number }
const nav = () => navigator as Nav
const motion = () => window.matchMedia('(prefers-reduced-motion: reduce)')
const watchDevice = (tell: () => void) => {
  const m = motion(), c = nav().connection
  m.addEventListener('change', tell)
  c?.addEventListener?.('change', tell)
  return () => { m.removeEventListener('change', tell); c?.removeEventListener?.('change', tell) }
}
const deviceKey = () => `${motion().matches ? 1 : 0}${nav().connection?.saveData ? 1 : 0}${(nav().deviceMemory ?? 8) <= 2 || (navigator.hardwareConcurrency || 8) <= 2 ? 1 : 0}`

export function useDevice(): Device {
  const key = useSyncExternalStore(watchDevice, deviceKey)
  const [on] = useUserPref('canvases', true)
  return useMemo(() => ({ reducedMotion: key[0] === '1', saveData: key[1] === '1', weak: key[2] === '1', off: on === false }), [key, on])
}

const watchTab = (tell: () => void) => { document.addEventListener('visibilitychange', tell); return () => document.removeEventListener('visibilitychange', tell) }
export const useTabHidden = () => useSyncExternalStore(watchTab, () => document.visibilityState === 'hidden')

// A canvas made, uploaded or removed here: whatever shows it asks again.
const changed = new Map<string, Set<() => void>>()
export function noteCanvasChanged(itemId: string) { changed.get(itemId)?.forEach((f) => f()) }
function onCanvasChanged(itemId: string, f: () => void) {
  const set = changed.get(itemId) ?? new Set<() => void>()
  changed.set(itemId, set)
  set.add(f)
  return () => { set.delete(f); if (!set.size) changed.delete(itemId) }
}

/**
 * The canvas of one title. Nothing is asked when this device wouldn't show one, unless an administrator is looking.
 * going: for a player. The last song's canvas is kept until the next one's is known, so songs that share one don't start
 * it over, and the server's small ready copy is asked for too.
 */
export function useCanvas(http: Http, itemId: string | null | undefined, admin = false, going = false) {
  const device = useDevice()
  const ask = !!itemId && wantsListing(device, admin)
  const [got, setGot] = useState<{ item: string; canvas: Canvas | null; small?: ItemCanvas; stamp: number; failed?: unknown } | null>(null)
  const [asks, setAsks] = useState(0)
  const reload = useCallback(() => setAsks((n) => n + 1), [])
  useEffect(() => (itemId ? onCanvasChanged(itemId, reload) : undefined), [itemId, reload])
  useEffect(() => {
    if (!ask || !itemId) return
    let on = true
    const both = async () => {
      const canvas = await getCanvas(http, itemId)
      // Without the small copy the clip itself is played.
      const small = going && canvas.available && !canvas.refused ? (await getItem(http, itemId).catch(() => null))?.canvas : undefined
      return { canvas, small }
    }
    both().then(({ canvas, small }) => { if (on) setGot({ item: itemId, canvas, small, stamp: asks }) },
      (failed) => { if (on) setGot({ item: itemId, canvas: null, stamp: asks, failed }) })
    return () => { on = false }
  }, [http, itemId, ask, asks, going])
  const mine = got && (got.item === itemId || (going && itemId)) ? got : null
  const info = mine?.canvas ?? null
  return { info, item: mine?.item, small: mine?.small?.ready ? mine.small : undefined, failed: mine?.failed, stamp: mine?.stamp ?? 0, blocked: canvasBlocked(device, info), reload, device }
}

/** An album's canvas: the one most of its first few songs share. */
export function useAlbumCanvas(http: Http, trackIds: string[]) {
  const device = useDevice()
  const key = trackIds.slice(0, ALBUM_SAMPLE).join(',')
  const ask = !!key && wantsListing(device, false)
  const [pick, setPick] = useState<{ id: string; canvas: Canvas | null } | null>(null)
  useEffect(() => {
    setPick(null)
    if (!ask) return
    let on = true
    void Promise.all(key.split(',').map(async (id) => ({ id, canvas: await getCanvas(http, id).catch(() => null) })))
      .then((all) => { if (on) setPick(albumPick(all)) })
    return () => { on = false }
  }, [http, key, ask])
  return { itemId: pick?.id, info: pick?.canvas ?? null, blocked: canvasBlocked(device, pick?.canvas) }
}
