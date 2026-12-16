// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useUserPref } from './userPrefs'

// Whether the short legal notices (components/LegalNote) are spelled out, or folded to one small "Legal notice"
// button that opens them again: a person's own choice, spelled out by default, kept in /me/ui ("legalNotes") so it
// follows them to every app and device. Changed from the notice itself (Hide, or the folded button) and in
// Settings, Appearance. Folded, the full notices stay a press away, and in Settings, Legal.
export const LEGAL_NOTES_PREF = 'legalNotes'

export function useLegalNotesShown(): [boolean, (on: boolean) => Promise<void>] {
  const [shown, set] = useUserPref<boolean>(LEGAL_NOTES_PREF, true)
  return [shown, (on) => set(on ? null : false)] // spelled out is the default, so it's kept as no choice at all
}
