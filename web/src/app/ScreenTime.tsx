// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import { date, t, tn } from '../i18n'
import { Button } from '../ui/Button'
import { Field, Select } from '../ui/Field'
import { toast } from '../ui/Toast'
import { why } from './words'
import { Dialog } from '../ui/Overlay'
import { askForExtraTime, getMyLimits, requestExtraTime, type MyLimits, type ScreenTime as Time } from './api/client.generated'
import { CONSENT_FIELDS, useConsent, type ConsentField } from './Consent'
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
    default: return { title: t('That’s all for today'), text: t('No more watching today.') }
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
  // Today's episodes are used up: screen time may be left, so it is told apart.
  const [episodes, setEpisodes] = useState(false)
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
  useEffect(() => onTimeOver((episode) => {
    if (episode) { if (document.fullscreenElement) void document.exitFullscreen().catch(() => {}); close(); setEpisodes(true) }
    allowed.current = true
    read()
  }), [read, close])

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
  if (episodes && st.allowed) {
    const done = () => { setEpisodes(false); setAsking(false) }
    if (asking) return <AskParent pin={limits.parentsPinSet} asked={limits.timeAsked} back={() => setAsking(false)} close={done} given={read} />
    return (
      <Dialog title={t('That’s all for today')} size="sm" alert description={t('That’s all the episodes for today. See you tomorrow.')} onClose={done}
        actions={<><Button variant="ghost" onClick={() => { done(); void go('/switch') }}>{t('Someone else')}</Button><Button onClick={() => setAsking(true)}>{t('Ask a grown-up')}</Button><Button variant="primary" autoFocus onClick={done}>{t('OK')}</Button></>}>
        {null}
      </Dialog>
    )
  }
  if (telling && !st.allowed) {
    const words = over(st)
    const done = () => { setTelling(false); setAsking(false) }
    if (asking) return <AskParent pin={limits.parentsPinSet} asked={limits.timeAsked} back={() => setAsking(false)} close={done} given={read} />
    return (
      <Dialog title={words.title} size="sm" alert description={[words.text, next(st)].filter(Boolean).join(' ')} onClose={done}
        actions={<><Button variant="ghost" onClick={() => { done(); void go('/switch') }}>{t('Someone else')}</Button><Button onClick={() => setAsking(true)}>{t('Ask a grown-up')}</Button><Button variant="primary" autoFocus onClick={done}>{t('OK')}</Button></>}>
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

// How much more, and a parent's word for it.
function AskParent({ pin, asked, back, close, given }: { pin: boolean; asked?: MyLimits['timeAsked']; back: () => void; close: () => void; given: () => void }) {
  const { http } = useSession()
  const [minutes, setMinutes] = useState('30')
  const consent = useConsent(pin)
  const f = useFormState<ConsentField>()
  // Asked on their own device: the answer is looked for while this is open.
  const [sending, setSending] = useState(false)
  const [sent, setSent] = useState<MyLimits['timeAsked']>()
  const now = asked ?? sent
  const waiting = !!now && now.given === undefined
  useEffect(() => {
    if (!waiting) return
    const id = window.setInterval(given, 10_000)
    return () => window.clearInterval(id)
  }, [waiting, given])
  const send = () => {
    setSending(true)
    requestExtraTime(http, { minutes: Number(minutes) }).then(setSent, (e: unknown) => toast(why(e), { tone: 'danger' })).finally(() => setSending(false))
  }
  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (f.busy || !f.check(consent.found())) return
    void f.send(CONSENT_FIELDS, async () => { await askForExtraTime(http, { minutes: Number(minutes), ...consent.body() }); consent.forget(); close(); given() }, consent.refused)
  }
  return (
    <Dialog title={t('Ask a grown-up')} size="sm" description={t('A parent can give this profile more time today.')} onClose={close}>
      <form ref={f.form} className="ui-dialog-form" noValidate autoComplete="off" onSubmit={submit}>
        <Field label={t('How much more')}>
          <Select value={minutes} onChange={(e) => setMinutes(e.target.value)} options={[{ value: '15', label: t('15 minutes') }, { value: '30', label: t('30 minutes') }, { value: '60', label: t('1 hour') }]} />
        </Field>
        <div className="actions app-actions">
          <Button busy={sending} disabled={waiting} onClick={send}>{t('Send it to their device')}</Button>
        </div>
        <p className="muted" role="status">{waiting ? t('Asked. Waiting for their answer.') : now?.given === 0 ? t('The answer was no, not today.') : ''}</p>
        <p className="muted">{t('Or a parent can say yes here.')}</p>
        {consent.fields(f.problems, true)}
        {f.failure && <div className="error" role="alert">{f.failure}</div>}
        <div className="actions app-actions">
          <Button variant="ghost" onClick={back}>{t('Back')}</Button>
          <Button type="submit" variant="primary" busy={f.busy}>{t('Give more time')}</Button>
        </div>
      </form>
    </Dialog>
  )
}
