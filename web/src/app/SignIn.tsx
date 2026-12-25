// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { lazy, Suspense, useEffect, useId, useRef, useState, type FormEvent } from 'react'
import { Link } from 'react-router-dom'
import { t } from '../i18n'
import { IconDown } from '../icons'
import { Button } from '../ui/Button'
import { Field, Input } from '../ui/Field'
import { Choose } from './Choose'
import { CodeField, codeAsked, codeProblem } from './code'
import { createSession, LIMITS, listProfiles, type Profile } from './api/client.generated'
import { Failed } from './api/http'
import { deviceName } from './device'
import { useLockout } from './people/Lockout'
import { focusInvalid } from './forms'
import { useSession } from './session'
import { useHeadingFocus, useTitle } from './ui/a11y'
import { Spinner, StandaloneCard } from './ui/parts'
import { why } from './words'
import './SignIn.css'

const Pairing = lazy(() => import('./Pairing'))
const TypeCode = lazy(() => import('./TypeCode'))

type Problems = { name?: string; password?: string; code?: string }

/** The ways in that are seldom used, behind one press. With a phone comes first: nothing has to be typed. */
function OtherWays({ phone, code }: { phone: () => void; code: () => void }) {
  const [open, setOpen] = useState(false)
  const id = useId()
  return (
    <div className="sa-other">
      <button type="button" className="sa-text-btn" aria-expanded={open} aria-controls={open ? id : undefined} onClick={() => setOpen((o) => !o)}>{t('Other ways to sign in')}<IconDown aria-hidden="true" /></button>
      {open && (
        <ul id={id} className="sa-ways" role="list">
          <li><button type="button" className="btn" onClick={phone}>{t('Sign in with your phone')}</button></li>
          <li><button type="button" className="btn" onClick={code}>{t('Type a code')}</button></li>
          <li><Link to="/away" className="btn">{t('Connect a device')}</Link></li>
        </ul>
      )}
    </div>
  )
}

/**
 * Sign in. At home this is "Who's watching?", a tile for each profile, unless the server's settings ask for names. Or
 * with a name and a password, with a phone that is already signed in, or with a code someone made for this device.
 */
export default function SignIn() {
  const { http, server, keep } = useSession()
  // undefined while asking; null when the server shows no profiles here.
  const [profiles, setProfiles] = useState<Profile[] | null>()
  const [other, setOther] = useState(false)
  useEffect(() => {
    listProfiles(http).then((p) => setProfiles(p.shown && p.profiles.length ? p.profiles : null)).catch(() => setProfiles(null))
  }, [http])
  const [phone, setPhone] = useState(false)
  const [typing, setTyping] = useState(false)
  const [name, setName] = useState('')
  const [password, setPassword] = useState('')
  const [code, setCode] = useState('')
  const [askCode, setAskCode] = useState(false)
  const [problems, setProblems] = useState<Problems>({})
  const [failure, setFailure] = useState('')
  const [busy, setBusy] = useState(false)
  const form = useRef<HTMLFormElement>(null)
  const lock = useLockout()
  const picking = !!profiles && !other
  useTitle(picking ? t('Who’s watching?') : t('Sign in'))
  useHeadingFocus(phone ? 'phone' : typing ? 'typing' : picking ? 'pick' : askCode ? 'code' : 'form')
  const device = () => deviceName(navigator.userAgent, LIMITS.Credentials.device.maxLength)

  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (busy || lock.locked) return
    setFailure('')
    const found: Problems = {}
    if (!name.trim()) found.name = t('Type a name to sign in with.')
    if (!password) found.password = t('Type your password.')
    if (askCode && !code.trim()) found.code = t('Type the code from your authenticator app.')
    setProblems(found)
    if (found.name || found.password || found.code) { focusInvalid(form.current); return }
    setBusy(true)
    try {
      const signedIn = await createSession(http, { name: name.trim(), password, code: askCode ? code : undefined, device: device() })
      // It is not needed again, and nothing else may hold it.
      setPassword('')
      setCode('')
      await keep(signedIn)
    } catch (e) {
      // A wrong name or password is the password's to say, so a screen reader lands there and hears it.
      if (e instanceof Failed && e.code === 'wrong_password') { setAskCode(false); setCode(''); setProblems({ password: why(e) }) }
      else if (codeAsked(e)) {
        // The first time, it is only asked for: nothing was typed yet.
        setAskCode(true)
        setProblems(askCode ? { code: codeProblem(e) } : {})
      }
      else if (!lock.refused(e)) setFailure(why(e) || t('Sign-in failed'))
      focusInvalid(form.current)
      setBusy(false)
    }
  }

  if (phone) {
    return (
      <Suspense fallback={<StandaloneCard server={server}><Spinner /></StandaloneCard>}>
        <Pairing back={() => setPhone(false)} />
      </Suspense>
    )
  }
  if (typing) {
    return (
      <Suspense fallback={<StandaloneCard server={server}><Spinner /></StandaloneCard>}>
        <TypeCode back={() => setTyping(false)} />
      </Suspense>
    )
  }
  const foot = (
    <>
      <OtherWays phone={() => setPhone(true)} code={() => setTyping(true)} />
      <span className="sa-about"><Link to="/help" className="sa-text-btn">{t('Help')}</Link><Link to="/legal" className="sa-text-btn">{t('Legal')}</Link></span>
    </>
  )
  // The second step: the code from the authenticator app. Back returns to the name and password.
  if (askCode && !picking) {
    const back = () => { setAskCode(false); setCode(''); setProblems({}); setFailure(''); lock.clear() }
    return (
      <StandaloneCard server={server}>
        <h1>{t('Two-step sign-in')}</h1>
        <form ref={form} className="sa-form" noValidate onSubmit={submit}>
          <CodeField value={code} onChange={setCode} error={problems.code} autoFocus />
          {failure && <div className="error" role="alert">{failure}</div>}
          {lock.note}
          <Button type="submit" variant="primary" size="big" busy={busy} disabled={lock.locked}>{busy ? t('Signing in…') : t('Sign in')}</Button>
        </form>
        <div className="sa-links"><button type="button" className="sa-text-btn" onClick={back}>{t('Back')}</button>{foot}</div>
      </StandaloneCard>
    )
  }
  if (profiles === undefined) return <StandaloneCard server={server}><Spinner /></StandaloneCard>
  if (picking) {
    return (
      <StandaloneCard server={server} wide className="who-card">
        <Choose
          title={t('Who’s watching?')}
          profiles={profiles}
          send={(n, { password: p, code: c }) => createSession(http, { name: n, password: p, code: c, device: device() })}
          done={keep}
          links={<span className="sa-main"><Button size="big" onClick={() => setOther(true)}>{t('Sign in with another account')}</Button></span>}
          foot={foot}
        />
      </StandaloneCard>
    )
  }
  return (
    <StandaloneCard server={server}>
      <h1>{t('Sign in')}</h1>
      <form ref={form} className="sa-form" noValidate onSubmit={submit}>
        <Field label={t('Name to sign in with')} required error={problems.name}>
          <Input value={name} onChange={(e) => { setName(e.target.value); lock.clear() }} maxLength={LIMITS.Credentials.name.maxLength} autoComplete="username" autoCapitalize="off" spellCheck={false} />
        </Field>
        <Field label={t('Password')} required error={problems.password}>
          <Input type="password" value={password} onChange={(e) => setPassword(e.target.value)} maxLength={LIMITS.Credentials.password.maxLength} autoComplete="current-password" />
        </Field>
        {failure && <div className="error" role="alert">{failure}</div>}
        {lock.note}
        <Button type="submit" variant="primary" size="big" busy={busy} disabled={lock.locked}>{busy ? t('Signing in…') : t('Sign in')}</Button>
      </form>
      <div className="sa-links">
        {profiles && <button type="button" className="sa-text-btn" onClick={() => setOther(false)}>{t('Who’s watching?')}</button>}
        {foot}
      </div>
    </StandaloneCard>
  )
}
