// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useRef, useState, type FormEvent } from 'react'
import { date, t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input, Select } from '../../ui/Field'
import { toast } from '../../ui/Toast'
import {
  answerPairing, changeMyPassword, deleteSession, findPairing, LIMITS, listAccounts, listSessions, setMyPicture, type PairingRequest, type Picture,
  type Session,
} from '../api/client.generated'
import { Failed } from '../api/http'
import { useChanges } from '../events'
import { focusInvalid, useReload, wrongField } from '../forms'
import { PicturePicker } from '../profiles'
import { roleName } from '../roles'
import { useMe, useSession } from '../session'
import { LoadFailed, PageHead, Row, Section, Spinner, Tick } from '../ui/parts'
import { why } from '../words'

type Problems = { current?: string; password?: string; again?: string }

// Admins and adults change their own password here. Kids and guests ask whoever looks after them.
function Password({ onChanged }: { onChanged: () => void }) {
  const { http } = useSession()
  const [current, setCurrent] = useState('')
  const [password, setPassword] = useState('')
  const [again, setAgain] = useState('')
  const [show, setShow] = useState(false)
  const [problems, setProblems] = useState<Problems>({})
  const [failure, setFailure] = useState('')
  const [busy, setBusy] = useState(false)
  const form = useRef<HTMLFormElement>(null)
  const min = LIMITS.PasswordChange.new.minLength

  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (busy) return
    setFailure('')
    const found: Problems = {}
    if (!current) found.current = t('Type your current password.')
    if (password.length < min) found.password = t('Your password needs at least {n} characters.', { n: min })
    else if (password !== again) found.again = t('The two passwords are different. Type it again.')
    setProblems(found)
    if (Object.keys(found).length) { focusInvalid(form.current); return }
    setBusy(true)
    try {
      await changeMyPassword(http, { current, new: password })
      setCurrent(''); setPassword(''); setAgain('')
      toast(t('Password changed; other devices are signed out'))
      onChanged()
    } catch (e) {
      // Here a wrong password is the current one.
      if (e instanceof Failed && e.code === 'wrong_password') setProblems({ current: t('That isn’t your current password. Try again.') })
      else if (wrongField(e) === 'new') setProblems({ password: why(e) })
      else setFailure(why(e))
      focusInvalid(form.current)
    } finally {
      setBusy(false)
    }
  }
  const type = show ? 'text' : 'password'
  return (
    <Section title={t('Change your password')} desc={t('Every other device is signed out when you do.')}>
      <form ref={form} className="ui-dialog-form app-pad" noValidate onSubmit={submit}>
        <Field label={t('Current password')} required error={problems.current}>
          <Input type={type} value={current} onChange={(e) => setCurrent(e.target.value)} maxLength={LIMITS.PasswordChange.current.maxLength} autoComplete="current-password" />
        </Field>
        <Field label={t('New password')} required error={problems.password}>
          <Input type={type} value={password} onChange={(e) => setPassword(e.target.value)} maxLength={LIMITS.PasswordChange.new.maxLength} autoComplete="new-password" />
        </Field>
        <Field label={t('Type it again')} required error={problems.again}>
          <Input type={type} value={again} onChange={(e) => setAgain(e.target.value)} maxLength={LIMITS.PasswordChange.new.maxLength} autoComplete="new-password" />
        </Field>
        <Tick checked={show} onChange={setShow} title={t('Show what I’m typing')} />
        {failure && <div className="error" role="alert">{failure}</div>}
        <div><Button type="submit" variant="primary" busy={busy}>{t('Change password')}</Button></div>
      </form>
    </Section>
  )
}

// The devices this account is signed in on, each of which can be signed out from here.
function Devices({ sessions, failed, reload }: { sessions: Session[] | undefined; failed: unknown; reload: () => void }) {
  const { http, signOut } = useSession()
  const [busy, setBusy] = useState('')
  const out = async (s: Session) => {
    setBusy(s.id)
    try {
      if (s.current) await signOut(); else { await deleteSession(http, s.id); reload(); toast(t('{device} is signed out', { device: s.device })) }
    } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy('') }
  }
  return (
    <Section title={t('Your devices')} desc={t('Where you are signed in. Sign out any you don’t use or don’t know.')}>
      {failed && !sessions ? <LoadFailed what={t('Your devices')} why={why(failed)} retry={reload} />
        : !sessions ? <Spinner />
        : sessions.map((s) => (
          <Row key={s.id} label={<>{s.device} {s.current && <span className="set-pill live">{t('This device')}</span>}</>}
            desc={t('Last used {time}. Signed in {since}.', { time: date(s.lastSeenAt, { dateStyle: 'medium', timeStyle: 'short' }), since: date(s.createdAt, { dateStyle: 'medium' }) })}>
            <Button size="sm" busy={busy === s.id} onClick={() => void out(s)} aria-label={t('Sign out {device}', { device: s.device })}>{t('Sign out')}</Button>
          </Row>
        ))}
    </Section>
  )
}

// A TV or another browser shows a code; an adult types it here to sign that device in, as themselves or as a kids' or guest
// account they look after, or to refuse it.
function Approve() {
  const { http } = useSession()
  const me = useMe()
  const accounts = useReload(() => listAccounts(http))
  useChanges(['accounts'], accounts.reload)
  const [code, setCode] = useState('')
  const [problem, setProblem] = useState('')
  const [found, setFound] = useState<PairingRequest | null>(null)
  const [as, setAs] = useState('')
  const [busy, setBusy] = useState<'' | 'find' | 'approve' | 'refuse'>('')
  const input = useRef<HTMLInputElement>(null)
  const heading = useRef<HTMLHeadingElement>(null)
  const form = useRef<HTMLDivElement>(null)
  useEffect(() => { if (found) heading.current?.focus() }, [found])
  const others = (accounts.value?.accounts ?? []).filter((a) => a.role === 'kids' || a.role === 'guest')

  const find = async (e: FormEvent) => {
    e.preventDefault()
    if (busy) return
    const typed = code.trim()
    if (!typed) { setProblem(t('Type the code the device is showing.')); focusInvalid(form.current); return }
    setProblem('')
    setBusy('find')
    try {
      setFound(await findPairing(http, { code: typed }))
      setAs('')
    } catch (e) {
      setProblem(e instanceof Failed && e.status === 404 ? t('No device is showing that code. Check it, and that it hasn’t run out.') : why(e))
      focusInvalid(form.current)
    } finally {
      setBusy('')
    }
  }
  const answer = async (approve: boolean) => {
    if (!found || busy) return
    setBusy(approve ? 'approve' : 'refuse')
    try {
      await answerPairing(http, found.id, { code: code.trim(), approve, ...(approve && as ? { accountId: as } : {}) })
      toast(approve ? t('{device} is signed in.', { device: found.device }) : t('{device} was refused.', { device: found.device }))
      setFound(null); setCode('')
      requestAnimationFrame(() => input.current?.focus())
    } catch (e) {
      toast(why(e), { tone: 'danger' })
    } finally {
      setBusy('')
    }
  }

  return (
    <Section title={t('Approve a device')} desc={t('A TV or another browser shows a code when it asks to sign in. Type it here to see which device it is.')}>
      <div ref={form} className="app-pad">
        {!found ? (
          <form className="ui-dialog-form" noValidate onSubmit={find}>
            <Field label={t('Code')} required error={problem}>
              <Input ref={input} className="mono" value={code} onChange={(e) => setCode(e.target.value)} maxLength={LIMITS.PairingCode.code.maxLength} autoComplete="off" autoCapitalize="characters" spellCheck={false} />
            </Field>
            <div><Button type="submit" busy={busy === 'find'}>{t('Find the device')}</Button></div>
          </form>
        ) : (
          <div className="ui-dialog-form">
            <h3 ref={heading} tabIndex={-1} className="app-sub">{t('Is this the device?')}</h3>
            <dl className="app-facts">
              <div><dt>{t('Device')}</dt><dd>{found.device}</dd></div>
              <div><dt>{t('Platform')}</dt><dd>{found.platform}</dd></div>
              <div><dt>{t('Address')}</dt><dd className="mono">{found.address}</dd></div>
            </dl>
            <p className="muted">{t('Only approve a device you can see, and an address you know.')}</p>
            {others.length > 0 && (
              <Field label={t('Sign it in as')}>
                <Select value={as} onChange={(e) => setAs(e.target.value)} options={[{ value: '', label: t('Me, {name}', { name: me.displayName || me.name }) }, ...others.map((a) => ({ value: a.id, label: `${a.displayName || a.name} (${roleName(a.role)})` }))]} />
              </Field>
            )}
            <div className="actions app-actions">
              <Button variant="primary" busy={busy === 'approve'} disabled={!!busy} onClick={() => void answer(true)}>{t('Approve')}</Button>
              <Button variant="danger" busy={busy === 'refuse'} disabled={!!busy} onClick={() => void answer(false)}>{t('Refuse')}</Button>
              <Button variant="ghost" disabled={!!busy} onClick={() => { setFound(null); requestAnimationFrame(() => input.current?.focus()) }}>{t('Cancel')}</Button>
            </div>
          </div>
        )}
      </div>
    </Section>
  )
}

// Anyone chooses their own picture, kids too. It's kept as soon as it's chosen.
function YourPicture() {
  const { http, refresh } = useSession()
  const me = useMe()
  const [busy, setBusy] = useState(false)
  const choose = async (picture: Picture | undefined) => {
    if (busy) return
    setBusy(true)
    try { await setMyPicture(http, { picture }); await refresh(); toast(t('Picture saved')) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  return (
    <Section title={t('Your picture')} desc={t('Shown on “Who’s watching?” and at the top of every page.')}>
      <PicturePicker own value={me.picture} onChange={(p) => void choose(p)} />
    </Section>
  )
}

export function YourAccount() {
  const { http } = useSession()
  const me = useMe()
  const sessions = useReload(() => listSessions(http))
  useChanges(['me'], sessions.reload)
  // Adults, and administrators, who are adults too.
  const adult = me.role === 'admin' || me.role === 'adult'
  return (
    <>
      <PageHead title={t('Your account')} desc={t('{name}, {role}', { name: me.displayName || me.name, role: roleName(me.role) })} />
      <YourPicture />
      {adult
        ? <Password onChanged={sessions.reload} />
        : <Section title={t('Your password')}><p className="set-prose">{t('Ask whoever looks after your account to change your password.')}</p></Section>}
      <Devices sessions={sessions.value?.sessions} failed={sessions.failed} reload={sessions.reload} />
      {adult && <Approve />}
    </>
  )
}
