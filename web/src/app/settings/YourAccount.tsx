// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useRef, useState, type FormEvent } from 'react'
import { Link } from 'react-router-dom'
import { btnClass } from '../../ui/Button'
import { ask, Dialog } from '../../ui/Overlay'
import { date, t, tn } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input, Select, Switch } from '../../ui/Field'
import { toast } from '../../ui/Toast'
import {
  answerPairing, cancelDeviceInvite, clearWatchHistory, getWatchHistory, changeMyPassword, deleteOtherSessions, deleteSession, findPairing, getDeviceInvite, inviteDevice, LIMITS, listAccounts, listSessions, setMyPicture, getMySecurity, getTwoFactor, startTwoFactor, turnOnTwoFactor, turnOffTwoFactor, type TwoFactorSetup, type DeviceInvite, type PairingRequest, type Picture, getMyLimits, setMyCorner, updateAccount,
  exportMyHistory, importMyHistory, readWatchedFromNfo, type HistoryFile, type HistoryRead, type Session,
} from '../api/client.generated'
import { ownSessions } from './sessions'
import { mayEditNames, mayEditSelf, passwordMin, pinOf } from '../people/rules'
import { useLockout } from '../people/Lockout'
import { clock } from '../people/time'
import { useCountdown } from '../people/useCountdown'
import { copyText, pickFile, saveFile } from '../screens/files'
import { CopyByHand } from '../screens/CopyByHand'
import { QrCode } from '../../components/QrCode'
import { Failed } from '../api/http'
import { CodeField, codeProblem } from '../code'
import { useChanges } from '../events'
import { focusInvalid, useFormState, useReload, wrongField } from '../forms'
import { PicturePicker } from '../profiles'
import { roleName } from '../roles'
import { useRemote } from '../remote/RemoteProvider'
import { useMe, useSession } from '../session'
import { LoadFailed, PageHead, Row, Section, Spinner, Tick } from '../ui/parts'
import { why } from '../words'
import { OwnLimits } from './OwnLimits'
import { WatchHistoryList } from './WatchHistory'
import { mayForgetOwn } from './historyModel.ts'

type Problems = { current?: string; password?: string; again?: string }

// Admins and adults change their own password here. Kids and guests ask whoever looks after them.
// What a device says it is, as people call it. One not named here is shown as it was sent.
const PLATFORMS: Record<string, string> = { tvos: 'Apple TV', ios: 'iPhone or iPad', ipados: 'iPad', visionos: 'Apple Vision Pro', macos: 'Mac', android: 'Android', androidtv: 'Android TV', firetv: 'Fire TV', windows: 'Windows', linux: 'Linux' }
const platformName = (id: string) => (id === 'web' ? t('Web browser') : PLATFORMS[id.toLowerCase()] ?? id)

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
  const min = passwordMin(useMe().role)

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
  const others = sessions?.filter((s) => !s.current) ?? []
  const outOthers = async () => {
    if (!await ask({ title: t('Sign out everywhere else?'), body: t('Every device but this one is signed out, and has to sign in again.'), confirm: t('Sign them out') })) return
    setBusy('others')
    try { await deleteOtherSessions(http); toast(t('Your other devices are signed out')) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(''); reload() }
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
      {others.length > 0 && <div className="app-pad"><Button size="sm" busy={busy === 'others'} onClick={() => void outOthers()}>{t('Sign out the others')}</Button></div>}
    </Section>
  )
}

// A TV or another browser shows a code; an adult types it here to sign that device in, as themselves or as a kids' or guest
// account they look after, or to refuse it.
export function Approve({ code: first = '' }: { code?: string }) {
  const { http } = useSession()
  const me = useMe()
  const accounts = useReload(() => listAccounts(http))
  useChanges(['accounts'], accounts.reload)
  const [code, setCode] = useState(first)
  const [problem, setProblem] = useState('')
  const [found, setFound] = useState<PairingRequest | null>(null)
  const [as, setAs] = useState('')
  const [pin, setPin] = useState('')
  const [pinProblem, setPinProblem] = useState('')
  // What the server said is left after the last wrong PIN, and the wait once none are.
  const [tries, setTries] = useState<number>()
  const lock = useLockout()
  const [busy, setBusy] = useState<'' | 'find' | 'approve' | 'refuse'>('')
  // What became of the last one, naming the device and whom it is signed in as.
  const [done, setDone] = useState('')
  const input = useRef<HTMLInputElement>(null)
  const heading = useRef<HTMLHeadingElement>(null)
  const form = useRef<HTMLDivElement>(null)
  useEffect(() => { if (found) heading.current?.focus() }, [found])
  const others = (accounts.value?.accounts ?? []).filter((a) => a.role === 'kids' || a.role === 'guest')

  const find = async (e?: FormEvent) => {
    e?.preventDefault()
    if (busy) return
    setDone('')
    const typed = code.trim()
    if (!typed) { setProblem(t('Type the code the device is showing.')); focusInvalid(form.current); return }
    setProblem('')
    setBusy('find')
    try {
      setFound(await findPairing(http, { code: typed }))
      setAs(''); setPin(''); setPinProblem(''); setTries(undefined); lock.clear()
    } catch (e) {
      setProblem(e instanceof Failed && e.status === 404 ? t('No device is showing that code. Check it, and that it hasn’t run out.') : why(e))
      focusInvalid(form.current)
    } finally {
      setBusy('')
    }
  }
  // A code that came with the address (a QR code) is looked up at once; approving it is still asked.
  const looked = useRef(false)
  useEffect(() => {
    if (!first || looked.current) return
    looked.current = true
    void find()
  })
  const answer = async (approve: boolean) => {
    if (!found || busy) return
    if (approve && found.pinNeeded && !pinOf(pin)) { setPinProblem(t('Type the six digits the device is showing as its PIN.')); focusInvalid(form.current); return }
    setPinProblem('')
    setBusy(approve ? 'approve' : 'refuse')
    try {
      await answerPairing(http, found.id, { code: code.trim(), approve, ...(approve && found.pinNeeded ? { pin: pinOf(pin)! } : {}), ...(approve && as ? { accountId: as } : {}) })
      const whom = others.find((a) => a.id === as) ?? me
      setDone(approve ? t('{device} is signed in as {name}.', { device: found.device, name: whom.displayName || whom.name }) : t('{device} was refused.', { device: found.device }))
      setFound(null); setCode('')
      requestAnimationFrame(() => input.current?.focus())
    } catch (e) {
      if (e instanceof Failed && e.code === 'pairing_pin') {
        setPinProblem(t('That isn’t the PIN the device is showing now.'))
        setTries(e.triesLeft)
        focusInvalid(form.current)
      }
      // Too many wrong PINs: approving waits, refusing still works.
      else if (lock.refused(e)) { setPinProblem(''); setTries(undefined) }
      else if (e instanceof Failed && e.status === 404) { setFound(null); setProblem(t('This sign-in has ended. Start again on the other device.')) }
      else toast(why(e), { tone: 'danger' })
    } finally {
      setBusy('')
    }
  }

  return (
    <Section title={t('Approve a device')} desc={t('A TV or another browser shows a code when it asks to sign in. Type it here to see which device it is.')}>
      <div ref={form} className="app-pad">
        <p role="status">{done}</p>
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
              <div><dt>{t('Platform')}</dt><dd>{platformName(found.platform)}</dd></div>
              <div><dt>{t('Address')}</dt><dd className="mono">{found.address}</dd></div>
            </dl>
            <p className="muted">{t('Only approve a device you can see, and an address you know.')}</p>
            {found.pinNeeded && (
              <Field label={t('PIN')} hint={t('The six digits beside the code. They change every 30 seconds.')} required error={pinProblem}>
                <Input className="mono" inputMode="numeric" value={pin} onChange={(e) => setPin(e.target.value)} maxLength={LIMITS.PairingAnswer.pin.maxLength} autoComplete="off" />
              </Field>
            )}
            {found.pinNeeded && tries !== undefined && <p className="muted" role="status">{tn('{count} try left', '{count} tries left', tries)}</p>}
            {lock.note}
            {others.length > 0 && (
              <Field label={t('Sign it in as')}>
                <Select value={as} onChange={(e) => setAs(e.target.value)} options={[{ value: '', label: t('Me, {name}', { name: me.displayName || me.name }) }, ...others.map((a) => ({ value: a.id, label: `${a.displayName || a.name} (${roleName(a.role)})` }))]} />
              </Field>
            )}
            <div className="actions app-actions">
              <Button variant="primary" busy={busy === 'approve'} disabled={!!busy || lock.locked} onClick={() => void answer(true)}>{t('Approve')}</Button>
              <Button variant="danger" busy={busy === 'refuse'} disabled={!!busy} onClick={() => void answer(false)}>{t('Refuse')}</Button>
              <Button variant="ghost" disabled={!!busy} onClick={() => { setFound(null); requestAnimationFrame(() => input.current?.focus()) }}>{t('Cancel')}</Button>
            </div>
          </div>
        )}
      </div>
    </Section>
  )
}

// The other way round: a code made here and typed on the device that wants to sign in. It signs in whoever types it, once.
export function Invite() {
  const { http } = useSession()
  const me = useMe()
  const accounts = useReload(() => listAccounts(http))
  useChanges(['accounts'], accounts.reload)
  const [as, setAs] = useState('')
  const [made, setMade] = useState<DeviceInvite | null>(null)
  const [ended, setEnded] = useState('')
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const [byHand, setByHand] = useState('')
  const left = useCountdown(made ? Date.parse(made.expiresAt) : 0)
  const others = (accounts.value?.accounts ?? []).filter((a) => a.role === 'kids' || a.role === 'guest')
  const whom = others.find((a) => a.id === as) ?? me
  const copy = async (code: string) => { if (await copyText(code)) toast(t('Copied')); else setByHand(code) }
  // Asks whether it was used while it is shown. One that ran out, was replaced or ended with a restart isn't there.
  useEffect(() => {
    if (!made) return
    let timer = 0
    let left = false
    const look = async () => {
      let end = ''
      try {
        const { usedBy } = await getDeviceInvite(http, made.id)
        if (usedBy) end = t('{device} is signed in.', { device: usedBy })
      } catch (e) {
        // Out of reach for a moment is no news of the code.
        if (e instanceof Failed && e.status === 404) end = t('That code doesn’t work any longer.')
      }
      if (left) return
      if (end) { setMade(null); setEnded(end) } else timer = window.setTimeout(() => void look(), 3000)
    }
    timer = window.setTimeout(() => void look(), 3000)
    return () => { left = true; window.clearTimeout(timer) }
  }, [made, http])
  const cancel = async () => {
    if (!made) return
    try { await cancelDeviceInvite(http, made.id) } catch (e) { if (!(e instanceof Failed && e.status === 404)) { toast(why(e), { tone: 'danger' }); return } }
    setMade(null)
    setEnded(t('The code was cancelled.'))
  }
  const make = async () => {
    if (busy) return
    setBusy(true)
    setEnded('')
    setFailure('')
    // Asks for an administrator's password again first, by itself.
    try { setMade(await inviteDevice(http, as ? { accountId: as } : {})) } catch (e) { setFailure(why(e)) } finally { setBusy(false) }
  }
  const chars = made ? Array.from(made.code) : []
  return (
    <Section title={t('Show a code')} desc={t('Make a code and type it on the device, under Type a code on its sign-in page. Whoever types it is signed in, so only give it to someone you trust.')}>
      <div className="app-pad ui-dialog-form">
        {others.length > 0 && (
          <Field label={t('Sign it in as')}>
            <Select value={as} onChange={(e) => { setAs(e.target.value); setMade(null); setEnded('') }} options={[{ value: '', label: t('Me, {name}', { name: me.displayName || me.name }) }, ...others.map((a) => ({ value: a.id, label: `${a.displayName || a.name} (${roleName(a.role)})` }))]} />
          </Field>
        )}
        <div role="status">
          {made && (
            <>
              <div className="app-code">
                <span className="spec-code-chars" role="img" aria-label={t('Your code: {code}', { code: chars.filter((c) => c !== '-').join(' ') })}>{chars.map((c, i) => c === '-' ? <i key={i} aria-hidden="true" /> : <b key={i} aria-hidden="true">{c}</b>)}</span>
              </div>
              <p className="muted">{t('It signs in as {name}. It works once, until {time}.', { name: whom.displayName || whom.name, time: date(made.expiresAt, { timeStyle: 'short' }) })}</p>
            </>
          )}
          {!made && ended && <p>{ended}</p>}
        </div>
        {/* Outside the live region, so that the clock isn't read out each second. */}
        {made && <p className="muted" role="timer" aria-live="off">{t('Time left: {time}', { time: clock(left) })}</p>}
        {failure && <div className="error" role="alert">{failure}</div>}
        <div className="app-actions">
          <Button busy={busy} onClick={() => void make()}>{made ? t('Make a new code') : t('Make a code')}</Button>
          {made && <Button onClick={() => void copy(made.code)}>{t('Copy')}</Button>}
          {made && <Button onClick={() => void cancel()}>{t('Cancel the code')}</Button>}
        </div>
        {byHand && <CopyByHand text={byHand} onClose={() => setByHand('')} />}
      </div>
    </Section>
  )
}

// Two-step sign-in: a code from an authenticator app as well as the password. Adults only.
export function TwoStep() {
  const { http, refresh } = useSession()
  const state = useReload(() => getTwoFactor(http))
  const mine = useReload(() => getMySecurity(http))
  const [setup, setSetup] = useState<TwoFactorSetup | null>(null)
  const [codes, setCodes] = useState<string[] | null>(null)
  const [busy, setBusy] = useState(false)
  const s = state.value
  const start = async () => {
    if (busy) return
    setBusy(true)
    // Asks for the password again first, by itself.
    try { setSetup(await startTwoFactor(http)) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  const off = async () => {
    const body = mine.value?.twoFactorAsked ? t('This server asks your account for two-step sign-in, so you have to set it up again at once. Your recovery codes stop working.') : t('Your password alone signs in again, and your recovery codes stop working.')
    if (!await ask({ title: t('Turn off two-step sign-in?'), body, confirm: t('Turn it off'), danger: true })) return
    try { await turnOffTwoFactor(http); state.reload(); await refresh(); toast(t('Two-step sign-in is off')) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <Section title={t('Two-step sign-in')} desc={t('Signing in takes a code from an authenticator app on your phone as well as your password.')}>
      {state.failed && !s ? <LoadFailed what={t('Two-step sign-in')} why={why(state.failed)} retry={state.reload} />
        : !s ? <Spinner />
        : s.on ? (
          <Row label={t('On')} desc={tn('{count} recovery code left', '{count} recovery codes left', s.recoveryLeft)}>
            <Button size="sm" onClick={() => void off()}>{t('Turn off')}</Button>
          </Row>
        ) : (
          <Row label={t('Off')} desc={t('Recommended for administrators.')}>
            <Button size="sm" busy={busy} onClick={() => void start()}>{t('Turn on')}</Button>
          </Row>
        )}
      {setup && <SetUpDialog setup={setup} close={() => setSetup(null)} done={(c) => { setSetup(null); setCodes(c); state.reload(); void refresh() }} />}
      {codes && <CodesDialog codes={codes} close={() => setCodes(null)} />}
    </Section>
  )
}

export function SetUpDialog({ setup, close, done }: { setup: TwoFactorSetup; close: () => void; done: (codes: string[]) => void }) {
  const { http } = useSession()
  const [code, setCode] = useState('')
  const [problem, setProblem] = useState<string | undefined>()
  const [busy, setBusy] = useState(false)
  const form = useRef<HTMLFormElement>(null)
  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (busy) return
    if (!code.trim()) { setProblem(t('Type the code from your authenticator app.')); focusInvalid(form.current); return }
    setBusy(true)
    try {
      const answer = await turnOnTwoFactor(http, { code })
      setCode('')
      done(answer.codes)
    } catch (err) {
      setBusy(false)
      setProblem(err instanceof Failed && err.code === 'code_wrong' ? codeProblem(err) : why(err))
      setTimeout(() => focusInvalid(form.current))
    }
  }
  const grouped = setup.secret.replace(/(.{4})/g, '$1 ').trim()
  return (
    <Dialog title={t('Turn on two-step sign-in')} size="sm" onClose={close}>
      <form ref={form} className="ui-dialog-form" noValidate onSubmit={submit}>
        <p className="set-prose">{t('Scan this with an authenticator app on your phone, or type the key into it. Then type the code it shows.')}</p>
        <div className="app-qr"><QrCode text={setup.uri} label={t('QR code for your authenticator app')} /></div>
        <p className="set-prose">{t('Key')}: <code className="app-secret">{grouped}</code></p>
        <p className="set-prose"><a href={setup.uri}>{t('Open in an authenticator app on this device')}</a></p>
        <CodeField value={code} onChange={setCode} error={problem} autoFocus fresh />
        <div className="actions app-actions">
          <Button variant="ghost" onClick={close}>{t('Cancel')}</Button>
          <Button type="submit" variant="primary" busy={busy}>{t('Turn on')}</Button>
        </div>
      </form>
    </Dialog>
  )
}

export function CodesDialog({ codes, close }: { codes: string[]; close: () => void }) {
  const copy = () => { void navigator.clipboard?.writeText(codes.join('\n')).then(() => toast(t('Copied'))) }
  return (
    <Dialog title={t('Save these recovery codes')} size="sm" onClose={close} description={t('Each one signs you in once, if you lose your phone. They’re shown only now: keep them somewhere safe, like a password manager.')}
      actions={<>
        <Button variant="ghost" onClick={copy}>{t('Copy')}</Button>
        <Button variant="primary" onClick={close}>{t('I’ve saved them')}</Button>
      </>}>
      <ul className="app-codes">{codes.map((c) => <li key={c}><code>{c}</code></li>)}</ul>
    </Dialog>
  )
}

// Your names: what people see, and what you sign in with. Kids and guests keep the ones they were given.
function YourNames() {
  const { http, refresh } = useSession()
  const me = useMe()
  const [shown, setShown] = useState(me.displayName ?? '')
  const [name, setName] = useState(me.name)
  const f = useFormState<'name' | 'displayName'>()
  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (f.busy) return
    if (!f.check(name.trim() ? {} : { name: t('Type a name to sign in with.') })) return
    void f.send(['name', 'displayName'], async () => {
      // All of it goes: what is left out is taken away, the picture too.
      const now = await updateAccount(http, me.id, { name: name.trim(), ...(shown.trim() ? { displayName: shown.trim() } : {}), picture: me.picture })
      setName(now.name); setShown(now.displayName ?? '')
      await refresh()
      toast(t('Names saved'))
      // The one thing the server refuses without naming a field: a name somebody else signs in with.
    }, (e) => (e instanceof Failed && e.status === 409 ? { name: t('Someone else signs in with that name. Choose another.') } : undefined))
  }
  return (
    <Section title={t('Your names')}>
      <form ref={f.form} className="ui-dialog-form app-pad" noValidate onSubmit={submit}>
        <Field label={t('Name people see')} hint={t('Optional. Shown instead of the name to sign in with.')} error={f.problems.displayName}>
          <Input value={shown} onChange={(e) => setShown(e.target.value)} maxLength={LIMITS.AccountInput.displayName.maxLength} autoComplete="nickname" />
        </Field>
        <Field label={t('Name to sign in with')} required hint={t('It has to be yours alone.')} error={f.problems.name}>
          <Input value={name} onChange={(e) => setName(e.target.value)} maxLength={LIMITS.AccountInput.name.maxLength} autoComplete="username" autoCapitalize="off" spellCheck={false} />
        </Field>
        {f.failure && <div className="error" role="alert">{f.failure}</div>}
        <div><Button type="submit" variant="primary" busy={f.busy}>{t('Save names')}</Button></div>
      </form>
    </Section>
  )
}

// Which of your names the corner of the screen shows. Anyone may choose for themselves.
function YourCorner() {
  const { http, refresh } = useSession()
  const me = useMe()
  const [busy, setBusy] = useState(false)
  const choose = async (showUsername: boolean) => {
    if (busy) return
    setBusy(true)
    try { await setMyCorner(http, { showUsername }); await refresh(); toast(t('Saved')) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  const title = t('Show the name you sign in with at the top of the page')
  return (
    <Section title={t('At the top of the page')}>
      <Row label={title} desc={t('Off shows the name people see.')}><Switch label={title} checked={me.showUsername} onChange={(on) => void choose(on)} /></Row>
    </Section>
  )
}

// Your own picture, kept as soon as it's chosen. Not for an account whose limits say that others look after it.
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

function YourHistory() {
  const { http } = useSession()
  const me = useMe()
  const [read, setRead] = useState<HistoryRead | null>(null)
  const [busy, setBusy] = useState(false)
  const [round, setRound] = useState(0)
  const [saving, setSaving] = useState(false)
  const save = async () => {
    setSaving(true)
    try {
      const url = URL.createObjectURL(new Blob([JSON.stringify(await exportMyHistory(http))], { type: 'application/json' }))
      saveFile(url, 'watch-history.json')
      setTimeout(() => URL.revokeObjectURL(url), 60_000)
    } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setSaving(false) }
  }
  const [nfo, setNfo] = useState(false)
  const readNfo = async () => {
    setNfo(true)
    try { await readWatchedFromNfo(http); setRound((n) => n + 1); toast(t('Watched titles read from the NFO files.'), { tone: 'ok' }) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setNfo(false) }
  }
  const readIn = async () => {
    const file = await pickFile(['.json', 'application/json'])
    if (!file) return
    setBusy(true); setRead(null)
    try {
      let held: HistoryFile
      try { held = JSON.parse(await file.text()) as HistoryFile } catch { toast(t('That isn’t a watch history file.'), { tone: 'danger' }); return }
      if (held?.format !== 'witty-history-1') { toast(t('That isn’t a watch history file.'), { tone: 'danger' }); return }
      setRead(await importMyHistory(http, held)); setRound((n) => n + 1)
    } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  return (
    <Section title={t('Watch history')} desc={t('What you watched and listened to, and for how long, the newest first.')}>
      <Row label={t('Take it with you')} desc={t('A file of everything you watched, liked and saved for later. Read it in here or on another server.')}>
        <Button busy={saving} onClick={() => void save()}>{t('Save as a file')}</Button>
        <Button busy={busy} onClick={() => void readIn()}>{t('Read a file in')}</Button>
      </Row>
      <Row label={t('Read NFO files')} desc={t('Marks as watched the movies and episodes whose NFO files say they were.')}>
        <Button busy={nfo} onClick={() => void readNfo()}>{t('Read NFO files')}</Button>
      </Row>
      {read && <div className="app-pad" role="status">
        <p>{tn('{count} title found here.', '{count} titles found here.', read.found)}</p>
        {!!read.missing.length && <details>
          <summary>{tn('{count} title isn’t on this server', '{count} titles aren’t on this server', read.missing.length + read.more)}</summary>
          <ul>{read.missing.map((name, i) => <li key={i} dir="auto">{name}</li>)}{read.more > 0 && <li>{tn('and {count} more', 'and {count} more', read.more)}</li>}</ul>
        </details>}
      </div>}
      <WatchHistoryList key={`${me.id} ${round}`} load={(cursor) => getWatchHistory(http, { cursor })}
        forget={mayForgetOwn(me.role) ? () => clearWatchHistory(http) : undefined}
        question={t('Clear your watch history?')} lost={t('What you watched and listened to is forgotten. Your places, likes and lists stay. This can’t be undone.')} />
    </Section>
  )
}

export function YourAccount() {
  const { http } = useSession()
  const me = useMe()
  // An administrator is told everyone's devices; this page is about one's own, so that nobody else's is signed out from it.
  const sessions = useReload(() => listSessions(http).then((all) => ({ sessions: ownSessions(all.sessions, me.id) })))
  useChanges(['me'], sessions.reload)
  // What the limits let this account change about itself. Not known means no; an administrator has none.
  const limits = useReload(() => getMyLimits(http))
  useChanges(['me', 'accounts'], limits.reload)
  // Adults, and administrators, who are adults too.
  const adult = me.role === 'admin' || me.role === 'adult'
  const remote = useRemote()
  return (
    <>
      <PageHead title={t('Your account')} desc={t('{name}, {role}', { name: me.displayName || me.name, role: roleName(me.role) })} />
      {mayEditNames(me.role, limits.value?.features) && <YourNames />}
      {mayEditSelf(me.role, limits.value?.features) && <YourPicture />}
      {!!limits.failed && !limits.value && me.role !== 'admin' && <LoadFailed what={t('Your limits')} why={why(limits.failed)} retry={limits.reload} />}
      <YourCorner />
      {adult
        ? <><Password onChanged={sessions.reload} /><TwoStep /></>
        : <Section title={t('Your password')}><p className="set-prose">{t('Ask whoever looks after your account to change your password.')}</p></Section>}
      {!adult && <OwnLimits />}
      <YourHistory />
      <Devices sessions={sessions.value?.sessions} failed={sessions.failed} reload={sessions.reload} />
      {remote.allowed && <Section title={t('Other devices')} desc={t('See what plays on your other devices, steer it, or move it here.')}>
        <div className="app-pad"><Link className={btnClass(undefined, 'sm')} to="/remote">{t('Open the remote')}</Link></div>
      </Section>}
      {adult && <Approve />}
      {adult && <Invite />}
    </>
  )
}
