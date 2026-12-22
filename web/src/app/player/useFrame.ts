// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Pictures of a video at a moment (getItemFrame), for choosing one and for looking along the seek bar. The server cuts
// each with FFmpeg, so a moment is asked for only once it stays put, and an answer nobody wants any more is dropped.

import { useEffect, useState } from 'react'
import { getItemFrame } from '../api/client.generated'
import { Failed, type Http } from '../api/http'

const WAIT_MS = 250

async function frameUrl(http: Http, itemId: string, at: number, width: number, signal: AbortSignal): Promise<string> {
  const answer = await getItemFrame(http, itemId, { at: Math.round(at * 10) / 10, width: Math.round(width) }, { signal, headers: { Accept: 'image/jpeg' } })
  const picture = await answer.blob()
  signal.throwIfAborted()
  return URL.createObjectURL(picture)
}

/**
 * The picture at `at` seconds, `width` pixels wide; nothing is asked while either is null. The last picture stays until
 * the next has come. `missing`: this title has none (not a video, or a server without FFmpeg).
 */
export function useFrame(http: Http, itemId: string | null, at: number | null, width: number): { url?: string; missing: boolean } {
  const [got, setGot] = useState<{ id: string; url: string } | null>(null)
  const [none, setNone] = useState('')
  const missing = !!itemId && none === itemId
  useEffect(() => {
    if (!itemId || at === null || missing) return
    const stop = new AbortController()
    const timer = window.setTimeout(() => {
      frameUrl(http, itemId, at, width, stop.signal).then(
        (url) => setGot({ id: itemId, url }),
        (e) => { if (!stop.signal.aborted && e instanceof Failed && e.status === 404) setNone(itemId) })
    }, WAIT_MS)
    return () => { window.clearTimeout(timer); stop.abort() }
  }, [http, itemId, at, width, missing])
  useEffect(() => () => { if (got) URL.revokeObjectURL(got.url) }, [got])
  return { url: got && got.id === itemId ? got.url : undefined, missing }
}

/** The pictures at several moments, asked for one after another, for a strip along a timeline. */
export function useFrames(http: Http, itemId: string | null, times: number[], width: number): string[] {
  const [pictures, setPictures] = useState<string[]>([])
  const key = times.map((x) => x.toFixed(1)).join(',')
  useEffect(() => {
    setPictures([])
    if (!itemId || !key) return
    const stop = new AbortController()
    const made: string[] = []
    const timer = window.setTimeout(() => {
      void (async () => {
        for (const at of key.split(',').map(Number)) {
          made.push(await frameUrl(http, itemId, at, width, stop.signal))
          setPictures([...made])
        }
      })().catch(() => { /* no pictures: the times still say where */ })
    }, WAIT_MS)
    return () => { window.clearTimeout(timer); stop.abort(); made.forEach((u) => URL.revokeObjectURL(u)) }
  }, [http, itemId, key, width])
  return pictures
}
