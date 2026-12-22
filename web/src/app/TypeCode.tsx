// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useRef, useState, type FormEvent } from 'react'
import { t } from '../i18n'
import { Button } from '../ui/Button'
import { Field, Input } from '../ui/Field'
import { LIMITS, redeemInvite } from './api/client.generated'
import { Failed } from './api/http'
import { deviceName } from './device'
import { focusInvalid } from './forms'
import { useLockout } from './people/Lockout'
import { useSession } from './session'
import { useHeadingFocus, useTitle } from './ui/a11y'
import { StandaloneCard } from './ui/parts'
import { why } from './words'

// Sign in by typing a code that someone who is already signed in made for this device, under Settings, Your account, Sign
// in another device.
export default function TypeCode({ back }: { back: () => void }) {
  const { http, server, keep } = useSession()
  const [code, setCode] = useState('')
  const [problem, setProblem] = useState('')
  const [busy, setBusy] = useState(false)
  const form = useRef<HTMLFormElement>(null)
  const lock = useLockout()
  useTitle(t('Type a code'))
  useHeadingFocus('live', true)

  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (busy || lock.locked) return
    const typed = code.trim()
    if (!typed) { setProblem(t('Type the code that was made for this device.')); focusInvalid(form.current); return }
    setProblem('')
    setBusy(true)
    try {
      await keep(await redeemInvite(http, { code: typed, device: deviceName(navigator.userAgent, LIMITS.InviteCode.device.maxLength), platform: 'web' }))
    } catch (e) {
      if (!lock.refused(e)) setProblem(e instanceof Failed && e.status === 404 ? t('That code doesn’t work. Check it, or ask for a new one: each works once, for ten minutes.') : why(e))
      focusInvalid(form.current)
      setBusy(false)
    }
  }

  // Escape goes back to the form, as a Back key does.
  useEffect(() => {
    const key = (e: KeyboardEvent) => { if (e.key === 'Escape' && !e.defaultPrevented && !document.querySelector('[role=dialog]')) { e.preventDefault(); back() } }
    window.addEventListener('keydown', key)
    return () => window.removeEventListener('keydown', key)
  }, [back])

  return (
    <StandaloneCard server={server}>
      <h1>{t('Type a code')}</h1>
      <p className="sa-lead">{t('On a device that is already signed in, open Settings, then Your account, then Sign in another device, and make a code.')}</p>
      <form ref={form} className="sa-form" noValidate onSubmit={submit}>
        <Field label={t('Code')} required error={problem}>
          <Input className="mono" value={code} onChange={(e) => setCode(e.target.value)} maxLength={LIMITS.InviteCode.code.maxLength} autoComplete="off" autoCapitalize="characters" spellCheck={false} />
        </Field>
        {lock.note}
        <Button type="submit" variant="primary" size="big" busy={busy} disabled={lock.locked}>{busy ? t('Signing in…') : t('Sign in')}</Button>
      </form>
      <div className="sa-links"><button type="button" className="sa-text-btn" onClick={back}>{t('Back to the sign-in page')}</button></div>
    </StandaloneCard>
  )
}
