// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the player host knows, as a pure reducer: which player it holds, and whether that player is docked. The host
// (PlayerHost.tsx) feeds it the route the viewer is on; nothing here knows what a player is.

/** The player the host holds. `kind` says what sort it is (a disc, a film, music); `id` tells one from another. */
export type Held = {
  kind: string
  id: string
  /** The path of the player's own page, where it is full screen. */
  route: string
  /** Where Expand goes: the route, with whatever the address needs. */
  to: string
}

export type HostState = {
  held: Held | null
  /** The path the viewer is on now. */
  path: string
  /** Held, and shown as the small bar because the viewer is elsewhere. */
  docked: boolean
}

export type HostAction =
  | { type: 'register'; held: Held; path: string }
  /** `drop`: the key of a player that gave its title over to the page now open. It goes, unless the page's own took its place. */
  | { type: 'route'; path: string; drop?: string }
  | { type: 'expand' }
  | { type: 'close' }

export const idle = (path = ''): HostState => ({ held: null, path, docked: false })

const dockedAt = (held: Held | null, path: string) => !!held && path !== held.route

const same = (a: Held, b: Held) => a.kind === b.kind && a.id === b.id && a.route === b.route && a.to === b.to

/** The same player is never replaced by itself: asking again with what it already is leaves the state as it was. */
export function hostReducer(state: HostState, action: HostAction): HostState {
  switch (action.type) {
    case 'register': {
      const { held, path } = action
      // A different player takes over (the old one is dropped by whoever renders the new key); the same one only updates.
      if (state.held && same(state.held, held) && state.path === path && state.docked === dockedAt(held, path)) return state
      return { held, path, docked: dockedAt(held, path) }
    }
    case 'route': {
      if (action.drop && state.held && heldKey(state.held) === action.drop) return { held: null, path: action.path, docked: false }
      const docked = dockedAt(state.held, action.path)
      return state.path === action.path && state.docked === docked ? state : { ...state, path: action.path, docked }
    }
    case 'expand':
      return !state.held || !state.docked ? state : { ...state, path: state.held.route, docked: false }
    case 'close':
      return state.held ? { ...state, held: null, docked: false } : state
  }
}

/** The key the player is mounted under: a new one is a new player, the same one is the same element. */
export const heldKey = (h: Held) => `${h.kind}:${h.id}`
