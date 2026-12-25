// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// How reaching this server from elsewhere stands: one state, one line of why, one thing to do. And the owner's relays,
// each added by its code.
import { Children, useCallback, useEffect, useRef, useState, type FormEvent, type ReactNode } from 'react'
import { date, num, t } from '../../../i18n'
import { IconCamera, IconCheck, IconClock, IconClose, IconHome, IconInfo, IconPlus } from '../../../icons'
import { Button, LinkButton } from '../../../ui/Button'
import { Field, Input, Switch, Textarea } from '../../../ui/Field'
import { ask, Dialog } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import {
  addP2pRelay, getP2pStatus, listP2pRelays, openP2pRelayFile, preferP2pRelay, removeP2pRelay, testP2p, LIMITS,
  type P2pOwnRelay, type P2pPublicRelay, type P2pRelayFileContents, type P2pRelayList, type P2pSettingsChange, type P2pSettingsView, type P2pStatus, type P2pTestResult, type P2pThirdParty,
} from '../../api/client.generated'
import { Failed } from '../../api/http'
import { useFormState, useReload } from '../../forms'
import { copyText } from '../../screens/files'
import { useSession } from '../../session'
import { LoadFailed, Row, Section, Spinner, Tick } from '../../ui/parts'
import { why } from '../../words'
import { CopyLine } from './parts'
import { report } from './report'
import './network.css'

type Tone = 'ok' | 'warn' | 'fail' | 'wait' | 'off'
export type Save = (change: P2pSettingsChange, done?: string) => Promise<boolean>

const PICTURE: Record<Tone, () => ReactNode> = {
  ok: () => <IconCheck size={34} />, warn: () => <IconInfo size={34} />, fail: () => <IconClose size={34} />, wait: () => <IconClock size={34} />, off: () => <IconHome size={34} />,
}

export function State({ tone, title, text, children }: { tone: Tone; title: string; text: string; children?: ReactNode }) {
  return (
    <section className={'away-state ' + tone} aria-labelledby="away-state">
      <span className="away-state-mark" aria-hidden="true">{PICTURE[tone]()}</span>
      <div role="status">
        <h2 id="away-state">{title}</h2>
        <p>{text}</p>
      </div>
      {Children.toArray(children).length > 0 && <div className="away-state-do">{children}</div>}
    </section>
  )
}

/** Who is contacted, read before this is turned on. */
function Contacted({ who, accept, setAccept }: { who: P2pThirdParty[]; accept: boolean; setAccept: (v: boolean) => void }) {
  return (
    <>
      <p>{t('Turning this on contacts computers outside your home. These are all of them:')}</p>
      <ul className="net-list">
        {who.map((p) => <li key={p.layer}><b>{p.who}</b><small>{t('They see: {what}', { what: p.sees })}</small></li>)}
      </ul>
      <p className="muted">{t('None of them sees your media, your passwords or what you watch. Each can be turned off separately once this is on.')}</p>
      <Tick checked={accept} onChange={setAccept} title={t('I’ve read who is contacted, and I want this on')} />
    </>
  )
}

export function Off({ view, save, busy }: { view: P2pSettingsView; save: Save; busy: boolean }) {
  const [asking, setAsking] = useState(false)
  const [accept, setAccept] = useState(false)
  const close = () => { setAsking(false); setAccept(false) }
  return (
    <State tone="off" title={t('This server can only be used at home')} text={t('Turn this on, and your own devices reach it from anywhere. Nothing has to be set up on your router.')}>
      <Button variant="primary" size="big" onClick={() => setAsking(true)}>{t('Turn on')}</Button>
      {asking && (
        <Dialog title={t('Use this server away from home?')} onClose={close} actions={<>
          <Button variant="ghost" onClick={close}>{t('Cancel')}</Button>
          <Button variant="primary" busy={busy} disabled={!accept} onClick={() => void save({ enabled: true, accept: true }, t('It’s on')).then((ok) => { if (ok) close() })}>{t('Turn on')}</Button>
        </>}>
          <Contacted who={view.thirdParties} accept={accept} setAccept={setAccept} />
        </Dialog>
      )}
    </State>
  )
}

/** What the state says, in the fewest words: the server's verdict, and which one button goes with it. */
function said(s: P2pStatus | undefined, relays: P2pOwnRelay[]): { tone: Tone; title: string; text: string; next: 'device' | 'relay' | 'check' } {
  const v = s?.verdict
  if (!s || !v) return { tone: 'wait', title: t('Looking…'), text: t('Asking this server how it is doing.'), next: 'check' }
  const text = v.detail
  if (v.state === 'ok') return { tone: 'ok', title: v.title, text, next: 'device' }
  if (v.state === 'wait') return { tone: 'wait', title: v.title, text, next: 'check' }
  return { tone: v.state === 'fail' ? 'fail' : 'warn', title: v.title, text, next: v.state === 'warn' && !relays.length ? 'relay' : 'check' }
}

export function Standing({ view, save, children, toDevice, turnOff, busy }: { view: P2pSettingsView; save: Save; children: ReactNode; toDevice: () => void; turnOff: () => Promise<void>; busy: boolean }) {
  const { http, server } = useSession()
  const status = useReload(() => getP2pStatus(http))
  const relays = useReload(() => listP2pRelays(http))
  const [checking, setChecking] = useState(false)
  const [test, setTest] = useState<P2pTestResult | null>(null)
  const [adding, setAdding] = useState(false)
  const reloads = useRef(() => {})
  reloads.current = () => { status.reload(); relays.reload() }
  const again = useCallback(() => reloads.current(), [])
  useEffect(() => {
    const timer = window.setInterval(() => { if (!document.hidden) again() }, 10000)
    return () => window.clearInterval(timer)
  }, [again])
  const check = async () => {
    setChecking(true); setTest(null)
    try { setTest(await testP2p(http)) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setChecking(false); again() }
  }
  const copy = async () => {
    if (!status.value) return
    const text = report(server?.version ?? '', status.value, relays.value?.relays ?? [], test)
    if (await copyText(text)) toast(t('Copied. It holds no address, name or code.')); else toast(t('This browser didn’t let it be copied.'), { tone: 'danger' })
  }
  const now = said(status.value ?? undefined, relays.value?.relays ?? [])
  if (view.error) Object.assign(now, { tone: 'fail', title: t('It couldn’t start'), text: view.error, next: 'check' })
  const failing = test?.steps.filter((x) => x.state !== 'ok') ?? []
  const todo = status.value?.verdict?.todo ?? []
  const word = checking ? t('Checking…') : t('Check now')
  if (status.failed && !status.value) return <LoadFailed what={t('Away from home')} why={why(status.failed)} retry={status.reload} />
  return (
    <>
      <State tone={checking ? 'wait' : now.tone} title={checking ? t('Trying it the way a phone away from home would') : now.title} text={checking ? t('This takes up to a minute and a half.') : now.text}>
        {now.next === 'device' && <Button variant="primary" size="big" onClick={toDevice}>{t('Connect a device')}</Button>}
        {now.next === 'relay' && <Button variant="primary" size="big" onClick={() => setAdding(true)}>{t('Add a relay')}</Button>}
        <Button variant={now.next === 'check' ? 'primary' : undefined} size="big" busy={checking} onClick={() => void check()}>{word}</Button>
      </State>
      {(test || todo.length > 0) && !checking && (
        <Section title={test && !failing.length ? t('Checked: everything a device needs works') : t('What would help')}>
          <ul className="app-pad net-list">
            {failing.map((x) => <li key={x.name}><b>{x.name}</b><small>{x.detail}</small></li>)}
            {todo.map((x) => <li key={x}>{x}</li>)}
          </ul>
        </Section>
      )}
      {children}
      <Relays needed={now.tone !== 'ok'} list={relays.value ?? undefined} failed={relays.failed} reload={again} add={() => setAdding(true)} view={view} save={save} busy={busy} />
      {adding && <AddRelay who={null} free={relays.value?.public.filter((p) => !relays.value?.relays.some((x) => x.id === p.id))} close={() => setAdding(false)} added={again} />}
      <details className="set-card away-more">
        <summary>{t('Every single thing, for finding a fault')}</summary>
        <ul className="net-list">
          {status.value?.steps.map((c) => <li key={c.id}><b>{c.title}</b><span className={'net-pill ' + c.state}>{checkWord(c.state)}</span><small>{c.detail}</small>{c.next && <small>{c.next}</small>}</li>)}
        </ul>
        <div className="app-actions">
          <Button size="sm" onClick={() => void copy()}>{t('Copy a report')}</Button>
          <Button size="sm" busy={busy} onClick={() => void turnOff()}>{t('Turn off')}</Button>
        </div>
      </details>
    </>
  )
}

const checkWord = (state: string) => state === 'ok' ? t('Working') : state === 'fail' ? t('Problem') : state === 'off' ? t('Off') : state === 'warn' ? t('Check this') : t('Not known yet')
const relayWord = (r: P2pOwnRelay) => r.state === 'ok' ? t('Working') : r.state === 'fail' ? t('Not working') : r.state === 'off' ? t('Off') : t('Connecting…')
const placeOf = (r: P2pOwnRelay) => r.port === 443 ? r.places.join(', ') : r.places.map((p) => (p.includes(':') ? `[${p}]` : p) + ':' + r.port).join(', ')

const MOST = 4
const MOST_BYTES = 128 * 1024
const INSTALL = 'curl -fsSL https://raw.githubusercontent.com/wittywilla/WittyRelay/main/install.sh | sudo sh'

/** What to call a relay: a public one by its name, any other by where it is. */
const nameOf = (r: P2pOwnRelay) => r.public?.name || placeOf(r) || t('A free public relay')
const spent = (r: P2pOwnRelay) => !!r.public && (r.public.introductions || r.public.slowKbps > 0)

const gb = (mb: number) => num(mb / 1000, { maximumFractionDigits: 1 })

/** What a public relay says, in one line: how much of the month is used, or what has become of it. */
function publicSays(r: P2pOwnRelay): string {
  const p = r.public
  if (!p) return ''
  const until = p.until ? date(p.until, { dateStyle: 'medium' }) : ''
  if (p.introductions) return until ? t('It has passed on all it can this month. It passes movies on again from {day}', { day: until }) : t('It has passed on all it can this month')
  if (p.slowKbps > 0) return until ? t('Slow until {day}: this month’s free amount is used up', { day: until }) : t('Slow: this month’s free amount is used up')
  return p.mostMb > 0 ? t('{used} of {most} GB used this month', { used: gb(p.usedMb), most: gb(p.mostMb) }) : ''
}

function Links({ rules, privacy, name }: { rules?: string; privacy?: string; name: string }) {
  if (!rules && !privacy) return null
  return (
    <span className="away-links">
      {rules && <a href={rules} target="_blank" rel="noreferrer" aria-label={t('Rules of {name}', { name })}>{t('Rules')}</a>}
      {privacy && <a href={privacy} target="_blank" rel="noreferrer" aria-label={t('What {name} keeps', { name })}>{t('What it keeps')}</a>}
    </span>
  )
}

function Relays({ needed, list, failed, reload, add, view, save, busy: saving }: { needed: boolean; list?: P2pRelayList; failed: unknown; reload: () => void; add: () => void; view: P2pSettingsView; save: Save; busy: boolean }) {
  const { http } = useSession()
  const [busy, setBusy] = useState('')
  const relays = list?.relays
  const given = relays?.filter((r) => !r.public?.chosen) ?? []
  const carries = relays?.some((r) => r.state === 'ok' && !spent(r))
  const out = relays?.filter(spent) ?? []
  const stuck = out.length > 0 && !carries
  const free = view.settings.publicRelay
  const until = out.map((r) => r.public?.until ?? '').filter(Boolean).sort()[0]
  const back = until ? date(until, { dateStyle: 'medium' }) : ''
  const change = async (r: P2pOwnRelay, run: () => Promise<void>, done: string) => {
    setBusy(r.id)
    try { await run(); toast(done) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(''); reload() }
  }
  const drop = async (r: P2pOwnRelay) => {
    if (!await ask({ title: t('Stop using this relay?'), body: t('Devices on networks that block a direct connection can then only get in through another relay of yours.'), confirm: t('Stop using it'), danger: true })) return
    await change(r, () => removeP2pRelay(http, r.id), t('Removed'))
  }
  return (
    <Section title={t('Relays')} desc={t('A relay helps where a network blocks the direct way, such as at a hotel. It passes the connection on without being able to read it.')}
      actions={!stuck && given.length > 0 && given.length < MOST && <Button size="sm" onClick={add}><IconPlus size={16} />{t('Add a relay')}</Button>}>
      {!relays && (failed ? <LoadFailed what={t('Relays')} why={why(failed)} retry={reload} /> : <Spinner />)}
      {stuck && (
        <div className="inv-warn away-spent" role="status">
          <b>{t('This month’s free amount is used up')}</b>
          <p>{t('Away from home, movies may stop or look poor where the direct way is blocked. A direct connection and everything at home go on as before.')} {back ? t('It is full speed again from {day}. Until then a friend’s relay or one of your own helps.', { day: back }) : t('A friend’s relay or one of your own helps.')}</p>
          <div className="app-actions">
            <Button size="sm" variant="primary" onClick={add}>{t('Add another relay')}</Button>
          </div>
        </div>
      )}
      {relays && !relays.length && (
        <div className="away-empty">
          <p>{needed ? t('You have none.') : t('You have none. At home and on most networks you don’t need one.')}</p>
          <Button onClick={add}><IconPlus size={16} />{t('Add a relay')}</Button>
        </div>
      )}
      {relays?.map((r) => {
        const place = given.indexOf(r)
        const p = r.public
        return (
          <Row key={r.id} label={<span className="away-name"><span className={'away-dot ' + (spent(r) && r.state === 'ok' ? 'wait' : r.state)} aria-hidden="true" /><bdi dir={p ? undefined : 'ltr'}>{nameOf(r)}</bdi></span>}
            desc={<>
              {[!(spent(r) && r.state === 'ok') && relayWord(r), p?.region, p?.chosen && t('Near you'), (r.error || publicSays(r) || r.allows)?.replace(/\.$/, ''), place === 0 && given.length > 1 && t('Used first')].filter(Boolean).join(' · ')}
              {p?.message && <span className="away-message">{t('Its owner says: {text}', { text: p.message })}</span>}
              {p && <Links rules={p.rules} privacy={p.privacy} name={nameOf(r)} />}
            </>}>
            {place > 0 && r.state !== 'fail' && <Button size="sm" disabled={!!busy} onClick={() => void change(r, () => preferP2pRelay(http, r.id), t('It’s used first now'))} aria-label={t('Use {name} first', { name: nameOf(r) })}>{t('Use first')}</Button>}
            {!p?.chosen && <Button size="sm" busy={busy === r.id} onClick={() => void drop(r)} aria-label={t('Stop using {name}', { name: nameOf(r) })}>{t('Remove')}</Button>}
          </Row>
        )
      })}
      {(free || !!list?.public.length) && (
        <Row label={t('Use the free public relay')} desc={t('Your connection goes through a free relay near you when nothing else works. It sees which addresses are connected and how much passes, never what you watch.')}>
          <Switch label={t('Use the free public relay')} checked={free} disabled={saving} onChange={(v) => void save({ publicRelay: v }, v ? t('It’s on') : t('It’s off')).then(reload)} />
        </Row>
      )}
      <Row label={t('The relay in this server')} desc={t('For friends whose servers can’t be reached. Your own devices don’t need it.')}>
        <LinkButton size="sm" to="/settings/relay">{t('Open')}</LinkButton>
      </Row>
    </Section>
  )
}

/** Paste or scan the code; the server tries the relay before it says anything. `who` is said when this turns things on. */
export function AddRelay({ who, free, close, added }: { who: P2pThirdParty[] | null; free?: P2pPublicRelay[]; close: () => void; added: () => void }) {
  const { http } = useSession()
  const [code, setCode] = useState('')
  const [accept, setAccept] = useState(false)
  const [busy, setBusy] = useState(false)
  const [done, setDone] = useState<P2pOwnRelay | null>(null)
  const [scanning, setScanning] = useState(false)
  const [failure, setFailure] = useState('')
  const [file, setFile] = useState('')
  const [password, setPassword] = useState('')
  const [from, setFrom] = useState<P2pRelayFileContents | null>(null)
  const picker = useRef<HTMLInputElement>(null)
  const { form, problems, check } = useFormState<'code' | 'password'>()
  const read = async (bytes: string, words: string) => {
    setBusy(true); setFailure(''); setDone(null)
    try {
      const got = await openP2pRelayFile(http, { file: bytes, filePassword: words || undefined })
      setFrom(got); setCode(got.code); setFile(''); setPassword('')
    } catch (e) {
      if (e instanceof Failed && e.field === '/filePassword') { setFile(bytes); if (words) check({ password: why(e) }) } else { setFile(''); setFailure(why(e)) }
    } finally { setBusy(false) }
  }
  const take = async (f: File | undefined) => {
    if (!f || busy) return
    if (f.size > MOST_BYTES) { setFailure(t('That isn’t a .wittyrelay file.')); return }
    let raw = ''
    for (const b of new Uint8Array(await f.arrayBuffer())) raw += String.fromCharCode(b)
    void read(btoa(raw), '')
  }
  const add = async (text: string) => {
    if (busy || !check(text.trim() ? {} : { code: t('Paste the relay’s code here.') })) return
    setBusy(true); setFailure(''); setDone(null)
    try { setDone(await addP2pRelay(http, { code: text.trim(), accept: accept || undefined })); added() } catch (e) {
      if (!from && e instanceof Failed && e.code === 'invalid') check({ code: why(e) }); else setFailure(why(e))
    } finally { setBusy(false) }
  }
  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (!file) void add(code)
    else if (!busy && check(password.trim() ? {} : { password: t('Type the file’s password.') })) void read(file, password)
  }
  const works = done?.state === 'ok'
  return (
    <Dialog title={works ? t('Your relay works') : t('Add a relay')} onClose={close}>
      {works ? (
        <>
          <State tone="ok" title={t('Connected')} text={done.allows || t('Your devices use it by themselves when a network blocks the direct way.')} />
          <div className="actions"><Button variant="primary" autoFocus onClick={close}>{t('Done')}</Button></div>
        </>
      ) : (
        <form ref={form} className="ui-dialog-form" noValidate onSubmit={submit} onDragOver={(e) => e.preventDefault()} onDrop={(e) => { e.preventDefault(); void take(e.dataTransfer.files[0]) }}>
          {!file && !from && <>
          <p>{t('A friend whose server can be reached makes a code or a file for you: Settings, Relay.')}</p>
          <details className="away-own">
            <summary>{t('Or run a relay of your own')}</summary>
            <p>{t('On a small rented computer with Linux, paste this line. It asks nothing and ends by showing the code.')}</p>
            <CopyLine block value={INSTALL} copyWord={t('Copy the line')} />
            <p className="muted">{t('Many providers have a box for a start-up script: the line works there too. The smallest computer they offer is enough.')}</p>
          </details>
          {!!free?.length && (
            <details className="away-own">
              <summary>{t('Or choose a free public one')}</summary>
              <p className="muted">{t('Run by others for everybody, with a monthly amount for each server. No account is needed.')}</p>
              {free.map((p) => (
                <Row key={p.id} label={<bdi>{p.name}</bdi>} desc={<>{p.region}<Links rules={p.rules} privacy={p.privacy} name={p.name} /></>}>
                  <Button size="sm" disabled={busy || (!!who && !accept)} onClick={() => void add(p.code)} aria-label={t('Use {name}', { name: p.name })}>{t('Use this one')}</Button>
                </Row>
              ))}
            </details>
          )}
          </>}
          <input ref={picker} type="file" accept=".wittyrelay" hidden onChange={(e) => { void take(e.target.files?.[0]); e.target.value = '' }} />
          {from && <p className="inv-warn" role="status">{from.from ? t('This file is from {server}, sent by {person}. Only go on if you know them.', { server: from.server, person: from.from }) : t('This file is from {server}. Only go on if you know whose it is.', { server: from.server })}</p>}
          {file ? (
            <Field label={t('The file’s password')} error={problems.password} hint={t('Whoever sent you the file has it.')}>
              <Input value={password} onChange={(e) => setPassword(e.target.value)} maxLength={LIMITS.P2pRelayFileOpen.filePassword.maxLength} autoComplete="off" autoCapitalize="none" spellCheck={false} dir="ltr" autoFocus />
            </Field>
          ) : from ? null : scanning ? <Scanner found={(text) => { setScanning(false); setCode(text); void add(text) }} close={() => setScanning(false)} /> : (
            <>
              <Field label={t('Relay code')} error={problems.code} hint={t('It begins with wittyrelay: and lets servers use the relay, so treat it like a password.')}>
                <Textarea rows={3} value={code} onChange={(e) => { setCode(e.target.value); setFrom(null) }} maxLength={LIMITS.P2pRelayNew.code.maxLength} spellCheck={false} autoComplete="off" autoCapitalize="none" dir="ltr" autoFocus />
              </Field>
              <div className="away-other">
                <Button size="sm" onClick={() => picker.current?.click()}>{t('Open a file')}</Button>
                {canScan() && <Button size="sm" onClick={() => setScanning(true)}><IconCamera size={18} />{t('Scan it')}</Button>}
              </div>
            </>
          )}
          {who && <Contacted who={who} accept={accept} setAccept={setAccept} />}
          <div role="status">
            {busy && <p>{file ? t('Opening the file…') : t('Trying the relay…')}</p>}
            {done && !works && <p className="error">{done.error || t('The relay hasn’t answered yet. It is kept, and this server goes on trying.')}</p>}
          </div>
          {failure && <div className="error" role="alert">{failure}</div>}
          <div className="actions app-actions">
            <Button variant="ghost" onClick={close}>{done ? t('Close') : t('Cancel')}</Button>
            <Button type="submit" variant="primary" busy={busy} disabled={!file && !!who && !accept}>{file ? t('Open') : done ? t('Try again') : t('Add it')}</Button>
          </div>
        </form>
      )}
    </Dialog>
  )
}

type Detector = { detect: (from: HTMLVideoElement) => Promise<{ rawValue: string }[]> }
const detector = () => (window as unknown as { BarcodeDetector?: new (o: { formats: string[] }) => Detector }).BarcodeDetector
/** Browsers give the camera only to a page that came over HTTPS or from this computer, and not all of them read codes. */
const canScan = () => !!detector() && !!navigator.mediaDevices

function Scanner({ found, close }: { found: (text: string) => void; close: () => void }) {
  const video = useRef<HTMLVideoElement>(null)
  const [problem, setProblem] = useState('')
  const tell = useRef(found)
  tell.current = found
  useEffect(() => {
    let stream: MediaStream | undefined
    let over = false
    let timer = 0
    const Reader = detector()
    const start = async () => {
      if (!Reader) return
      stream = await navigator.mediaDevices.getUserMedia({ video: { facingMode: 'environment' }, audio: false })
      const el = video.current
      if (over || !el) { stream.getTracks().forEach((x) => x.stop()); return }
      el.srcObject = stream
      await el.play()
      const reader = new Reader({ formats: ['qr_code'] })
      const look = async () => {
        if (over) return
        const hit = (await reader.detect(el).catch(() => [])).find((c) => c.rawValue.startsWith('wittyrelay:'))
        if (over) return
        if (hit) tell.current(hit.rawValue); else timer = window.setTimeout(() => void look(), 250)
      }
      void look()
    }
    start().catch(() => { if (!over) setProblem(t('The camera can’t be used here. Paste the code instead.')) })
    return () => { over = true; window.clearTimeout(timer); stream?.getTracks().forEach((x) => x.stop()) }
  }, [])
  return (
    <div className="away-scan">
      {problem ? <p className="error" role="alert">{problem}</p> : <video ref={video} muted playsInline aria-label={t('The camera’s picture')} />}
      <Button size="sm" autoFocus onClick={close}>{t('Paste it instead')}</Button>
    </div>
  )
}
