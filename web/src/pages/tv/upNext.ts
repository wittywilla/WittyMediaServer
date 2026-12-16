// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// "Coming up next" (docs/CHANNELS.md): the server says when the "Up next" strip shows over the programme on now, and
// for how long; the player shows it while the picture is at one of those moments of the schedule.

export type UpNextPlan = {
  at: number[]; sec: number; logo?: string; poster?: string
  // The programme's end credits, where known; squeeze: shrink the picture into a box over them.
  credits?: { start: number; end: number }; squeeze?: boolean
}

// The moment the strip went up, if the picture at `t` (Unix seconds by the schedule) is within one of its showings.
export function upNextAt(plan: UpNextPlan | null | undefined, t: number | null): number | null {
  if (!plan || t == null || !(plan.sec > 0)) return null
  for (const a of plan.at) if (t >= a && t < a + plan.sec) return a
  return null
}

// The art the strip shows: the next programme's clear logo, else its poster, else its title in words.
export function upNextArt(plan: UpNextPlan): { kind: 'logo' | 'poster' | 'title'; src: string } {
  if (plan.logo) return { kind: 'logo', src: plan.logo }
  if (plan.poster) return { kind: 'poster', src: plan.poster }
  return { kind: 'title', src: '' }
}

// Whether the picture at `t` is in the programme's end credits and the channel squeezes them into a box. The
// squeeze ends a moment before the credits do, so the picture is back to full size for what follows.
export function squeezing(plan: UpNextPlan | null | undefined, t: number | null): boolean {
  const c = plan?.credits
  return !!plan?.squeeze && !!c && t != null && t >= c.start && t < c.end - SQUEEZE_RETURN
}
export const SQUEEZE_RETURN = 1.5
