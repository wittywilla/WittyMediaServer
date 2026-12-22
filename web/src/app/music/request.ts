// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A title someone asked to hear, on its way to the music player: asked before the player is drawn, or while it is.
export type Asked = { item: string; atMs: number | undefined; queue?: { queue: string[]; queueIndex: number } }

let pending: Asked | null = null
const listeners = new Set<() => void>()

export function requestPlay(asked: Asked) {
  pending = asked
  for (const l of [...listeners]) l()
}
export function takeRequest(): Asked | null {
  const got = pending
  pending = null
  return got
}
export const waitingRequest = () => pending !== null
export function onRequest(listener: () => void) {
  listeners.add(listener)
  return () => { listeners.delete(listener) }
}
