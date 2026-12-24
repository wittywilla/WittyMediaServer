// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the player does at the parts of a title its .wittyinfo marks, by the profile's content filters, as a plain
// function, so node --test can load this file. ContentFilterNote.tsx does it and says so.

import type { ContentFilters, PlaybackFilter } from '../../api/client.generated'

export type ContentKind = keyof ContentFilters

/** Seconds a mute or a skip starts early: the clock is only looked at a few times a second. */
const EARLY = 0.3
/** Seconds a warning shows before its part starts. */
const WARN_AHEAD = 5

/** now and duration are the title's, in seconds. maySteer is false for someone in a watch party who may not steer it. */
export type ContentWhere = { now: number; duration: number; maySteer: boolean }

/** skipTo: go there. mute: the sound is off here. warn: the kinds to warn about, and whether their part has started. */
export type ContentStep = { skipTo: number | null; mute: boolean; warn: { kinds: ContentKind[]; inside: boolean } | null }

type Span = { from: number; to: number }

// Stretches that overlap or touch are one.
const merged = (spans: Span[]): Span[] => {
  const out: Span[] = []
  for (const s of [...spans].sort((a, b) => a.from - b.from)) {
    const last = out[out.length - 1]
    if (last && s.from <= last.to + EARLY) last.to = Math.max(last.to, s.to)
    else out.push({ ...s })
  }
  return out
}

/**
 * A mark counts when its kind is not off and it is at least as strong as the profile asks; one that says no strength (0)
 * always counts. A kind this player doesn't know goes by "other". What the file suggests is not looked at: the choice is
 * the person's.
 */
export function contentStep(filters: PlaybackFilter[], chosen: ContentFilters, where: ContentWhere): ContentStep {
  const { now, duration, maySteer } = where
  const skips: Span[] = []
  const mutes: Span[] = []
  const warns = new Set<ContentKind>()
  let inside = false
  for (const f of filters) {
    const kind = (Object.hasOwn(chosen, f.category) ? f.category : 'other') as ContentKind
    const choice = chosen[kind]
    if (!choice || choice.action === 'off' || f.endMs <= f.startMs || (f.severity > 0 && f.severity < choice.from)) continue
    const span = { from: f.startMs / 1000, to: f.endMs / 1000 }
    if (choice.action === 'skip' && maySteer) skips.push(span)
    else if (choice.action === 'mute' || choice.action === 'skip') mutes.push(span)
    else if (choice.action === 'warn' && now >= span.from - WARN_AHEAD && now < span.to) {
      warns.add(kind)
      inside ||= now >= span.from
    }
  }
  // The last quarter second is left: a jump lands there.
  const skip = merged(skips).find((s) => now >= s.from - EARLY && now < s.to - 0.25)
  return {
    skipTo: !skip ? null : duration > 0 && skip.to >= duration - 1 ? duration : skip.to,
    mute: merged(mutes).some((s) => now >= s.from - EARLY && now < s.to),
    warn: warns.size ? { kinds: [...warns], inside } : null,
  }
}
