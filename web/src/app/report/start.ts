// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Sends what goes wrong in this app to the log of this server, only while its owner lets apps do so. Reporting never
// makes anything worse: a report that fails is dropped, and nothing here throws into the page.
import { getAppChoices, reportClientErrors } from '../api/client.generated'
import { Failed, onFault, type Http } from '../api/http'
import { eventOf, makeQueue, type Raw } from './rules'

const SOON_MS = 1500
/** How long the owner's choice is believed before it is asked for again. */
const ASK_MS = 5 * 60_000

const queue = makeQueue()
let sink: (() => void) | null = null

/** Notes an error. Held, within the limit, until reporting has started. */
export function report(raw: Raw) {
  try {
    const now = Date.now()
    queue.add(eventOf(raw, location.pathname, now), now)
    sink?.()
  } catch { /* a report must not cause an error */ }
}

const wordsOf = (reason: unknown): Raw => {
  const e = reason as { message?: unknown; stack?: unknown } | null
  return {
    kind: 'js',
    message: e && typeof e.message === 'string' && e.message ? e.message : 'a promise was rejected',
    stack: e && typeof e.stack === 'string' ? e.stack : undefined,
    request: reason instanceof Failed ? reason.request : undefined,
  }
}

/** Starts listening and sending, for someone signed in. Returns how to stop. */
export function startReporting(http: Http, version = ''): () => void {
  let timer = 0
  let stopped = false
  let allowed = false
  let askedAt = 0

  const send = async () => {
    timer = 0
    try {
      if (!askedAt || Date.now() - askedAt > ASK_MS) {
        // Unknown is off.
        allowed = false
        askedAt = Date.now()
        allowed = (await getAppChoices(http)).clientLogs === true
      }
      if (stopped) return
      if (!allowed) { queue.clear(); return }
      const events = queue.take(Date.now())
      if (events.length) await reportClientErrors(http, { app: 'web', version, device: (navigator.platform || 'unknown').slice(0, 60), events })
    } catch { queue.clear() }
    if (!stopped) schedule()
  }
  const schedule = () => {
    if (timer || stopped) return
    const due = queue.due(Date.now())
    if (due !== undefined) timer = window.setTimeout(() => void send(), Math.max(SOON_MS, due - Date.now()))
  }

  const failed = (e: ErrorEvent) => {
    // Another program's scripts, and a warning browsers raise that harms nothing.
    if (/^(chrome|moz|safari)(-web)?-extension:/.test(e.filename || '') || /ResizeObserver loop|^Script error\.?$/.test(e.message || '')) return
    report({ kind: 'js', message: e.message || 'error', stack: (e.error as Error | undefined)?.stack })
  }
  const rejected = (e: PromiseRejectionEvent) => {
    const name = (e.reason as { name?: string } | null)?.name
    // A call to the server that failed is already in the server's log, and a call given up on is no fault.
    if (name === 'Failed' || name === 'AbortError') return
    report(wordsOf(e.reason))
  }
  window.addEventListener('error', failed)
  window.addEventListener('unhandledrejection', rejected)
  // The server's own failures, tied to its log by the request's id. Neither the address asked nor its words go along.
  onFault((f) => report({ kind: 'request', message: `the server failed: ${f.code} (${f.status})`, request: f.request }))
  sink = schedule
  schedule()
  return () => {
    stopped = true
    window.clearTimeout(timer)
    window.removeEventListener('error', failed)
    window.removeEventListener('unhandledrejection', rejected)
    onFault(undefined)
    if (sink === schedule) sink = null
  }
}
