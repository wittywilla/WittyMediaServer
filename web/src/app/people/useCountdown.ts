// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState } from 'react'
import { secondsUntil } from './time'

/** The seconds left until a moment (milliseconds; 0 for none), drawn again each second while there are any. */
export function useCountdown(until: number): number {
  const [, tick] = useState(0)
  const left = secondsUntil(until, Date.now())
  useEffect(() => {
    if (!left) return
    const timer = window.setTimeout(() => tick((n) => n + 1), 1000 - ((Date.now() - until) % 1000 + 1000) % 1000 + 20)
    return () => window.clearTimeout(timer)
  })
  return left
}
