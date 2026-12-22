// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useUserPref } from './userPrefs'

// Whether the key legend (ui/KeyLegend.tsx) shows: a person's own choice, on by default, kept on the server so it
// follows them to their other devices. Turned off from the legend's own Hide button, and on and off again in the
// Keys dialog (?) and in Settings, Appearance. The keys work either way.
export const KEY_LEGEND_PREF = 'keyLegend'

export function useKeyLegendShown(): [boolean, (on: boolean) => Promise<void>] {
  const [shown, set] = useUserPref<boolean>(KEY_LEGEND_PREF, true)
  return [shown, (on) => set(on ? null : false)] // on is the default, so it's kept as no choice at all
}
