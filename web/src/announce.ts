// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// announce: a short message for screen readers, read when they are idle ("Paused", "Colour changed"). A live region
// speaks it: the old app's Announcer (a11y.tsx), or the new app's Spoken (app/ui/a11y.tsx). Kept apart from both, so
// a part either app uses can announce without bringing the other along.
let say: (text: string) => void = () => {}

export function announce(text: string) { say(text) }

/** Makes `speak` the one that says what's announced, until the function this returns is called. */
export function speakThrough(speak: (text: string) => void): () => void {
  say = speak
  return () => { if (say === speak) say = () => {} }
}
