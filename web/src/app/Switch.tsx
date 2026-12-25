// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { LanguageGlobe } from './language/corner'
import { useEffect, useRef, useState, type FormEvent } from 'react'
import { useNavigate } from 'react-router-dom'
import { t } from '../i18n'
import { Button } from '../ui/Button'
import { Field, Input } from '../ui/Field'
import { LIMITS, listProfiles, switchProfile, type Profile } from './api/client.generated'
import { Choose, type Send } from './Choose'
import { deviceName } from './device'
import { useMe, useSession } from './session'
import { useTitle } from './ui/a11y'
import { LoadFailed, Spinner } from './ui/parts'
import { why } from './words'

/** Switch this device to another account, and out of this one. */
export default function Switch() {
  const { http, keep } = useSession()
  const me = useMe()
  const go = useNavigate()
  const [profiles, setProfiles] = useState<Profile[] | null>()
  const [failed, setFailed] = useState<unknown>()
  // Where the server shows no profiles: the name typed, and then the account it names.
  const [name, setName] = useState('')
  const [named, setNamed] = useState<Profile | null>(null)
  const [nameProblem, setNameProblem] = useState('')
  const form = useRef<HTMLFormElement>(null)
  useTitle(t('Switch account'))
  const load = () => {
    setFailed(undefined)
    listProfiles(http).then((p) => setProfiles(p.shown && p.profiles.length ? p.profiles : null)).catch(setFailed)
  }
  useEffect(load, [http])

  const send: Send = (n, { password, pin, code }) =>
    switchProfile(http, { name: n, password, parentsPin: pin, code, device: deviceName(navigator.userAgent, LIMITS.ProfileSwitch.device.maxLength) })
  const done = async (s: Parameters<typeof keep>[0]) => { await keep(s); go('/') }

  if (failed) return <LoadFailed what={t('The accounts')} why={why(failed)} retry={load} />
  if (profiles === undefined) return <Spinner />
  if (profiles) {
    return (
      <div className="app-switch who-card">
        <div className="app-switch-lang"><LanguageGlobe inline /></div>
        <Choose title={t('Switch account')} profiles={profiles} current={me.id} send={send} done={done} />
      </div>
    )
  }
  if (named) {
    return (
      <div className="app-switch">
        <div className="app-switch-lang"><LanguageGlobe inline /></div>
        <Choose title={t('Switch account')} profiles={[]} start={named} send={send} done={done} cancel={() => setNamed(null)} />
      </div>
    )
  }
  const next = (e: FormEvent) => {
    e.preventDefault()
    if (!name.trim()) { setNameProblem(t('Type a name to sign in with.')); form.current?.querySelector('input')?.focus(); return }
    setNamed({ id: '', name: name.trim(), role: 'adult', needsPassword: true })
  }
  return (
    <div className="app-switch">
        <div className="app-switch-lang"><LanguageGlobe inline /></div>
      <h1>{t('Switch account')}</h1>
      <form ref={form} className="sa-form" noValidate onSubmit={next}>
        <Field label={t('Name to sign in with')} required error={nameProblem}>
          <Input value={name} onChange={(e) => setName(e.target.value)} maxLength={LIMITS.ProfileSwitch.name.maxLength} autoComplete="username" autoCapitalize="off" spellCheck={false} />
        </Field>
        <Button type="submit" variant="primary">{t('Next')}</Button>
      </form>
    </div>
  )
}
