// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A title someone asked to hear, on its way to the music player: asked before the player is drawn, or while it is.
export type Asked = { item: string; atMs: number | undefined; queue?: { queue: string[]; queueIndex: number } }

/** What is queued, from the title it is at: a new queue someone just asked for, already on the server. */
export const QUEUED = 'queued'

let pending: Asked | typeof QUEUED | null = null
const listeners = new Set<() => void>()

export function requestPlay(asked: Asked | typeof QUEUED) {
  pending = asked
  for (const l of [...listeners]) l()
}
export function takeRequest() {
  const got = pending
  pending = null
  return got
}
export const waitingRequest = () => pending !== null
export function onRequest(listener: () => void) {
  listeners.add(listener)
  return () => { listeners.delete(listener) }
}

/** A queue was just made on the server: to Now playing, and it plays. Without this it would stand there paused. */
export function playQueued(go: (to: string) => void) {
  requestPlay(QUEUED)
  go('/play/now')
}

// The song karaoke opens on as soon as the player has it.
let singing = ''
export function playToSing(item: string, go: (to: string) => void) {
  singing = item
  playQueued(go)
}
export function takeSinging(item: string) {
  if (!item || singing !== item) return false
  singing = ''
  return true
}
