// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState } from 'react'
import { api } from '../../api'

// How the owner set WittyTV to draw channels, for every viewer (GET /tv/display): logos in
// one colour (white on dark, dark on light: the default) or in their own colours on a plate,
// and whether the channel's name goes under its logo. It's WittyTV's own setting, so it lives
// with WittyTV; asked once, and again after the owner changes it (tvDisplayChanged).

export type LogoStyle = 'white' | 'colour'
export type TvDisplay = { logoStyle: LogoStyle; logoName: boolean }
export const DEFAULT_TV_DISPLAY: TvDisplay = { logoStyle: 'white', logoName: false }

const EVENT = 'wms-tv-display'
let asked: Promise<TvDisplay> | null = null

function ask(): Promise<TvDisplay> {
  if (!asked) {
    asked = api.get<Partial<TvDisplay>>('/tv/display')
      .then((d) => ({ logoStyle: d.logoStyle === 'colour' ? 'colour' : 'white', logoName: !!d.logoName }) as TvDisplay)
      .catch(() => { asked = null; return DEFAULT_TV_DISPLAY })
  }
  return asked
}

// After the owner changes how channels are drawn, every screen asks again.
export function tvDisplayChanged() {
  asked = null
  window.dispatchEvent(new Event(EVENT))
}

export function useTvDisplay(): TvDisplay {
  const [d, setD] = useState<TvDisplay>(DEFAULT_TV_DISPLAY)
  useEffect(() => {
    let on = true
    const get = () => { void ask().then((v) => { if (on) setD(v) }) }
    get()
    window.addEventListener(EVENT, get)
    return () => { on = false; window.removeEventListener(EVENT, get) }
  }, [])
  return d
}
