// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The card set of the look in force (look.shape.cardSet), which the theme engine writes on <html> as data-card-set once
// the look is read: so it is watched, never read once when a file loads.

import { useSyncExternalStore } from 'react'

const read = () => document.documentElement.dataset.cardSet || 'poster'
function watch(changed: () => void) {
  const seen = new MutationObserver(changed)
  seen.observe(document.documentElement, { attributes: true, attributeFilter: ['data-card-set'] })
  return () => seen.disconnect()
}

/** The look's card set: poster, landscape, tile, plate, list, row, carousel, block. */
export const useCardSet = () => useSyncExternalStore(watch, read, () => 'poster')

/** Card sets whose cards lie on their side, as the server's own grid draws them in those looks (Stage's landscape,
 *  Big picture's tiles, Classic Cable's listings, Retro's blocks): a shelf shows the title's wide picture in them. */
const WIDE = ['landscape', 'tile', 'list', 'block']
export const wideCards = (set: string) => WIDE.includes(set)
