// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Away from home: reaching the server with nothing set up on the router. Off until the owner turns
// it on, after reading who is contacted. Adults connect devices and see their own; administrators set it up.
import { useEffect, useState, type FormEvent } from 'react'
import { date, t, tn } from '../../../i18n'
import { QrCode } from '../../../components/QrCode'
import { Button } from '../../../ui/Button'
import { Field, Input, Select, Switch, Textarea } from '../../../ui/Field'
import { ask, Dialog } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import {
  createP2pInvite, getP2p, getP2pSettings, joinP2p, listAccounts, listP2pAttempts, listP2pDevices,
  removeP2pDevice, rotateP2p, updateP2pSettings,
  type P2pDevice, type P2pInvite, type P2pLayers, type P2pSettingsChange, type P2pSettingsView,
} from '../../api/client.generated'
import { useFormState, useReload } from '../../forms'
import { useMe, useSession } from '../../session'
import { LoadFailed, PageHead, Row, Section, Spinner, Tick } from '../../ui/parts'
import { why } from '../../words'
import { Off, Standing } from './AwayFromHome'
import { FileDialog, FileRules, InvitationList, useInvitations, Waiting, type Invitations } from './Invitations'
import { countIn, needsPassword } from './model'
import { CopyLine, OwnerDialog, type OwnerAsk } from './parts'
import './network.css'

export function PrivateConnections() {
  const me = useMe()
  return (
    <>
      <PageHead title={t('Away from home')} desc={t('Use this server from anywhere. Only your own devices get in, and nobody in between can read what passes.')} />
      {me.role === 'admin' ? <Owner /> : <Everyone />}
    </>
  )
}

function Everyone() {
  const { http } = useSession()
  const me = useMe()
  const { value, failed, reload } = useReload(() => getP2p(http))
  if (failed && !value) return <LoadFailed what={t('Away from home')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  return (
    <>
      {!value.enabled && <Section><p className="set-prose">{t('This server can only be used at home. An administrator can change that.')}</p></Section>}
      {value.enabled && me.role === 'adult' && <AdultWays />}
      <Devices />
    </>
  )
}

function Owner() {
  const { http } = useSession()
  const { value: view, failed, reload, set } = useReload(() => getP2pSettings(http))
  const list = useInvitations()
  const [busy, setBusy] = useState(false)
  if (failed && !view) return <LoadFailed what={t('Away from home')} why={why(failed)} retry={reload} />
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
  if (!view.settings.enabled) return <><Off view={view} save={save} busy={busy} /><Devices /></>
  return (
    <>
      <Waiting list={list} />
      <Standing view={view} save={save} toDevice={() => { const el = document.getElementById('connect'); el?.scrollIntoView({ block: 'start' }); el?.querySelector('button')?.focus() }} turnOff={async () => {
        if (await ask({ title: t('Turn this off?'), body: t('Devices away from home are cut off. At home nothing changes.'), confirm: t('Turn off'), danger: true })) await save({ enabled: false }, t('It’s off'))
      }} busy={busy}>
        <Ways list={list} />
        <Devices />
      </Standing>
      <Attempts />
      <details className="set-card away-more">
        <summary>{t('More choices')}</summary>
        <Options view={view} save={save} busy={busy} />
        <FileRules files={view.settings.inviteFiles} asks={view.settings.inviteAsks} busy={busy} save={(c) => void save(c, t('Saved'))} />
        <OtherRelays view={view} save={save} busy={busy} />
        <Identity view={view} set={set} />
      </details>
    </>
  )
}

// The ways to invite, and the invitations there are.
function Ways({ list }: { list: Invitations }) {
  return <><Connect made={list.reload} /><InvitationList list={list} /></>
}

function AdultWays() {
  const list = useInvitations()
  return <><Waiting list={list} /><Ways list={list} /></>
}

// Show an invite for a device to scan, or type in the code a device with no camera shows.
function Connect({ made }: { made: () => void }) {
  const { http } = useSession()
  const me = useMe()
  const accounts = useReload(() => listAccounts(http))
  const [as, setAs] = useState('')
  const [invite, setInvite] = useState<P2pInvite | null>(null)
  const [code, setCode] = useState('')
  const [busy, setBusy] = useState(false)
  const [owner, setOwner] = useState<OwnerAsk | null>(null)
  const [done, setDone] = useState('')
  const [file, setFile] = useState(false)
  const { form, problems, check } = useFormState<'code'>()
  const mine = t('Me, {name}', { name: me.displayName || me.name })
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
  const show = () => { setDone(''); void guarded(t('Show the code'), async (password, twoFactorCode) => { setInvite(await createP2pInvite(http, { userId: as || undefined, password, twoFactorCode })); made() }) }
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
    <Section id="connect" title={t('Connect a device')} desc={t('A code or a link is for one device, for fifteen minutes. A file can last longer.')}>
      {others.length > 0 && (
        <Row label={t('Sign it in as')}>
          <Select value={as} onChange={(e) => { setAs(e.target.value); setInvite(null) }} options={[{ value: '', label: mine }, ...others.map((a) => ({ value: a.id, label: a.displayName || a.name }))]} />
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
      <Row label={t('Make a file')} desc={t('To send to someone, or to put on a USB stick for a TV.')}>
        <Button size="sm" onClick={() => setFile(true)}>{t('Make a file…')}</Button>
      </Row>
      <form ref={form} className="set-row stack" noValidate onSubmit={join}>
        <Field label={t('Code shown by a device with no camera')} error={problems.code}><Input value={code} onChange={(e) => setCode(e.target.value)} maxLength={40} autoCapitalize="characters" autoComplete="off" spellCheck={false} dir="ltr" /></Field>
        <div className="app-actions"><Button type="submit" busy={busy}>{t('Connect it')}</Button></div>
      </form>
      {done && <p className="app-pad" role="status">{done}</p>}
      {file && <FileDialog as={as} asName={others.find((a) => a.id === as)?.displayName || others.find((a) => a.id === as)?.name || me.displayName || me.name} close={() => { setFile(false); made() }} />}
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
  const [going, setGoing] = useState<P2pDevice | null>(null)
  if (failed && !value) return <LoadFailed what={t('Devices')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  return (
    <Section title={t('Devices that may connect')} actions={<Button size="sm" onClick={reload}>{t('Refresh')}</Button>}>
      {!value.devices.length && <p className="set-prose">{t('No device is on the list.')}</p>}
      {value.devices.slice(0, shown).map((d) => (
        <Row key={d.id} label={d.account && !d.mine ? `${d.account}: ${d.name}` : d.name}
          desc={[
            pathLine(d.path ?? '') || (d.connected ? t('Connected') : d.pending ? t('Not connected yet') : d.lastSeen ? t('Last used {time}', { time: date(d.lastSeen, { dateStyle: 'medium', timeStyle: 'short' }) }) : t('Not connected')),
            d.why, d.platform,
          ].filter(Boolean).join(' · ')}>
          <Button size="sm" onClick={() => setGoing(d)} aria-label={t('Remove {name}?', { name: d.name })}>{t('Remove')}</Button>
        </Row>
      ))}
      {value.devices.length > shown && <div className="app-pad"><Button size="sm" onClick={() => setShown(shown + PAGE)}>{t('Show more')}</Button></div>}
      {going && <RemoveDevice device={going} close={() => { setGoing(null); reload() }} />}
    </Section>
  )
}

function RemoveDevice({ device: d, close }: { device: P2pDevice; close: () => void }) {
  const { http } = useSession()
  const [added, setAdded] = useState(false)
  const [busy, setBusy] = useState(false)
  const remove = async () => {
    setBusy(true)
    try { await removeP2pDevice(http, d.id, { added }); toast(t('Removed')); close() } catch (e) { toast(why(e), { tone: 'danger' }); setBusy(false) }
  }
  return (
    <Dialog alert size="sm" title={t('Remove {name}?', { name: d.name })} onClose={close}
      description={t('It is cut off and signed out now. To use it away from home again it needs a new invitation.')}
      actions={<><Button variant="ghost" autoFocus onClick={close}>{t('Cancel')}</Button><Button variant="danger" busy={busy} onClick={() => void remove()}>{t('Remove')}</Button></>}>
      <Tick checked={added} onChange={setAdded} title={t('It was lost, stolen or not mine')} text={t('Also removes every device it let in, and takes back the invitations made on it.')} />
    </Dialog>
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
    ['relay', t('Relays'), t('Public ones introduce a device to this server. Your own pass a connection on when a direct one isn’t possible.')],
    ['holePunch', t('Make a direct way through both routers'), t('Arranged through a relay, so it needs relays on.')],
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
      <Numbers key={s.relayKbps} view={view} save={save} busy={busy} />
    </Section>
  )
}

// 0 is no limit; the server's own bounds otherwise.
const bounded = (text: string, min: number, max: number) => text.trim() === '0' ? 0 : countIn(text, min, max)

function Numbers({ view, save, busy }: OwnerProps) {
  const s = view.settings
  const [through, setThrough] = useState(String(s.relayKbps))
  const { form, problems, check } = useFormState<'through'>()
  const submit = async (e: FormEvent) => {
    e.preventDefault()
    const relayKbps = bounded(through, 250, 1000000)
    if (busy || !check(relayKbps === undefined ? { through: t('0, or 250 to 1000000.') } : {})) return
    await save({ relayKbps }, t('Saved'))
  }
  return (
    <form ref={form} className="app-pad ui-dialog-form" noValidate onSubmit={(e) => void submit(e)}>
      <Field label={t('Most sent through a relay, in kilobits a second')} error={problems.through} hint={t('0 is no limit.')}><Input inputMode="numeric" value={through} onChange={(e) => setThrough(e.target.value)} /></Field>
      <div><Button type="submit" busy={busy}>{t('Save')}</Button></div>
    </form>
  )
}

// Someone else's relays, or public ones, by address.
function OtherRelays({ view, save, busy }: OwnerProps) {
  const [others, setOthers] = useState<string | null>(null)
  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (others === null || busy) return
    if (await save({ staticRelays: others.split('\n').map((x) => x.trim()).filter(Boolean) }, t('Saved'))) setOthers(null)
  }
  return (
    <Section title={t('Other relays to use first')}>
      <form className="app-pad ui-dialog-form" noValidate onSubmit={(e) => void submit(e)}>
        <Field label={t('Their addresses')} hint={t('One address per line, up to eight, each ending in /p2p/ and the relay’s ID.')}><Textarea rows={3} value={others ?? view.settings.staticRelays.join('\n')} onChange={(e) => setOthers(e.target.value)} spellCheck={false} dir="ltr" /></Field>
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
