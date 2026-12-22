// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import { date, t, tn } from '../i18n'
import { Button } from '../ui/Button'
import { Field, Input, Select } from '../ui/Field'
import { Dialog } from '../ui/Overlay'
import { askForExtraTime, getMyLimits, LIMITS, type MyLimits, type ScreenTime as Time } from './api/client.generated'
import { Failed } from './api/http'
import { CodeField, codeAsked, codeProblem } from './code'
import { useChanges } from './events'
import { useFormState } from './forms'
import { usePlayerHostActions } from './player/PlayerHost'
import { onTimeOver } from './timeover'
import { useSession } from './session'
import '../components/screentime.css'

// Screen time, for an account that has time rules. The server decides and stops what plays; this only tells the person
// why, a few minutes ahead and when it happens, and lets a parent give more on the spot.

const EVERY_MS = 60_000
const SOON_S = 600
// What plays outside the app's own player: a disc, a module's own page.
const PLAYS = /^\/(play\/disc|views)\//

function next(st: Time) {
  if (!st.nextAt) return ''
  const at = new Date(st.nextAt), time = date(at, { hour: 'numeric', minute: '2-digit' })
  return at.toDateString() === new Date().toDateString() ? t('You can watch again at {time}.', { time }) : t('You can watch again tomorrow at {time}.', { time })
}

function over(st: Time) {
  switch (st.reason) {
    case 'bedtime': return { title: t('Time for bed'), text: t('It’s past bedtime for this profile.') }
    case 'early': return { title: t('It’s a bit early'), text: t('It’s too early for this profile to watch.') }
    default: return { title: t('That’s all for today'), text: t('Today’s screen time is used up.') }
  }
}

export function ScreenTime() {
  const { http } = useSession()
  const { close } = usePlayerHostActions()
  const go = useNavigate()
  const here = useLocation().pathname
  const [limits, setLimits] = useState<MyLimits | null>(null)
  const [telling, setTelling] = useState(false)
  const [asking, setAsking] = useState(false)
  const allowed = useRef(true)
  const at = useRef(here)
  at.current = here

  const stop = useCallback(() => {
    document.querySelectorAll<HTMLMediaElement>('video, audio').forEach((m) => m.pause())
    if (document.fullscreenElement) void document.exitFullscreen().catch(() => {})
    close()
    if (PLAYS.test(at.current)) void go('/', { replace: true })
    setTelling(true)
  }, [close, go])
  const read = useCallback(() => {
    getMyLimits(http).then((l) => {
      setLimits(l)
      if (allowed.current && !l.screenTime.allowed) stop()
      if (l.screenTime.allowed) { setTelling(false); setAsking(false) }
      allowed.current = l.screenTime.allowed
    }, () => {})
  }, [http, stop])
  useEffect(read, [read])
  // A parent may change the rules, or give more time, while it is in use.
  useChanges(['me', 'accounts'], read)
  // The server refused to play something: said each time, whatever was known before.
  useEffect(() => onTimeOver(() => { allowed.current = true; read() }), [read])

  const st = limits?.screenTime
  // With rules: asked each minute someone may be looking, and at the moment the time runs out.
  const timed = !!limits?.time
  const until = st?.allowed && st.until ? Date.parse(st.until) : 0
  useEffect(() => {
    if (!timed) return
    const ask = () => { if (!document.hidden) read() }
    const every = window.setInterval(ask, EVERY_MS)
    const left = until - Date.now() + 1500
    const end = until && left > 0 && left < 3_600_000 ? window.setTimeout(ask, left) : 0
    document.addEventListener('visibilitychange', ask)
    return () => { window.clearInterval(every); window.clearTimeout(end); document.removeEventListener('visibilitychange', ask) }
  }, [timed, until, read])

  if (!limits || !st) return null
  if (telling && !st.allowed) {
    const words = over(st)
    const done = () => { setTelling(false); setAsking(false) }
    if (asking) return <AskParent pin={limits.parentsPinSet} back={() => setAsking(false)} close={done} given={read} />
    return (
      <Dialog title={words.title} size="sm" alert description={[words.text, next(st)].filter(Boolean).join(' ')} onClose={done}
        actions={<><Button variant="ghost" onClick={() => { done(); void go('/switch') }}>{t('Switch account')}</Button><Button onClick={() => setAsking(true)}>{t('Ask a parent')}</Button><Button variant="primary" autoFocus onClick={done}>{t('OK')}</Button></>}>
        {null}
      </Dialog>
    )
  }
  if (st.allowed && st.remainingSeconds !== undefined && st.remainingSeconds <= SOON_S) {
    const m = Math.max(1, Math.round(st.remainingSeconds / 60))
    return <div className="scr-left" role="status">{tn('{count} minute of screen time left', '{count} minutes of screen time left', m)}</div>
  }
  return null
}

// How much more, and the parents' PIN or a parent's own name and password, typed on the child's device and not kept.
function AskParent({ pin, back, close, given }: { pin: boolean; back: () => void; close: () => void; given: () => void }) {
  const { http } = useSession()
  const [minutes, setMinutes] = useState('30')
  const [byPin, setByPin] = useState(pin)
  const [code, setCode] = useState('')
  const [name, setName] = useState('')
  const [password, setPassword] = useState('')
  const [two, setTwo] = useState('')
  const [askTwo, setAskTwo] = useState(false)
  const f = useFormState<'parentsPin' | 'name' | 'password' | 'code'>()
  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (f.busy) return
    const found: Partial<Record<'parentsPin' | 'name' | 'password' | 'code', string>> = {}
    if (byPin) { if (!/^[0-9]{4,12}$/.test(code)) found.parentsPin = t('The PIN is four to twelve digits.') } else {
      if (!name.trim()) found.name = t('Type a name to sign in with.')
      if (!password) found.password = t('Type their password.')
      if (askTwo && !two.trim()) found.code = t('Type the code from your authenticator app.')
    }
    if (!f.check(found)) return
    const body = { minutes: Number(minutes), ...(byPin ? { parentsPin: code } : { name: name.trim(), password, ...(askTwo ? { code: two } : {}) }) }
    void f.send(['parentsPin', 'name', 'password', 'code'], async () => { await askForExtraTime(http, body); setCode(''); setPassword(''); close(); given() }, (err) => {
      if (codeAsked(err)) { setAskTwo(true); return { code: codeProblem(err) } }
      if (!(err instanceof Failed) || err.code === 'too_many_tries') return undefined
      if (err.code === 'wrong_pin') return { parentsPin: t('That isn’t the parents’ PIN. Try again.') }
      if (err.code === 'wrong_password') return { password: t('That name or password isn’t right. Try again.') }
      return undefined
    })
  }
  return (
    <Dialog title={t('Ask a parent')} size="sm" description={t('A parent can give this profile more time today.')} onClose={close}>
      <form ref={f.form} className="ui-dialog-form" noValidate autoComplete="off" onSubmit={submit}>
        <Field label={t('How much more')}>
          <Select value={minutes} onChange={(e) => setMinutes(e.target.value)} options={[{ value: '15', label: t('15 minutes') }, { value: '30', label: t('30 minutes') }, { value: '60', label: t('1 hour') }]} />
        </Field>
        {byPin
          ? <Field label={t('The parents’ PIN')} required error={f.problems.parentsPin}>
            <Input type="password" inputMode="numeric" value={code} onChange={(e) => setCode(e.target.value.replace(/\D/g, ''))} maxLength={LIMITS.ExtraTimeRequest.parentsPin.maxLength} autoComplete="off" autoFocus />
          </Field>
          : <>
            <Field label={t('The name a parent signs in with')} required error={f.problems.name}>
              <Input value={name} onChange={(e) => setName(e.target.value)} maxLength={LIMITS.ExtraTimeRequest.name.maxLength} autoComplete="off" autoCapitalize="off" spellCheck={false} autoFocus />
            </Field>
            <Field label={t('Their password')} required error={f.problems.password}>
              <Input type="password" value={password} onChange={(e) => setPassword(e.target.value)} maxLength={LIMITS.ExtraTimeRequest.password.maxLength} autoComplete="off" />
            </Field>
            {askTwo && <CodeField value={two} onChange={setTwo} error={f.problems.code} />}
          </>}
        {pin && <Button size="sm" variant="ghost" onClick={() => { setByPin(!byPin); f.check({}) }}>{byPin ? t('Use a parent’s password instead') : t('Use the parents’ PIN instead')}</Button>}
        {f.failure && <div className="error" role="alert">{f.failure}</div>}
        <div className="actions app-actions">
          <Button variant="ghost" onClick={back}>{t('Back')}</Button>
          <Button type="submit" variant="primary" busy={f.busy}>{t('Give more time')}</Button>
        </div>
      </form>
    </Dialog>
  )
}
