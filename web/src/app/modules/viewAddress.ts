// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// The signed address of a module view's files (signViewAddress, kind files), for the view host's frame. It lasts at
// most an hour, so it is made anew before it runs out, only while the page is seen. A new address loads the frame again,
// so a view that plays something (a player view, or one that takes a controller) keeps the one it started with.

import { useEffect, useState } from 'react'
import { getItem, signViewAddress, type ModuleViews, type View } from '../api/client.generated'
import type { Http } from '../api/http'

const EARLY = 5 * 60_000
const LONGEST = 60 * 60_000
const AGAIN = 30_000

/** How long to keep an address: until five minutes before it ends. A clock that is far off doesn't renew in a loop. */
function keepFor(expiresAt: string): number {
  const left = Date.parse(expiresAt) - Date.now()
  return left > EARLY + AGAIN && left <= LONGEST + EARLY ? left - EARLY : LONGEST - 2 * EARLY
}

type Signed = { of: string; url: string; due: number; renewed: number }

/** `src` is null until it is signed; `renewed` counts the addresses after the first, each of which loads the frame again. */
export function useViewAddress(http: Http, module: ModuleViews, view: View) {
  const id = module.module, name = view.name
  const of = `${id}/${name}`
  const renews = !module.players.some((p) => p.view === name) && !view.features?.some((f) => f === 'gamepad' || f === 'pointer-lock')
  const [signed, setSigned] = useState<Signed | null>(null)
  const [failure, setFailure] = useState<{ of: string; error: unknown } | null>(null)
  const [seen, setSeen] = useState(!document.hidden)
  useEffect(() => {
    const see = () => setSeen(!document.hidden)
    document.addEventListener('visibilitychange', see)
    return () => document.removeEventListener('visibilitychange', see)
  }, [])
  const current = signed?.of === of ? signed : null
  const due = current?.due
  useEffect(() => {
    if (due !== undefined && (!seen || !renews)) return
    let gone = false, timer = 0
    const sign = () => signViewAddress(http, id, name, { kind: 'files' }).then((a) => {
      if (gone) return
      setSigned((was) => ({ of, url: a.url, due: Date.now() + keepFor(a.expiresAt), renewed: was?.of === of ? was.renewed + 1 : 0 }))
    }, (error) => {
      if (gone) return
      setFailure({ of, error })
      // A renewal that failed leaves the view as it is, and is tried again.
      if (due !== undefined) timer = window.setTimeout(sign, AGAIN)
    })
    if (due === undefined) void sign()
    else timer = window.setTimeout(sign, Math.max(0, due - Date.now()))
    return () => { gone = true; window.clearTimeout(timer) }
  }, [http, id, name, of, due, seen, renews])
  return { src: current?.url ?? null, renewed: current?.renewed ?? 0, failed: !current && failure?.of === of ? failure.error : null }
}

/**
 * What hello gives a view that was loaded again: a reader's `start` is where the person has got to since it was opened,
 * not where they were then. Everything else is as it was.
 */
export async function paramsNow(http: Http, module: ModuleViews, view: string, params: Record<string, unknown>): Promise<Record<string, unknown>> {
  if (!module.readers.some((r) => r.view === view) || typeof params.item !== 'string') return params
  const item = await getItem(http, params.item).catch(() => null)
  return item?.progress ? { ...params, start: item.progress.positionMs / 1000 } : params
}
