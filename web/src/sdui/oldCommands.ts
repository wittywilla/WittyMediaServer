// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The old shell's way of running a command: the request of /api/v1 each op stands for, from GET /sdui/catalog. The app
// posts a command by its op instead (app/screens/commands.ts); this goes with the old shell (SduiPage.tsx).

import type { Action } from './screens.ts'

export type Request = { do: 'request'; method: 'POST' | 'PUT' | 'DELETE'; path: string; body?: unknown } | { do: 'queue'; item: string } | { do: 'nothing' }

// The catalogue's commands (GET /sdui/catalog `commands`): the request each op carries out and the values besides {item}
// it needs (docs/SDUI.md, "Commands"). Set when the catalogue has been read.
export type CommandSpec = { op: string; method: string; path: string; body?: string; params?: { name: string; type: 'string' | 'int' | 'bool' | 'ints' | 'object'; required?: boolean }[] }
let commandSpecs = new Map<string, CommandSpec>()
export const setCommandSpecs = (list: CommandSpec[]) => { commandSpecs = new Map(list.map((c) => [c.op, c])) }
const inJSON = (v: string) => JSON.stringify(v).slice(1, -1)

// commandRequest: a catalogue command as a request. {item} is the action's item as it is; each parameter goes in place
// of {name}, from the action's params: URL-escaped in the path, escaped as a JSON string in the body, and for an int
// parameter the quoted token is replaced by the number. A parameter not given is an empty string.
// objectParam: an `object` parameter from a Form's controls named `<param>.<key>` (`rule.yearFrom`): each is a key; a number field
// gives a number, an empty control gives no key, and a key ending `[]` (`rule.genres[]`) splits comma-separated text into a list.
export function objectParam(name: string, params: Record<string, unknown> | undefined): Record<string, unknown> {
  const out: Record<string, unknown> = {}
  for (const [k, v] of Object.entries(params || {})) {
    if (!k.startsWith(name + '.')) continue
    let key = k.slice(name.length + 1)
    if (v === undefined || v === null || v === '') continue
    if (key.endsWith('[]')) {
      key = key.slice(0, -2)
      const parts = (Array.isArray(v) ? v.map(String) : String(v).split(',')).map((x) => x.trim()).filter(Boolean)
      if (parts.length) out[key] = parts
    } else out[key] = typeof v === 'number' || typeof v === 'boolean' ? v : v
  }
  return out
}

export function commandRequest(spec: CommandSpec, a: Action): Request {
  const given = (n: string) => { const v = a.params?.[n]; return v === undefined || v === null ? '' : String(v) }
  const item = a.item ?? ''
  if (spec.params?.some((p) => p.required && p.type !== 'object' && given(p.name) === '')) return { do: 'nothing' }
  let path = spec.path.replace(/^\/api(\/v1)?/, '').replaceAll('{item}', encodeURIComponent(item))
  let body = spec.body
  for (const p of spec.params || []) {
    path = path.replaceAll(`{${p.name}}`, encodeURIComponent(given(p.name)))
    if (!body) continue
    const token = `"{${p.name}}"`
    const v = a.params?.[p.name]
    if (p.type === 'int') body = body.replaceAll(token, String(Number(given(p.name)) || 0))
    else if (p.type === 'bool') body = body.replaceAll(token, v === true || given(p.name) === 'true' ? 'true' : 'false')
    else if (p.type === 'ints') body = body.replaceAll(token, JSON.stringify((Array.isArray(v) ? v : given(p.name).split(',')).map(Number).filter((n) => Number.isFinite(n) && String(n) !== '')))
    else if (p.type === 'object') body = body.replaceAll(token, JSON.stringify(objectParam(p.name, a.params)))
    else body = body.replaceAll(`{${p.name}}`, inJSON(given(p.name)))
  }
  if (body) body = body.replaceAll('{item}', inJSON(item))
  const method = spec.method === 'PUT' ? 'PUT' : spec.method === 'DELETE' ? 'DELETE' : 'POST'
  let parsed: unknown
  if (body) { try { parsed = JSON.parse(body) } catch { return { do: 'nothing' } } }
  return { do: 'request', method, path, body: parsed }
}

const numeric = (id: string): number | string => (/^\d+$/.test(id) ? Number(id) : id)

/** The request an op stands for, or nothing when the catalogue doesn't have it. */
export function requestOf(a: Action): Request {
  switch (a.op) {
    case 'watchLater.add': return a.item ? { do: 'request', method: 'POST', path: '/collections/watch-later/items', body: a.item.startsWith('show-') ? { shows: [numeric(a.item.slice(5))] } : { items: [numeric(a.item)] } } : { do: 'nothing' }
    case 'watched.set': return a.item ? { do: 'request', method: 'POST', path: `/items/${encodeURIComponent(a.item)}/progress`, body: { watched: true } } : { do: 'nothing' }
    case 'watched.clear': return a.item ? { do: 'request', method: 'DELETE', path: `/items/${encodeURIComponent(a.item)}/progress` } : { do: 'nothing' }
    case 'queue.add': return a.item ? { do: 'queue', item: a.item } : { do: 'nothing' }
  }
  const spec = a.op ? commandSpecs.get(a.op) : undefined
  return spec && spec.method !== 'GET' ? commandRequest(spec, a) : { do: 'nothing' }
}
