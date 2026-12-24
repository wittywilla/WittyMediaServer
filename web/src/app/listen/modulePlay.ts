// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Something of a module's that the app's own player plays (openModulePlay): its page's address, and what the
// server's answer says to play. Pure.
import { serverStream } from '../../sdui/routes.ts'
import type { Stream } from '../../sdui/screens'

/** Where a module's play is: one of the module's own keys, or an item of a kind its player opens. */
export const modulePlayPath = (module: string, what: { key: string } | { item: string }) =>
  `/play-module/${encodeURIComponent(module)}?${new URLSearchParams(what)}`

export type ModuleStream = Stream & { session: string }

/**
 * The play action the server answered, as a stream and how many are in its queue; null when it isn't one this app may
 * play: only a path of this server, with the session it is reported under.
 */
export function moduleStream(answer: unknown): { stream: ModuleStream; count: number } | null {
  const a = answer as { type?: unknown; url?: unknown; params?: Record<string, unknown> } | null
  if (!a || a.type !== 'play') return null
  const url = serverStream(a.url)
  const { queue, start: _start, shuffle: _shuffle, ...rest } = a.params ?? {}
  if (!url || typeof rest.session !== 'string' || !rest.session) return null
  return { stream: { ...(rest as Omit<Stream, 'url'>), session: rest.session, url }, count: Array.isArray(queue) ? queue.length : 1 }
}

/** A path the server gave under /api/v2, as this app's requests take it; '' for anything else. */
export const underApi = (path: unknown): string => serverStream(path)?.slice('/api/v2'.length) ?? ''
