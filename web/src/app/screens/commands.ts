// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A server page's commands, as plain rules (commands.test.mjs): what is posted to runCommand
// (POST /api/v2/commands/{op}), how its reply is read, and in what order an Answer is carried out
// (WittyModule docs/screens/admin-screens.md, "How a command is run" and "What a command answers").
// No command is ever mapped to a route here: the server knows its ops, a module's as <module>:<name>.

import type { CommandRequest } from '../api/client.generated'
import type { Action, Answer, Node } from '../../sdui/screens'

/** What is posted for a command action pressed on a page (and in a section of it). */
export function commandRequest(screen: string, a: Action, section?: string, extra?: Record<string, unknown>): CommandRequest {
  const params = { ...(a.params || {}), ...(extra || {}) }
  // runCommand takes an item of at most 40 characters and refuses the whole command over a longer one, such as a
  // podcast's feed address (which its params carry too).
  const item = a.item && a.item.length <= 40 ? a.item : ''
  return { screen, ...(section ? { section } : {}), ...(item ? { item } : {}), ...(Object.keys(params).length ? { params } : {}) }
}

/** A failure as the page shows it: title, detail and fix (admin-screens.md). */
export type Failure = { status: number; title: string; detail?: string; fix?: string; code?: string }

/** The reply, read: an Answer to carry out, a failure to show, or a server that doesn't run this command yet. */
export type Reply = { kind: 'answer'; answer: Answer } | { kind: 'failed'; failure: Failure } | { kind: 'newer' }

const text = (v: unknown) => (typeof v === 'string' && v.trim() ? v : undefined)

export function readReply(status: number, data: unknown): Reply {
  if (status === 501) return { kind: 'newer' }
  const body = (data && typeof data === 'object' ? data : {}) as Record<string, unknown>
  if (status >= 200 && status < 300) return { kind: 'answer', answer: body as Answer }
  // A 422 whose errors name controls is shown as the controls' errors, as an Answer would.
  const errors = body.errors && typeof body.errors === 'object' && !Array.isArray(body.errors) ? body.errors as Record<string, unknown> : null
  if (status === 422 && errors && Object.values(errors).every((m) => typeof m === 'string')) return { kind: 'answer', answer: { errors: errors as Record<string, string> } }
  return {
    kind: 'failed',
    failure: { status, title: text(body.title) || fallbackTitle(status), detail: text(body.detail), fix: text(body.fix), code: text(body.code) },
  }
}

// Words for a failure that came without a title (a proxy's own page, a dropped connection).
function fallbackTitle(status: number): string {
  if (status === 403) return 'You can’t do that here.'
  if (status === 404) return 'This server doesn’t know that command.'
  if (status === 413) return 'That file is too large.'
  if (status === 0) return 'The server couldn’t be reached.'
  return 'That didn’t work.'
}

/** One thing an Answer asks for, in the order it is carried out. */
export type Step =
  | { do: 'errors'; errors: Record<string, string> }
  | { do: 'set'; values: Record<string, unknown> }
  | { do: 'replace'; nodes: Node[] }
  | { do: 'refresh'; sections: string[] | 'page' }
  | { do: 'go'; action: Action }
  | { do: 'close' }
  | { do: 'message'; text: string; tone: 'info' | 'success' | 'warning' | 'error' }

const TONES = new Set(['info', 'success', 'warning', 'error'])

/** An Answer as steps. Errors stop everything else: each named control shows its message, and nothing else happens. */
export function stepsOf(answer: Answer): Step[] {
  const errors = answer.errors && Object.keys(answer.errors).length ? answer.errors : null
  if (errors) return [{ do: 'errors', errors }]
  const out: Step[] = []
  if (answer.set && Object.keys(answer.set).length) out.push({ do: 'set', values: answer.set })
  if (answer.replace?.length) out.push({ do: 'replace', nodes: answer.replace })
  const r = answer.refresh
  if (r === true) out.push({ do: 'refresh', sections: 'page' })
  else if (Array.isArray(r) && r.length) out.push({ do: 'refresh', sections: r.filter((s): s is string => typeof s === 'string') })
  if (answer.go) out.push({ do: 'go', action: answer.go })
  if (answer.close) out.push({ do: 'close' })
  if (text(answer.message)) out.push({ do: 'message', text: answer.message!, tone: (TONES.has(answer.tone || '') ? answer.tone : 'info') as 'info' })
  return out
}

/**
 * Only the named sections of a page read again: each comes from the fresh page, and everything else stays as it is drawn
 * (rows filled in further down, another form's values being typed). A section the fresh page no longer has goes; one it
 * has that isn't drawn yet is left for the next whole read, since there is no telling where it goes.
 */
export function refreshSections(drawn: Node, fresh: Node, ids: string[]): Node {
  let out = drawn
  for (const id of ids) {
    if (!has(out, id)) continue
    const now = find(fresh, id)
    out = now ? swap(out, id, now) : drop(out, id)
  }
  return out
}

const find = (n: Node, id: string): Node | null => {
  if (n.id === id) return n
  for (const c of n.children || []) { const hit = find(c, id); if (hit) return hit }
  return null
}
const has = (n: Node, id: string) => find(n, id) !== null
const swap = (n: Node, id: string, now: Node): Node => {
  if (n.id === id) return now
  if (!n.children?.length) return n
  let changed = false
  const kids = n.children.map((c) => { const r = swap(c, id, now); if (r !== c) changed = true; return r })
  return changed ? { ...n, children: kids } : n
}
const drop = (n: Node, id: string): Node => {
  if (!n.children?.length) return n
  let changed = false
  const kids: Node[] = []
  for (const c of n.children) {
    if (c.id === id) { changed = true; continue }
    const r = drop(c, id)
    if (r !== c) changed = true
    kids.push(r)
  }
  return changed ? { ...n, children: kids } : n
}

/** The section of the page a node is in: the page's own child that holds it (the server checks the command is offered there). */
export function sectionOf(root: Node, id: string): string | undefined {
  const holds = (n: Node): boolean => n.id === id || (n.children || []).some(holds)
  return (root.children || []).find(holds)?.id
}

/** The page with an Answer's `set` laid on it: each named control takes its new value. */
export function setControls(root: Node, values: Record<string, unknown>): Node {
  const walk = (n: Node): Node => {
    const c = (n.props as { control?: { name?: string } } | undefined)?.control
    const kids = n.children?.map(walk)
    const named = c?.name && Object.hasOwn(values, c.name)
    if (!named && kids === undefined) return n
    return { ...n, ...(kids ? { children: kids } : {}), ...(named ? { props: { ...n.props, control: { ...c, value: values[c!.name!] } } } : {}) } as Node
  }
  return walk(root)
}

/** `queue.play` made the queue and answers with a play of its first title: what plays is the queue, not that title alone. */
export const playsQueue = (a: Action, go: Action): boolean => a.op === 'queue.play' && go.type === 'play'

/** What the person must give before a command runs: a yes, their password (and sign-in code), a phrase typed out. */
export const asksFirst = (a: Action): boolean => !!(a.confirm || a.reauth || a.phrase)
