// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The parts of the catalogue (GET /sdui/catalog) that are data for the player: WittyRemote's keys, groups, pages and
// which keys each kind of disc dims, and the music player's controls. Read once per sign-in.
import { api } from '../api'
import { setCommandSpecs, type CommandSpec } from './oldCommands'
import { setRemoteCatalogue, type RemoteCatalogue } from '../player/remoteKeys'

export type MusicCatalogue = {
  miniPlayer: string[]
  // The visualizer's effects and controls are WittyVisualizer's own (its settings page), not the catalogue's.
  visualizer: { defaultOn: boolean }
  karaoke: { controls: { id: string; type: string; min?: number; max?: number; default?: number | boolean; note?: string; unit?: string }[] }
}

let music: MusicCatalogue | null = null
const listeners = new Set<() => void>()
export const musicCatalogue = () => music
export const subscribeCatalogue = (l: () => void) => { listeners.add(l); return () => { listeners.delete(l) } }

export async function loadCatalogue() {
  try {
    const c = await api.get<{ remote?: RemoteCatalogue; music?: MusicCatalogue; commands?: CommandSpec[] }>('/sdui/catalog')
    if (c.remote) setRemoteCatalogue(c.remote)
    if (c.commands) setCommandSpecs(c.commands)
    music = c.music || null
    listeners.forEach((l) => l())
  } catch { /* the keys then follow the player's own state alone */ }
}
