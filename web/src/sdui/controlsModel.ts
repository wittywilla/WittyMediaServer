// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// How controls work on each other, as every app works it out (witty-screens' controls.rs): whether a row's conditions
// hold among the rows it is one of, what a Form sends, and what is wrong with what someone typed. Plain functions over
// the page's nodes; what someone has changed is laid over them first (withChanges).

import { t, tx } from './words.ts'
import type { Control, ControlCondition, Node } from './screens'

export const controlOf = (n: Node): Control | undefined => (n.props as { control?: Control } | undefined)?.control

/** What someone has changed and not saved: a value by the control's key. */
export type Changes = Record<string, unknown>

/** What a control's change is kept under: its name, or for one tick of several that share a name, which one it is. */
export const keyOf = (c: Control): string => (c.type === 'check' && c.option ? `${c.name || ''}\u0000${c.option}` : c.name || '')

/** The nodes with the changes laid over them. A radio's change is the option chosen, and turns the others off. */
export function withChanges(nodes: Node[], changes: Changes): Node[] {
  if (!Object.keys(changes).length) return nodes
  return nodes.map((n) => {
    const c = controlOf(n)
    const children = n.children?.length ? withChanges(n.children, changes) : n.children
    const key = c && keyOf(c)
    if (!c || !key || !Object.hasOwn(changes, key)) return children === n.children ? n : { ...n, children } as Node
    const v = changes[key]
    return { ...n, ...(children ? { children } : {}), props: { ...n.props, control: { ...c, value: c.type === 'radio' && c.option ? v === c.option : v } } } as Node
  })
}

/** A value counts as set when it isn't empty, false or 0. */
const truthy = (v: unknown): boolean => (Array.isArray(v) ? v.length > 0 : v && typeof v === 'object' ? Object.keys(v).length > 0 : !!v)

/** The value the control `name` has among `rows`: for ticks that share it, the list chosen; for radios, the one chosen. */
export function valueOf(rows: Node[], name: string): unknown {
  const named = rows.map(controlOf).filter((c): c is Control => !!c && c.name === name)
  if (!named.length) return null
  if (named[0].type === 'check' && named[0].option) return named.filter((c) => c.value === true).map((c) => c.option)
  if (named[0].type === 'radio' && named[0].option) return named.find((c) => c.value === true)?.option ?? null
  return named[0].value ?? null
}

function holds(cond: ControlCondition | undefined, rows: Node[]): boolean {
  if (!cond) return true
  const v = valueOf(rows, cond.name)
  const yes = cond.equals === undefined ? truthy(v)
    // A list holds a value when the value is one of it: a tick's choice.
    : Array.isArray(v) && !Array.isArray(cond.equals) ? v.includes(cond.equals)
      : JSON.stringify(v) === JSON.stringify(cond.equals)
  return yes !== (cond.not === true)
}

/** Whether a row shows: one with no control always does. */
export const shown = (n: Node, rows: Node[]): boolean => holds(controlOf(n)?.showIf, rows)
/** Whether a control can be changed now. */
export const enabled = (c: Control, rows: Node[]): boolean => !c.disabled && holds(c.enabledIf, rows)

const typedNumber = (v: unknown): unknown => (typeof v === 'string' ? (v.trim() !== '' && Number.isFinite(Number(v)) ? Number(v) : null) : v ?? null)

/** The value a control sends: a number field's a number (none when it is empty), the others' as they are. */
export const sent = (c: Control, v: unknown): unknown => (c.type === 'field' && c.input === 'number' ? typedNumber(v) : v ?? null)

/**
 * What a Form sends when it is saved: every named control of a row that shows, by name, an emptied one as empty so that
 * it can be cleared. A stored secret sends nothing unless a new one was typed.
 */
export function formValues(nodes: Node[] | undefined, changes: Changes = {}): Record<string, unknown> {
  const out: Record<string, unknown> = {}
  const walk = (rows: Node[]) => {
    for (const n of rows) {
      if (!shown(n, rows)) continue
      const c = controlOf(n)
      if (c?.name) {
        if ((c.type === 'check' || c.type === 'radio') && c.option) { if (!Object.hasOwn(out, c.name)) out[c.name] = valueOf(rows, c.name) }
        else if (c.type === 'secret') { if (Object.hasOwn(changes, keyOf(c)) && truthy(c.value)) out[c.name] = c.value }
        else out[c.name] = sent(c, c.value)
      }
      walk(n.children || [])
    }
  }
  walk(withChanges(nodes || [], changes))
  return out
}

/** Whether a Form holds something to save: a change that isn't what the server has already. */
export function changed(nodes: Node[] | undefined, changes: Changes): boolean {
  const was = formValues(nodes), now = formValues(nodes, changes)
  return Object.keys({ ...was, ...now }).some((k) => JSON.stringify(was[k] ?? null) !== JSON.stringify(now[k] ?? null))
}

/** What is wrong with a control's value, in words, or ''. The server checks the same again when it is saved. */
export function problemOf(c: Control, value: unknown, others: (name: string) => unknown): string {
  const text = typeof value === 'string' ? value : value === null || value === undefined ? '' : String(value)
  // A tick or a switch that is required must be on. A secret already stored needs nothing typed.
  if (c.type === 'switch' || c.type === 'check') return c.required && !c.option && value !== true ? t('This has to be on.') : ''
  const empty = Array.isArray(value) ? value.length === 0 : text === ''
  if (c.matches && text !== String(others(c.matches) ?? '')) return t('These don’t match.')
  if (empty) return c.required && !(c.type === 'secret' && c.hasValue) ? t('This can’t be empty.') : ''
  if (c.type === 'field' && c.input === 'number') {
    const n = typedNumber(text)
    if (typeof n !== 'number') return t('This has to be a number.')
    if (c.min !== undefined && n < c.min) return t('This can’t be less than {n}.', { n: c.min })
    if (c.max !== undefined && n > c.max) return t('This can’t be more than {n}.', { n: c.max })
    return ''
  }
  if (c.type !== 'field' && c.type !== 'secret' && c.type !== 'path') return ''
  if (c.minLength && Array.from(text).length < c.minLength) return t('This needs at least {n} characters.', { n: c.minLength })
  if (c.pattern && !wholly(c.pattern, text)) return tx(c.patternHint) || t('This isn’t written the right way.')
  return ''
}

// The whole text matches. The server sends only what Rust and JavaScript read alike; one this browser can't read is
// left to the server to check.
function wholly(pattern: string, text: string): boolean {
  try { return new RegExp(`^(?:${pattern})$`, 'u').test(text) } catch { return true }
}

/** Every control of a Form that is wrong, by its key, in the page's order. */
export function problems(nodes: Node[] | undefined, changes: Changes): Record<string, string> {
  const out: Record<string, string> = {}
  const walk = (rows: Node[]) => {
    for (const n of rows) {
      if (!shown(n, rows)) continue
      const c = controlOf(n)
      if (c && enabled(c, rows)) { const why = problemOf(c, c.value, (name) => valueOf(rows, name)); if (why) out[keyOf(c)] = why }
      walk(n.children || [])
    }
  }
  walk(withChanges(nodes || [], changes))
  return out
}
