// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useRef, useState, type FormEvent, type ReactNode } from 'react'
import { t } from '../i18n'
import { Button } from '../ui/Button'
import { Field, Input } from '../ui/Field'
import { LIMITS, type Profile, type SignedIn } from './api/client.generated'
import { Failed } from './api/http'
import { CodeField, codeAsked, codeProblem } from './code'
import { focusInvalid } from './forms'
import { useLockout } from './people/Lockout'
import { ProfileGrid, ProfilePicture, ProfileViewSwitch, shownName, useProfileView } from './profiles'
import { useHeadingFocus } from './ui/a11y'
import { why } from './words'

/** Signs in to an account: its name, its password when it has one, the parents' PIN when leaving needs it, and a
 * two-step sign-in code when the account has that. */
export type Send = (name: string, proof: { password?: string; pin?: string; code?: string }) => Promise<SignedIn>

type Problems = { password?: string; pin?: string; code?: string }

/** Scrolls a row of tiles that is wider than its box, sideways only, so this one is in its middle (or at an end). */
function centreInRow(tile: HTMLElement) {
  const row = tile.closest<HTMLElement>('.who-grid')
  if (!row || row.scrollWidth <= row.clientWidth) return
  const a = tile.getBoundingClientRect(), b = row.getBoundingClientRect()
  row.scrollLeft += (a.left + a.right - b.left - b.right) / 2
}

/**
 * "Who's watching?": a tile for each profile. A tap signs in to one with no password; one with a password asks for it.
 * Leaving a child's account kept on its device asks for the parents' PIN too.
 */
export function Choose({ title, profiles, send, done, current, links, foot, start, cancel }: {
  title: string
  profiles: Profile[]
  send: Send
  done: (s: SignedIn) => Promise<void>
  current?: string
  links?: ReactNode
  /** Links shown under the tiles and under the password form alike. */
  foot?: ReactNode
  /** Starts with this one chosen. */
  start?: Profile
  /** Where "Someone else" goes, in place of the tiles. */
  cancel?: () => void
}) {
  const [chosen, setChosen] = useState<Profile | null>(start ?? null)
  const [password, setPassword] = useState('')
  const [pin, setPin] = useState('')
  const [askPin, setAskPin] = useState(false)
  const [code, setCode] = useState('')
  const [askCode, setAskCode] = useState(false)
  const [problems, setProblems] = useState<Problems>({})
  const [failure, setFailure] = useState('')
  const [busy, setBusy] = useState(false)
  const form = useRef<HTMLFormElement>(null)
  const [view, setView] = useProfileView()
  const lock = useLockout()
  useHeadingFocus(askCode ? 'code' : chosen ? 'chosen' : 'grid')

  const go = async (p: Profile, typed?: string, typedPin?: string, typedCode?: string) => {
    if (busy) return
    setBusy(true)
    setFailure('')
    try {
      const signedIn = await send(p.name, { password: typed || undefined, pin: typedPin || undefined, code: typedCode || undefined })
      setPassword('')
      setPin('')
      setCode('')
      await done(signedIn)
    } catch (e) {
      setBusy(false)
      const code = e instanceof Failed ? e.code : ''
      if (code === 'parents_pin' || code === 'wrong_pin') {
        setChosen(p)
        setAskPin(true)
        setAskCode(false)
        setProblems({ pin: code === 'wrong_pin' ? why(e) : t('Ask a parent to type the PIN.') })
      } else if (codeAsked(e)) {
        setChosen(p)
        setAskCode(true)
        // The first time, it is only asked for: nothing was typed yet.
        setProblems(typedCode ? { code: codeProblem(e) } : {})
      } else if (code === 'wrong_password' && p.needsPassword) {
        setChosen(p)
        setAskCode(false)
        setCode('')
        setProblems({ password: t('That password isn’t right. Try again.') })
      } else {
        if (!lock.refused(e)) setFailure(why(e) || t('Sign-in failed'))
        return
      }
      setTimeout(() => focusInvalid(form.current))
    }
  }

  const pick = (p: Profile) => {
    setProblems({})
    setFailure('')
    lock.clear()
    setAskPin(false)
    setAskCode(false)
    if (p.needsPassword) setChosen(p)
    else go(p)
  }

  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (!chosen || lock.locked) return
    const found: Problems = {}
    if (!askCode && chosen.needsPassword && !password) found.password = t('Type your password.')
    if (!askCode && askPin && (pin || !chosen.needsPassword) && !/^[0-9]{4,12}$/.test(pin)) found.pin = t('The PIN is four to twelve digits.')
    if (askCode && !code.trim()) found.code = t('Type the code from your authenticator app.')
    setProblems(found)
    if (found.password || found.pin || found.code) { focusInvalid(form.current); return }
    go(chosen, password, askPin ? pin : undefined, askCode ? code : undefined)
  }

  if (!chosen) {
    return (
      <>
        <h1>{title}</h1>
        <ProfileViewSwitch value={view} onChange={setView} />
        {/* One group to a remote; on a TV its row scrolls, and the focused account stays in the middle of it. */}
        <div data-nav-group onFocus={(e) => centreInRow(e.target)}>
          <ProfileGrid profiles={profiles} pick={pick} current={current} view={view} />
        </div>
        {failure && <div className="error" role="alert">{failure}</div>}
        {lock.note}
        {(links || foot) && <div className="sa-links">{links}{foot}</div>}
      </>
    )
  }
  // From the code step, Back returns to the password step rather than to the tiles.
  const codeBack = () => { setAskCode(false); setCode(''); setProblems({}); setFailure(''); lock.clear() }
  const back = () => { if (askCode && (chosen.needsPassword || askPin)) { codeBack(); return } lock.clear(); setFailure(''); if (cancel) { cancel(); return } setChosen(null); setAskPin(false); setAskCode(false); setProblems({}); setPassword(''); setPin(''); setCode('') }
  return (
    <>
      <div className="auth-profile">
        <ProfilePicture who={chosen} big />
        <h1>{shownName(chosen)}</h1>
      </div>
      <form ref={form} className="sa-form" noValidate onSubmit={submit}>
        {/* For a password manager, which fills in the name it belongs to. */}
        <input type="text" hidden readOnly autoComplete="username" value={chosen.name} />
        {!askCode && chosen.needsPassword && (
          <Field label={t('Password')} required error={problems.password}>
            <Input type="password" value={password} onChange={(e) => setPassword(e.target.value)} maxLength={LIMITS.ProfileSwitch.password.maxLength} autoComplete="current-password" autoFocus />
          </Field>
        )}
        {!askCode && askPin && (
          <Field label={t('Parents’ PIN')} required={!chosen.needsPassword} error={problems.pin} hint={chosen.needsPassword ? t('Or this account’s password is enough.') : undefined}>
            <Input type="password" inputMode="numeric" value={pin} onChange={(e) => setPin(e.target.value.replace(/\D/g, ''))} maxLength={LIMITS.ProfileSwitch.parentsPin.maxLength} autoComplete="off" autoFocus={!chosen.needsPassword} />
          </Field>
        )}
        {askCode && <CodeField value={code} onChange={setCode} error={problems.code} autoFocus />}
        {failure && <div className="error" role="alert">{failure}</div>}
        {lock.note}
        <Button type="submit" variant="primary" size="big" busy={busy} disabled={lock.locked}>{busy ? t('Signing in…') : t('Sign in')}</Button>
      </form>
      <div className="sa-links">
        <button type="button" className="sa-text-btn" onClick={back}>{askCode && (chosen.needsPassword || askPin) ? t('Back') : t('Someone else')}</button>
        {foot}
      </div>
    </>
  )
}
