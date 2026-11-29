// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The position the system is told must be a real place inside the length, or it refuses the lot.
export function positionState(position: number, duration: number, rate: number): { duration: number; playbackRate: number; position: number } | null {
  if (!Number.isFinite(duration) || duration <= 0 || !Number.isFinite(position)) return null
  return { duration, playbackRate: Number.isFinite(rate) && rate > 0 ? rate : 1, position: Math.min(duration, Math.max(0, position)) }
}
