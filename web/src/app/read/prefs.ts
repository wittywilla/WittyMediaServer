// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// How this person likes to read, kept on the server under the reading module (its storage), so every device has it.

import { useCallback, useEffect, useRef, useState } from 'react'
import { getModuleStorage, putModuleStorage } from '../api/client.generated'
import { useSession } from '../session'

export type ReadPrefs = {
  size: number
  line: number
  margin: number
  theme: 'app' | 'sepia' | 'night'
  flow: 'paged' | 'scroll'
  comic: 'single' | 'double' | 'strip'
  fit: 'width' | 'height'
  /** Books this person turned the other way round: item id to right-to-left. */
  rtl: Record<string, boolean>
}

const DEFAULTS: ReadPrefs = { size: 110, line: 1.6, margin: 6, theme: 'app', flow: 'paged', comic: 'single', fit: 'height', rtl: {} }
const KEY = 'web-reader'

export function usePrefs(module: string): [ReadPrefs, (change: Partial<ReadPrefs>) => void] {
  const { http } = useSession()
  const [prefs, setPrefs] = useState(DEFAULTS)
  const latest = useRef(prefs)
  const timer = useRef(0)
  const changed = useRef(false)
  useEffect(() => {
    let on = true
    // Nothing kept yet, or unreadable: the defaults stand.
    getModuleStorage(http, module, KEY).then((v) => {
      if (!on || changed.current) return
      latest.current = { ...DEFAULTS, ...(JSON.parse(v.json) as Partial<ReadPrefs>) }
      setPrefs(latest.current)
    }).catch(() => {})
    return () => { on = false }
  }, [http, module])
  const keep = useCallback(() => {
    window.clearTimeout(timer.current)
    timer.current = 0
    void putModuleStorage(http, module, KEY, { json: JSON.stringify(latest.current) }).catch(() => { /* kept for this visit; the next change tries again */ })
  }, [http, module])
  useEffect(() => () => { if (timer.current) keep() }, [keep])
  const change = useCallback((c: Partial<ReadPrefs>) => {
    changed.current = true
    latest.current = { ...latest.current, ...c }
    setPrefs(latest.current)
    window.clearTimeout(timer.current)
    timer.current = window.setTimeout(keep, 800)
  }, [keep])
  return [prefs, change]
}
