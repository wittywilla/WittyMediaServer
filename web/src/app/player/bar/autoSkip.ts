// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// When the player skips without a press, for a profile that asked for it (Settings, Skipping): the old player's rules,
// as a plain function, so node --test can load this file. SkipNote.tsx does it and says so.

import type { AutoSkip, PlaybackSegment } from '../../api/client.generated'

export type SkipKind = 'intro' | 'recap' | 'credits' | 'commercial' | 'preview' | 'custom'

// The profile's switch for each kind of part.
const SWITCH: Record<SkipKind, keyof AutoSkip> = { intro: 'intros', recap: 'recaps', credits: 'credits', commercial: 'adverts', preview: 'previews', custom: 'others' }
// Which part wins when two overlap, as the skip button's.
const ORDER: string[] = ['recap', 'intro', 'commercial', 'custom', 'preview', 'credits']

/** What is remembered between looks at the clock: where the picture was, a jump into a part not yet understood, and the parts not to be skipped (again). */
export type SkipState = { last: number | null; pending: { key: string; back: boolean } | null; spent: string[] }
export const skipStart = (): SkipState => ({ last: null, pending: null, spent: [] })

/** next: instead of a jump, go on to the next episode. */
export type SkipAct = { kind: SkipKind; key: string; from: number; to: number; next: boolean; name?: string }

/** party: "follow" is someone in a watch party who may not steer it, "control" someone who may. */
export type SkipWhere = { duration: number; hasNext: boolean; party: 'none' | 'control' | 'follow'; maxStep?: number }

/**
 * Called with each new position while the picture is really playing.
 *  - A part is skipped when playing runs into it, or starts inside it, and only if the profile asked for that kind (or
 *    the video's file says to, and the profile goes by that).
 *  - Each part is skipped once: after an Undo it plays.
 *  - Seeking back into a part means someone wants to see it. A jump forward into one is skipped once playing carries on.
 *  - In a watch party only someone who may steer skips, and going on to the next episode is left to the room.
 *  - Credits go on to the next episode when there is one; without one they are skipped only if something comes after.
 */
export function skipStep(state: SkipState, segments: PlaybackSegment[], prefs: AutoSkip, now: number, where: SkipWhere): { state: SkipState; act: SkipAct | null } {
  const last = state.last
  const step = now - (last ?? now)
  const natural = last == null || (step >= 0 && step <= (where.maxStep ?? 3))
  const stay = (pending: SkipState['pending'] = null, spent = state.spent) => ({ state: { last: now, pending, spent }, act: null })
  if (where.party === 'follow') return stay()
  const part = segments
    .filter((s) => s.action !== 'mark' && ORDER.includes(s.kind) && (prefs[SWITCH[s.kind as SkipKind]] || (s.action === 'auto' && prefs.asFileSays))
      && s.endMs > s.startMs && now >= s.startMs / 1000 && now < s.endMs / 1000 - 1)
    .sort((a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind))[0]
  if (!part) return stay()
  const kind = part.kind as SkipKind
  const key = `${kind}:${part.startMs}:${part.endMs}`
  if (state.spent.includes(key)) return stay()
  if (!natural) return stay({ key, back: step < 0 })
  // The same position again confirms nothing.
  if (state.pending?.key === key && step === 0 && last != null) return stay(state.pending)
  if (state.pending?.key === key && state.pending.back) return stay(null, [...state.spent, key])
  // A scene after the credits is where skipping them lands.
  const after = kind === 'credits' ? segments.find((p) => p.kind === 'postcredits' && p.startMs > part.startMs && p.startMs <= part.endMs + 5000) : undefined
  const to = (after ? Math.min(after.startMs, part.endMs) : part.endMs) / 1000
  let next = false
  if (kind === 'credits' && !after) {
    if (where.hasNext) {
      if (where.party !== 'none') return stay()
      next = true
    } else if (!(where.duration > 0 && to < where.duration - 5)) return stay()
  }
  const act: SkipAct = { kind, key, from: now, to, next, ...(kind === 'custom' && part.label?.trim() ? { name: part.label.trim() } : {}) }
  return { state: { last: next ? now : to, pending: null, spent: [...state.spent, key] }, act }
}
