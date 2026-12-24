// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Private connections: reaching the server away from home with nothing set up on the router. Off until the owner turns
// it on, after reading who is contacted. Adults connect devices and see their own; administrators set it up.
import { useEffect, useState, type FormEvent } from 'react'
import { date, t, tn } from '../../../i18n'
import { QrCode } from '../../../components/QrCode'
import { Button } from '../../../ui/Button'
import { Field, Input, Select, Switch, Textarea } from '../../../ui/Field'
import { ask } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import {
  checkP2p, checkP2pRelay, createP2pInvite, getP2p, getP2pSettings, getP2pStatus, joinP2p, listAccounts, listP2pAttempts, listP2pDevices,
  removeP2pDevice, rotateP2p, testP2p, updateP2pSettings,
  type P2pDevice, type P2pInvite, type P2pLayers, type P2pRelayCheckResult, type P2pSettingsChange, type P2pSettingsView,
} from '../../api/client.generated'
import { useFormState, useReload } from '../../forms'
import { useMe, useSession } from '../../session'
import { LoadFailed, PageHead, Row, Section, Spinner, Tick } from '../../ui/parts'
import { why } from '../../words'
import { countIn, needsPassword } from './model'
import { CopyLine, OwnerDialog, type OwnerAsk } from './parts'
import './network.css'

export function PrivateConnections() {
  const me = useMe()
  return (
    <>
      <PageHead title={t('Private connections')} desc={t('Reach this server away from home with nothing set up on your router. What passes between your device and the server is encrypted to a key only this server holds.')} />
      {me.role === 'admin' ? <Owner /> : <Everyone />}
    </>
  )
}

function Everyone() {
  const { http } = useSession()
  const me = useMe()
  const { value, failed, reload } = useReload(() => getP2p(http))
  if (failed && !value) return <LoadFailed what={t('Private connections')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  return (
    <>
      {!value.enabled && <Section><p className="set-prose">{t('Private connections are off. An administrator can turn them on.')}</p></Section>}
      {value.enabled && me.role === 'adult' && <Connect />}
      <Devices />
    </>
  )
}

function Owner() {
  const { http } = useSession()
  const { value: view, failed, reload, set } = useReload(() => getP2pSettings(http))
  const [busy, setBusy] = useState(false)
  const [accept, setAccept] = useState(false)
  if (failed && !view) return <LoadFailed what={t('Private connections')} why={why(failed)} retry={reload} />
  if (!view) return <Spinner />
  const save = async (change: P2pSettingsChange, done?: string) => {
    setBusy(true)
    try {
      const now = await updateP2pSettings(http, change)
      set(now)
      if (now.error) toast(now.error, { tone: 'danger' }); else if (done) toast(done)
      return true
    } catch (e) { toast(why(e), { tone: 'danger' }); return false } finally { setBusy(false) }
  }
  if (!view.settings.enabled) {
    return (
      <>
        <Section title={t('Off')} desc={t('Turning it on contacts computers outside your home, which nothing else does unasked. These are all of them:')}>
          <ul className="app-pad net-list">
            {view.thirdParties.map((p) => <li key={p.layer}><b>{p.who}</b><small>{t('They see: {what}', { what: p.sees })}</small></li>)}
          </ul>
          <p className="app-pad muted">{t('None of them sees your media, your passwords or what you watch. Each can be turned off separately once this is on.')}</p>
          <div className="app-pad ui-dialog-form">
            <Tick checked={accept} onChange={setAccept} title={t('I’ve read who is contacted, and I want this on')} />
            <div><Button variant="primary" busy={busy} disabled={!accept} onClick={() => void save({ enabled: true, accept: true }, t('Private connections are on'))}>{t('Turn on private connections')}</Button></div>
          </div>
        </Section>
        <Devices />
      </>
    )
  }
  return (
    <>
      <Status view={view} turnOff={async () => {
        if (await ask({ title: t('Turn private connections off?'), body: t('Devices away from home that connect this way are cut off.'), confirm: t('Turn off') })) await save({ enabled: false }, t('Private connections are off'))
      }} busy={busy} />
      <Connect />
      <Devices />
      <Options view={view} save={save} busy={busy} />
      <Relays view={view} save={save} busy={busy} />
      <Identity view={view} set={set} />
      <Attempts />
    </>
  )
}

const checkWord = (state: string) => state === 'ok' ? t('Working') : state === 'fail' ? t('Problem') : state === 'off' ? t('Off') : state === 'warn' ? t('Check this') : t('Not known yet')
type Line = { key: string; title: string; state: string; detail: string; next?: string }
type Verdict = { title: string; detail: string; todo: string[] }

function Lines({ lines }: { lines: Line[] }) {
  return (
    <ul className="app-pad net-list">
      {lines.map((c) => <li key={c.key}><b>{c.title}</b><span className="net-pill">{checkWord(c.state)}</span><small>{c.detail}</small>{c.next && <small>{c.next}</small>}</li>)}
    </ul>
  )
}

function VerdictText({ v }: { v: Verdict }) {
  return (
    <div className="app-pad" role="status">
      <p><b>{v.title}</b></p>
      <p>{v.detail}</p>
      {v.todo.length > 0 && <ul>{v.todo.map((x) => <li key={x}>{x}</li>)}</ul>}
    </div>
  )
}

function Status({ view, turnOff, busy }: { view: P2pSettingsView; turnOff: () => Promise<void>; busy: boolean }) {
  const { http } = useSession()
  const status = useReload(() => getP2pStatus(http))
  const [running, setRunning] = useState<'' | 'test' | 'check'>('')
  const [result, setResult] = useState<{ lines: Line[]; verdict?: Verdict } | null>(null)
  const { reload } = status
  useEffect(() => {
    const timer = window.setInterval(() => { if (!document.hidden) reload() }, 10000)
    return () => window.clearInterval(timer)
  }, [reload])
  const test = async () => {
    setRunning('test'); setResult(null)
    try {
      const r = await testP2p(http)
      setResult({ lines: r.steps.map((s) => ({ key: s.name, title: s.name, state: s.state, detail: s.detail })), verdict: r.verdict })
      reload()
    } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setRunning('') }
  }
  const check = async () => {
    setRunning('check'); setResult(null)
    try {
      const r = await checkP2p(http)
      setResult({ lines: r.checks.map((c) => ({ key: c.id, title: c.title, state: c.state, detail: c.detail, next: c.next })), verdict: r.verdict })
    } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setRunning('') }
  }
  const s = status.value
  const verdict = result?.verdict ?? s?.verdict
  return (
    <Section title={t('On')} actions={<Button size="sm" busy={busy} onClick={() => void turnOff()}>{t('Turn off')}</Button>}>
      {view.error && <div className="app-pad error" role="alert">{view.error}</div>}
      {verdict && <VerdictText v={verdict} />}
      <div className="app-pad app-actions">
        <Button variant="primary" busy={running === 'test'} disabled={!view.running || !!running} onClick={() => void test()}>{running === 'test' ? t('Testing… (up to a minute and a half)') : t('Test my connection')}</Button>
        <Button busy={running === 'check'} disabled={!!running} onClick={() => void check()}>{t('Check each thing')}</Button>
      </div>
      <div role="status">{result && <Lines lines={result.lines} />}</div>
      {status.failed && !s ? <LoadFailed what={t('How it is doing')} why={why(status.failed)} retry={reload} />
        : s && s.steps.length > 0 && <details className="app-pad"><summary>{t('Each way of connecting')}</summary><Lines lines={s.steps.map((c) => ({ key: c.id, title: c.title, state: c.state, detail: c.detail, next: c.next }))} /></details>}
    </Section>
  )
}

// Show an invite for a device to scan, or type in the code a device with no camera shows.
function Connect() {
  const { http } = useSession()
  const me = useMe()
  const accounts = useReload(() => listAccounts(http))
  const [as, setAs] = useState('')
  const [invite, setInvite] = useState<P2pInvite | null>(null)
  const [code, setCode] = useState('')
  const [busy, setBusy] = useState(false)
  const [owner, setOwner] = useState<OwnerAsk | null>(null)
  const [done, setDone] = useState('')
  const { form, problems, check } = useFormState<'code'>()
  const others = (accounts.value?.accounts ?? []).filter((a) => a.role === 'kids' || a.role === 'guest')
  // The invite leaves the screen when it has run out.
  useEffect(() => {
    if (!invite) return
    const timer = window.setTimeout(() => setInvite(null), invite.expiresInSec * 1000)
    return () => window.clearTimeout(timer)
  }, [invite])

  const guarded = async (action: string, run: (password?: string, twoFactorCode?: string) => Promise<void>) => {
    if (needsPassword(me.role, as)) {
      setOwner({ title: t('Connect a device as you?'), body: t('The device will be signed in as you, an administrator. Only connect a device of your own.'), action, run })
      return
    }
    setBusy(true)
    try { await run() } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  const show = () => { setDone(''); void guarded(t('Show the code'), async (password, twoFactorCode) => { setInvite(await createP2pInvite(http, { userId: as || undefined, password, twoFactorCode })) }) }
  const join = (e: FormEvent) => {
    e.preventDefault()
    setDone('')
    if (busy || !check(code.trim() ? {} : { code: t('Type the code the device shows.') })) return
    void guarded(t('Connect it'), async (password, twoFactorCode) => {
      await joinP2p(http, { code: code.trim(), userId: as || undefined, password, twoFactorCode })
      setCode('')
      setDone(t('The server is waiting for the device.'))
    })
  }
  return (
    <Section title={t('Connect a device')} desc={t('One device, once, for fifteen minutes.')}>
      {others.length > 0 && (
        <Row label={t('Sign it in as')}>
          <Select value={as} onChange={(e) => { setAs(e.target.value); setInvite(null) }} options={[{ value: '', label: t('Me, {name}', { name: me.displayName || me.name }) }, ...others.map((a) => ({ value: a.id, label: a.displayName || a.name }))]} />
        </Row>
      )}
      <Row label={t('Show a QR code')} desc={t('Scan it with the other device, at home or away.')}>
        <Button size="sm" busy={busy} onClick={show}>{t('Show the code')}</Button>
      </Row>
      {invite && (
        <div className="app-pad">
          <div className="app-qr"><QrCode text={invite.link} label={t('QR code to connect a device')} /></div>
          <p>{t('Or send the device this link. Treat it like a password until it’s used.')}</p>
          <CopyLine value={invite.link} />
          <p className="muted" role="status">{t('The device should show a server ID ending in {ending}.', { ending: invite.idEnding })}</p>
          <Button size="sm" onClick={() => setInvite(null)}>{t('Done')}</Button>
        </div>
      )}
      <form ref={form} className="set-row stack" noValidate onSubmit={join}>
        <Field label={t('Code shown by a device with no camera')} error={problems.code}><Input value={code} onChange={(e) => setCode(e.target.value)} maxLength={40} autoCapitalize="characters" autoComplete="off" spellCheck={false} dir="ltr" /></Field>
        <div className="app-actions"><Button type="submit" busy={busy}>{t('Connect it')}</Button></div>
      </form>
      {done && <p className="app-pad" role="status">{done}</p>}
      {owner && <OwnerDialog ask={owner} close={() => setOwner(null)} />}
    </Section>
  )
}

const pathWord = (p: string) => p === 'local' ? t('at home') : p === 'direct' ? t('directly') : p === 'relayed' ? t('through a relay') : p
// The whole of how a device is connected now; empty when there is no connection to speak of.
const pathLine = (p: string) => p === 'trying' ? t('Trying to connect') : p && p !== 'offline' ? t('Connected {how}', { how: pathWord(p) }) : ''
const PAGE = 20

function Devices() {
  const { http } = useSession()
  const me = useMe()
  const all = me.role === 'admin'
  const { value, failed, reload } = useReload(() => listP2pDevices(http, all ? { all: true } : undefined))
  const [shown, setShown] = useState(PAGE)
  if (failed && !value) return <LoadFailed what={t('Devices')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  const remove = async (d: P2pDevice) => {
    if (!await ask({ title: t('Remove {name}?', { name: d.name }), body: t('It can’t connect away from home any more, and is cut off now. It stays signed in, so it still works at home; sign it out to stop that too.'), confirm: t('Remove'), danger: true })) return
    try { await removeP2pDevice(http, d.id); toast(t('Removed')); reload() } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <Section title={t('Devices that may connect')} actions={<Button size="sm" onClick={reload}>{t('Refresh')}</Button>}>
      {!value.devices.length && <p className="set-prose">{t('No device is on the list.')}</p>}
      {value.devices.slice(0, shown).map((d) => (
        <Row key={d.id} label={d.account && !d.mine ? `${d.account}: ${d.name}` : d.name}
          desc={[
            pathLine(d.path ?? '') || (d.connected ? t('Connected') : d.pending ? t('Not connected yet') : d.lastSeen ? t('Last used {time}', { time: date(d.lastSeen, { dateStyle: 'medium', timeStyle: 'short' }) }) : t('Not connected')),
            d.why, d.platform,
          ].filter(Boolean).join(' · ')}>
          <Button size="sm" onClick={() => void remove(d)} aria-label={t('Remove {name}?', { name: d.name })}>{t('Remove')}</Button>
        </Row>
      ))}
      {value.devices.length > shown && <div className="app-pad"><Button size="sm" onClick={() => setShown(shown + PAGE)}>{t('Show more')}</Button></div>}
    </Section>
  )
}

type OwnerProps = { view: P2pSettingsView; save: (c: P2pSettingsChange, done?: string) => Promise<boolean>; busy: boolean }

function Options({ view, save, busy }: OwnerProps) {
  const s = view.settings
  const listed = async (devicesOnly: boolean) => {
    if (devicesOnly) { await save({ devicesOnly: true }, t('Only paired devices can connect')); return }
    if (!await ask({ title: t('Let any device reach the sign-in page?'), body: t('Anyone who gets hold of this server’s connection ID could then reach its sign-in page and try passwords. Paired devices only is safer, and is all the apps need.'), confirm: t('Let any device try'), danger: true })) return
    await save({ devicesOnly: false, accept: true }, t('Any device with the ID can reach the sign-in page'))
  }
  const layers: [keyof P2pLayers, string, string][] = [
    ['dht', t('Public address book'), t('So devices can find this server. It learns the server’s ID and IP address.')],
    ['relay', t('Public relays'), t('They may pass connections when a direct one isn’t possible.')],
    ['holePunch', t('Make relayed connections direct'), t('Arranged through a relay, so it needs relays on.')],
    ['portMap', t('Ask the router to forward the port'), ''],
    ['ipv6', t('Ask the router to let IPv6 in'), ''],
  ]
  return (
    <Section title={t('How devices connect')}>
      <Row label={t('Only paired devices can connect')} desc={t('Off, anyone who has the connection ID reaches the sign-in page.')}>
        <Switch label={t('Only paired devices can connect')} checked={s.devicesOnly} disabled={busy} onChange={(v) => void listed(v)} />
      </Row>
      {layers.map(([k, name, about]) => (
        <Row key={k} label={name} desc={about || undefined}>
          <Switch label={name} checked={s.layers[k]} disabled={busy || (k === 'holePunch' && !s.layers.relay)} onChange={(v) => void save({ layers: { ...s.layers, [k]: v } }, t('Saved'))} />
        </Row>
      ))}
      <Row label={t('Help other servers')} desc={t('Offer this server as a relay while it can be reached from outside.')}>
        <Switch label={t('Help other servers')} checked={s.relayForOthers} disabled={busy} onChange={(v) => void save({ relayForOthers: v }, t('Saved'))} />
      </Row>
      <Numbers key={JSON.stringify([s.relayKbps, s.shareKbps, s.shareMaxHeight])} view={view} save={save} busy={busy} />
    </Section>
  )
}

// 0 is no limit; the server's own bounds otherwise.
const bounded = (text: string, min: number, max: number) => text.trim() === '0' ? 0 : countIn(text, min, max)

function Numbers({ view, save, busy }: OwnerProps) {
  const s = view.settings
  const [through, setThrough] = useState(String(s.relayKbps))
  const [share, setShare] = useState(String(s.shareKbps))
  const [height, setHeight] = useState(String(s.shareMaxHeight))
  const { form, problems, check } = useFormState<'through' | 'share' | 'height'>()
  const submit = async (e: FormEvent) => {
    e.preventDefault()
    const relayKbps = bounded(through, 250, 1000000), shareKbps = bounded(share, 500, 1000000), shareMaxHeight = bounded(height, 144, 4320)
    if (busy || !check({
      ...(relayKbps === undefined ? { through: t('0, or 250 to 1000000.') } : {}),
      ...(shareKbps === undefined ? { share: t('0, or 500 to 1000000.') } : {}),
      ...(shareMaxHeight === undefined ? { height: t('0, or 144 to 4320.') } : {}),
    })) return
    await save({ relayKbps, shareKbps, shareMaxHeight }, t('Saved'))
  }
  return (
    <form ref={form} className="app-pad ui-dialog-form" noValidate onSubmit={(e) => void submit(e)}>
      <Field label={t('Most sent through a relay, in kilobits a second')} error={problems.through} hint={t('0 is no limit.')}><Input inputMode="numeric" value={through} onChange={(e) => setThrough(e.target.value)} /></Field>
      <Field label={t('Most lent to others as a relay, in kilobits a second')} error={problems.share} hint={t('0 is no limit.')}><Input inputMode="numeric" value={share} onChange={(e) => setShare(e.target.value)} /></Field>
      <Field label={t('Picture size through this server’s relay, in lines')} error={problems.height} hint={t('0 is any.')}><Input inputMode="numeric" value={height} onChange={(e) => setHeight(e.target.value)} /></Field>
      <div><Button type="submit" busy={busy}>{t('Save')}</Button></div>
    </form>
  )
}

function Relays({ view, save, busy }: OwnerProps) {
  const { http } = useSession()
  const s = view.settings
  const [addr, setAddr] = useState('')
  const [key, setKey] = useState('')
  const [checked, setChecked] = useState<(P2pRelayCheckResult & { addr: string }) | null>(null)
  const [checking, setChecking] = useState(false)
  const [others, setOthers] = useState<string | null>(null)
  // An empty key keeps the one saved for the same address.
  const kept = s.ownRelays.map((r) => ({ addr: r.addr }))
  const run = async () => {
    setChecking(true); setChecked(null)
    try { setChecked({ addr, ...await checkP2pRelay(http, { addr: addr.trim() }) }) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setChecking(false) }
  }
  const use = async () => {
    if (await save({ ownRelays: [...kept, { addr: addr.trim(), key: key.trim() || undefined }] }, t('Saved'))) { setAddr(''); setKey(''); setChecked(null) }
  }
  const drop = async (address: string) => {
    if (!await ask({ title: t('Stop using this relay?'), body: t('Devices that can’t connect directly then have no relay of yours to carry their connection.'), confirm: t('Stop using it') })) return
    await save({ ownRelays: kept.filter((r) => r.addr !== address) }, t('Removed'))
  }
  return (
    <Section title={t('Relays of your own')} desc={t('For networks that block direct connections. A relay carries the connection without being able to read it.')}>
      {s.ownRelays.map((r) => (
        <Row key={r.addr} label={<code dir="ltr">{r.addr}</code>} desc={r.hasKey ? t('An access key is saved.') : undefined}>
          <Button size="sm" busy={busy} onClick={() => void drop(r.addr)} aria-label={t('Stop using {name}', { name: r.addr })}>{t('Remove')}</Button>
        </Row>
      ))}
      <p className="app-pad muted">{t('A hosted relay that needs no setup is not available yet.')}</p>
      {s.ownRelays.length < 4 && (
        <form className="app-pad ui-dialog-form" noValidate onSubmit={(e) => { e.preventDefault(); if (addr.trim() && !checking) void run() }}>
          <Field label={t('A WittyRelay’s address')}><Input value={addr} onChange={(e) => { setAddr(e.target.value); setChecked(null) }} maxLength={300} spellCheck={false} autoComplete="off" dir="ltr" /></Field>
          <Field label={t('Access key (if the relay needs one)')}><Input type="password" value={key} onChange={(e) => setKey(e.target.value)} maxLength={200} autoComplete="off" /></Field>
          <div className="app-actions">
            <Button type="submit" busy={checking} disabled={!addr.trim()}>{t('Check')}</Button>
            <Button variant="primary" busy={busy} disabled={!(checked?.ok && checked.addr === addr)} onClick={() => void use()}>{t('Use this relay')}</Button>
          </div>
          <div role="status">
            {checked && (checked.ok ? <p>{t('It answered. It allows: {limits}', { limits: checked.allows ?? '' })}</p> : <p>{checked.error}{checked.allows && ` ${t('It allows: {limits}', { limits: checked.allows })}`}</p>)}
          </div>
        </form>
      )}
      <form className="app-pad ui-dialog-form" noValidate onSubmit={(e) => { e.preventDefault(); if (others !== null && !busy) void save({ staticRelays: others.split('\n').map((x) => x.trim()).filter(Boolean) }, t('Saved')).then((ok) => { if (ok) setOthers(null) }) }}>
        <Field label={t('Other relays to use first')} hint={t('One address per line, up to eight, each ending in /p2p/ and the relay’s ID.')}><Textarea rows={3} value={others ?? s.staticRelays.join('\n')} onChange={(e) => setOthers(e.target.value)} spellCheck={false} dir="ltr" /></Field>
        <div><Button type="submit" busy={busy} disabled={others === null}>{t('Save')}</Button></div>
      </form>
    </Section>
  )
}

function Identity({ view, set }: { view: P2pSettingsView; set: (v: P2pSettingsView) => void }) {
  const { http } = useSession()
  const [owner, setOwner] = useState<OwnerAsk | null>(null)
  const rotate = () => setOwner({
    title: t('Give this server a new connection ID?'),
    body: t('Use this if the ID has got to someone it shouldn’t have. Every open invite ends, and every device has to learn the new ID before it can connect from away again.'),
    action: t('Make a new ID'),
    run: async (password, code) => { set(await rotateP2p(http, { password, code })); toast(t('This server has a new connection ID')) },
  })
  return (
    <Section title={t('This server’s connection ID')} desc={t('What apps dial. It isn’t a password.')}>
      <div className="app-pad">
        {view.serverId ? <CopyLine value={view.serverId} /> : <p className="muted">{t('No ID yet.')}</p>}
        <p className="muted">{t('Port {port}, used for UDP and TCP.', { port: view.settings.port })}</p>
        <Button size="sm" onClick={rotate}>{t('Make a new ID…')}</Button>
      </div>
      {owner && <OwnerDialog ask={owner} close={() => setOwner(null)} />}
    </Section>
  )
}

function Attempts() {
  const [open, setOpen] = useState(false)
  return (
    <Section title={t('Recent tries')} desc={t('Devices that tried to connect from away, and where each failed.')}>
      {open ? <AttemptList /> : <div className="app-pad"><Button size="sm" onClick={() => setOpen(true)}>{t('Show recent tries')}</Button></div>}
    </Section>
  )
}

function AttemptList() {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => listP2pAttempts(http))
  const [shown, setShown] = useState(PAGE)
  if (failed && !value) return <LoadFailed what={t('Recent tries')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  return (
    <>
      {!value.attempts.length && <p className="set-prose">{t('No device has tried yet.')}</p>}
      <ul className="app-pad net-list">
        {value.attempts.slice(0, shown).map((a) => (
          <li key={a.at + a.device + a.kind}>
            <b>{a.name || a.short}</b><span className="net-pill">{a.ok ? t('Connected') : t('Failed')}</span>
            <small>{[date(a.at, { dateStyle: 'medium', timeStyle: 'short' }), a.listed ? '' : t('Not on the list'), a.title, a.reason, a.count > 1 ? tn('One try', '{count} tries', a.count) : ''].filter(Boolean).join(' · ')}</small>
          </li>
        ))}
      </ul>
      {value.attempts.length > shown && <div className="app-pad"><Button size="sm" onClick={() => setShown(shown + PAGE)}>{t('Show more')}</Button></div>}
    </>
  )
}
