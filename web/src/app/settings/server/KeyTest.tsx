// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState } from 'react'
import { t } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { testMetadataKey } from '../../api/client.generated'
import { useSession } from '../../session'
import { why } from '../../words'

/** Asks the service whether a key that was just typed works. A saved key is never here, so only a new one is tried. */
export function KeyTest({ provider, apiKey, pin }: { provider: 'tmdb' | 'tvdb'; apiKey: unknown; pin?: unknown }) {
  const { http } = useSession()
  const [result, setResult] = useState<{ ok: boolean; text: string } | null>(null)
  const [busy, setBusy] = useState(false)
  useEffect(() => setResult(null), [apiKey, pin])
  const key = typeof apiKey === 'string' ? apiKey.trim() : ''
  if (!key) return null
  const test = async () => {
    setBusy(true)
    try {
      const r = await testMetadataKey(http, { provider, key, pin: typeof pin === 'string' && pin ? pin.trim() : undefined })
      setResult({ ok: r.ok, text: r.ok ? t('Key accepted') : r.error || t('The key wasn’t accepted.') })
    } catch (e) {
      setResult({ ok: false, text: why(e) })
    } finally {
      setBusy(false)
    }
  }
  return (
    <div className="sf-extra">
      <Button size="sm" busy={busy} onClick={() => void test()}>{t('Test the key')}</Button>
      <span className={'set-note ' + (result?.ok ? 'ok' : 'bad')} role="status">{result?.text ?? ''}</span>
    </div>
  )
}
