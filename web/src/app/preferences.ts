// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What a person chose about watching and playing (/me/preferences), as the shared parts of the app read it
// (ui/userPrefs.ts): there each choice has a name of its own and a value the player's rules understand.
// Only words are turned here, both ways, so node --test can load this file.

import type { AutoSkip, AutoSkipChange, Preferences, PreferencesChange } from './api/client.generated'

type Choices = Record<string, unknown>

const SKIPS: [keyof AutoSkip, string][] = [
  ['intros', 'intro'], ['recaps', 'recap'], ['credits', 'credits'], ['adverts', 'adverts'], ['previews', 'preview'],
  ['others', 'custom'], ['asFileSays', 'fileAuto'],
]
/** The server's answer, as the shared parts read it. */
export function toChoices(p: Preferences): Choices {
  return {
    autoSkip: Object.fromEntries(SKIPS.map(([theirs, ours]) => [ours, p.autoSkip[theirs]])),
    gameTitles: p.gameTitles,
    canvases: p.canvases,
    posterTilt: p.posterTilt,
    keyLegend: p.keyLegend,
    legalNotes: p.legalNotes,
    activityHidden: !p.activityButton,
    spoilers: p.spoilers,
    together: p.together,
    updateLater: p.updateLater,
  }
}

const object = (v: unknown): Choices => (v && typeof v === 'object' ? v as Choices : {})

/**
 * One choice made in a shared part, as the server takes it. null puts it back to how it starts. undefined: the server
 * keeps no such choice, so it stays on this device.
 */
export function toChange(name: string, value: unknown): PreferencesChange | undefined {
  switch (name) {
    case 'autoSkip': {
      const v = object(value)
      const autoSkip: AutoSkipChange = {}
      for (const [theirs, ours] of SKIPS) autoSkip[theirs] = ours === 'fileAuto' ? v[ours] !== false : v[ours] === true
      return { autoSkip }
    }
    case 'gameTitles': return { gameTitles: value === 'native' || value === 'english' || value === 'both' ? value : 'romanized' }
    case 'canvases': case 'posterTilt': case 'keyLegend': case 'legalNotes': return { [name]: value !== false }
    case 'spoilers': return { spoilers: value === 'hidden' || value === 'namesToo' ? value : 'shown' }
    case 'together': return { together: value === true }
    case 'activityHidden': return { activityButton: value !== true }
    case 'updateLater': return { updateLater: typeof value === 'string' ? value : '' }
    default: return undefined
  }
}
