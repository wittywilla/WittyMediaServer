// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useRef } from 'react'
import { openBackEntry } from '../ui/backEntry'
import { backLayers } from './backLayers'

let shared: ReturnType<typeof backLayers> | null = null

// useBackLayer: for something that is open over the player's picture while `open` is true (a menu, a sheet, a panel).
// Back closes it before it leaves the player (backLayers.ts).
export function useBackLayer(open: boolean, close: () => void) {
  const closeRef = useRef(close)
  closeRef.current = close
  useEffect(() => {
    if (!open) return
    shared ||= backLayers((gone) => openBackEntry(window.history, window, 'playerOver', gone))
    return shared.add(() => closeRef.current())
  }, [open])
}
