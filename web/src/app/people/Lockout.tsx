// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useCallback, useState } from 'react'
import { date, t } from '../../i18n'
import { Failed } from '../api/http'
import { clock } from './time'
import { useCountdown } from './useCountdown'

/** Being told to wait after too many tries: until when, said once, with a clock that counts down to it. */
export function useLockout() {
  const [until, setUntil] = useState(0)
  const left = useCountdown(until)
  const refused = useCallback((e: unknown) => {
    if (!(e instanceof Failed) || e.status !== 429) return false
    // The seconds to wait, which this device's clock can't get wrong; else the moment the server names.
    const at = e.wait ? Date.now() + e.wait * 1000 : Date.parse(e.retryAt ?? '')
    if (!Number.isFinite(at)) return false
    setUntil(at)
    return true
  }, [])
  const clear = useCallback(() => setUntil(0), [])
  const note = left > 0 && (
    <div className="error">
      <span role="alert">{t('Too many tries. You can try again at {time}.', { time: date(new Date(until).toISOString(), { timeStyle: 'medium' }) })}</span>
      {' '}<span aria-hidden="true">{clock(left)}</span>
    </div>
  )
  return { locked: left > 0, note, refused, clear }
}
