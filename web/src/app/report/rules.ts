// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What an error report of this app holds, and how many are sent. Nothing here draws, asks or imports anything that does,
// so rules.test.mjs runs it as it is.
//
// Sent: the error's words and stack, the page's address with every name and number in it taken out, and when. Never: the
// query or hash of an address, the server's own address, a token, an e-mail or network address, or quoted text (which may
// be something somebody typed).

export const WINDOW_MS = 60_000
/** How many different errors go in one window; the rest are only counted. */
export const BURST = 5
const MESSAGE_MOST = 1000
const STACK_MOST = 4000

export type Raw = { kind: 'js' | 'render' | 'request'; message: string; stack?: string; request?: string }
export type Event = { level: 'error' | 'warn'; kind: string; message: string; stack?: string; page: string; time: string; count: number; request?: string }

/** A part of an address that may be kept: one of the app's own page names. */
const WORD = /^[a-z]+(-[a-z]+)*$/
/** After these, what follows is a page's own name; after anything else it may be somebody's. */
const OPEN = new Set(['settings', 'help', 'setup'])

export function pageOf(pathname: string): string {
  const parts = pathname.split(/[?#]/)[0].split('/').filter(Boolean)
  return '/' + parts.map((p, i) => ((i === 0 || OPEN.has(parts[i - 1])) && WORD.test(p) && p.length <= 24 ? p : ':id')).join('/')
}

/** Words with everything that could name a person or open a door taken out. */
export function scrub(text: string): string {
  return text
    // An address keeps only its path (where in the app's code it was), without the server, the query or the hash.
    .replace(/\b(?:https?|wss?|blob):(?:\/\/)?[^\s"'()<>]+/gi, (u) => {
      const path = u.replace(/^blob:/i, '').replace(/^[a-z]+:\/\/[^/]*/i, '').split(/[?#]/)[0]
      // The app's own files keep their names, and the line and column after them.
      const own = /^\/assets\/[\w.-]+(?::\d+){0,2}$/.test(path)
      return own ? path : pageOf(path.replace(/(:\d+)+$/, ''))
    })
    .replace(/\bBearer\s+[\w.~+/=-]+/gi, 'Bearer [hidden]')
    .replace(/([?&](?:token|st|key|code|pin|password)=)[^&\s"'#)]*/gi, '$1[hidden]')
    .replace(/[^\s@"'()<>]+@[^\s@"'()<>]+\.[a-z]{2,}/gi, '[email]')
    .replace(/\b\d{1,3}(?:\.\d{1,3}){3}(?::\d+)?\b/g, '[address]')
    .replace(/(?:\b[A-Za-z]:\\|\/(?:Users|home|Volumes|mnt|media)\/)[^\s"'()<>:]*/g, '[path]')
    .replace(/\b(?=[\w-]*\d)(?=[\w-]*[A-Za-z])[\w-]{20,}\b(?!\.(?:js|css)\b)/g, '[id]')
}

/**
 * Quoted words in a message may be what somebody typed. Only the name of a property or function the code asked for
 * stays, since that is what says where it went wrong.
 */
export function unquote(message: string): string {
  return message.replace(/(\b(?:reading|setting) )?(?:'([^'\n]*)'|"([^"\n]*)"|`([^`\n]*)`)/g, (all, asked: string | undefined, a?: string, b?: string, c?: string) =>
    (asked && /^[A-Za-z_$][\w$]{0,40}$/.test(a ?? b ?? c ?? '') ? all : `${asked ?? ''}“…”`))
}

// A stack's first lines repeat the message, quoted words and all: only the lines that say where are kept.
const frames = (stack: string) => stack.split('\n').filter((l) => /^\s*at |@|:\d+:\d+\)?\s*$/.test(l) || /^\s+in /.test(l)).join('\n')

export function eventOf(raw: Raw, pathname: string, now: number): Event {
  const message = unquote(scrub(raw.message || 'unknown error')).slice(0, MESSAGE_MOST)
  const stack = raw.stack ? scrub(frames(raw.stack)).slice(0, STACK_MOST) : ''
  return { level: 'error', kind: raw.kind, message, ...(stack ? { stack } : {}), page: pageOf(pathname), time: new Date(now).toISOString(), count: 1, ...(raw.request && /^[\w.:-]{1,64}$/.test(raw.request) ? { request: raw.request } : {}) }
}

export type Queue = {
  add: (event: Event, now: number) => void
  /** What to send now, at most 25. */
  take: (now: number) => Event[]
  /** When there will next be something to send, or undefined when there is nothing. */
  due: (now: number) => number | undefined
  clear: () => void
}

export function makeQueue(): Queue {
  let waiting: Event[] = []
  let start = -WINDOW_MS
  let used = 0
  let left = 0
  const roll = (now: number) => {
    if (now - start < WINDOW_MS) return
    if (left > 0) waiting.push({ level: 'warn', kind: 'js', message: `${left} more errors were not sent`, page: '/', time: new Date(now).toISOString(), count: left })
    start = now; used = 0; left = 0
  }
  return {
    add(event, now) {
      roll(now)
      const same = waiting.find((e) => e.message === event.message && e.kind === event.kind)
      if (same) { same.count++; return }
      if (used >= BURST) { left++; return }
      used++
      waiting.push(event)
    },
    take(now) { roll(now); return waiting.splice(0, 25) },
    due: (now) => (waiting.length ? now : left > 0 ? start + WINDOW_MS : undefined),
    clear() { waiting = []; left = 0 },
  }
}
