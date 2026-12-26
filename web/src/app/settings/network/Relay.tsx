// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The relay in this server: whether friends' servers can reach it, the codes that let them in, who uses it now, what it
// may use of the connection, and what happened.
import { useEffect, useRef, useState, type FormEvent } from 'react'
import { date, num, t, tn } from '../../../i18n'
import { QrCode } from '../../../components/QrCode'
import { IconDevices, IconKey, IconNetwork, IconPlus } from '../../../icons'
import { Button, LinkButton } from '../../../ui/Button'
import { Field, Input, Select, Switch } from '../../../ui/Field'
import { ask, Dialog } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import {
  createP2pRelayCode, createP2pRelayCodeFile, getP2pRelay, getP2pRelayCode, getP2pSettings, restartP2pRelay, takeBackP2pRelayCode, updateP2pSettings, LIMITS,
  type P2pRelay, type P2pRelayCode, type P2pRelayFile, type P2pRelayHappened, type P2pSettingsChange,
} from '../../api/client.generated'
import { useFormState, useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, PageHead, Row, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { fileSizeText } from '../../../sizeText'
import { State, Steps, TurnOn } from './AwayFromHome'
import { choicesWith, relaySays, speedWord } from './relayModel'
import { CopyLine, saveBytes } from './parts'
import './network.css'
import { linked } from '../../../ui/linked'

type Shown = { id: string; name: string; code: string }

const AWAY = '/settings/p2p'
const EVERY = 5000

export function RelayPage() {
  const { http } = useSession()
  const relay = useReload(() => getP2pRelay(http))
  const settings = useReload(() => getP2pSettings(http))
  const [busy, setBusy] = useState(false)
  const [turning, setTurning] = useState(false)
  const [making, setMaking] = useState(false)
  const [shown, setShown] = useState<Shown | null>(null)
  const again = useRef(relay.reload)
  again.current = relay.reload
  useEffect(() => {
    const timer = window.setInterval(() => { if (!document.hidden) again.current() }, EVERY)
    return () => window.clearInterval(timer)
  }, [])

  const head = <PageHead title={t('Relay')} desc={t('Let a friend’s server use yours as its way in from outside. Only servers you give a code to can, and yours can’t read what passes.')} />
  const failed = relay.failed || settings.failed
  const r = relay.value, s = settings.value?.settings
  if (!r || !s) return <>{head}{failed ? <LoadFailed what={t('Relay')} why={why(failed)} retry={() => { relay.reload(); settings.reload() }} /> : <Spinner />}</>

  const act = async (run: () => Promise<unknown>, done: string) => {
    setBusy(true)
    try { await run(); toast(done) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false); relay.reload() }
  }
  const save = (change: P2pSettingsChange, done = t('Saved')) => act(async () => {
    const now = await updateP2pSettings(http, change)
    settings.set(now)
    if (now.error) throw new Error(now.error)
  }, done)
  const turn = async (on: boolean) => {
    const cut = r.codes.reduce((n, c) => n + c.used, 0)
    if (!on && !await ask({
      title: t('Turn the relay off?'),
      body: cut
        ? tn('One friend’s server uses it. That server’s devices may no longer get in from outside until you turn it on again. Your own devices don’t need it.', '{count} friends’ servers use it. Their devices may no longer get in from outside until you turn it on again. Your own devices don’t need it.', cut)
        : t('Nobody uses it now. Your own devices don’t need it, so nothing changes for you.'),
      confirm: t('Turn it off'), danger: cut > 0,
    })) return
    await save({ relayOn: on }, on ? t('The relay is on') : t('The relay is off'))
  }
  const saved = async (change: P2pSettingsChange) => { let ok = true; await act(async () => { try { settings.set(await updateP2pSettings(http, change)) } catch (e) { ok = false; throw e } }, t('It’s on')); return ok }
  const says = relaySays(r, s.enabled)
  const live = r.on && s.enabled
  const made = (c: Shown) => { setMaking(false); setShown(c); relay.reload() }

  return (
    <>
      {head}
      <State tone={says.tone} title={says.title} text={says.text} more={<>
        {live && r.reached === 'no' && <OpenPort port={s.port} />}
        {!r.codes.length && r.reached !== 'no' && <How />}
      </>}>
        {live && r.reached === 'no' && !s.layers.portMap && <Button variant="primary" size="big" busy={busy} onClick={() => void save({ layers: { ...s.layers, portMap: true, ipv6: true } }, t('The router is asked'))}>{t('Ask my router to open a port')}</Button>}
        {says.next === 'code' && <Button variant="primary" size="big" onClick={() => setMaking(true)}>{t('Make a code')}</Button>}
        {says.next === 'on' && <Button variant="primary" size="big" busy={busy} onClick={() => void turn(true)}>{t('Turn the relay on')}</Button>}
        {says.next === 'away' && <Button variant="primary" size="big" onClick={() => setTurning(true)}>{t('Turn it on')}</Button>}
      </State>

      <div className="away-cols" data-nav-beside>
      <div>
      {r.codes.length > 0 && <Codes relay={r} make={() => setMaking(true)} show={setShown} reload={relay.reload} />}
      {live && r.codes.length > 0 && (
        <Section title={t('What it may use')} desc={t('So that friends watching through your server don’t slow your own internet down.')}>
          <Row label={t('Most speed, for everyone together')}>
            <Select value={String(s.shareKbps)} disabled={busy} onChange={(e) => void save({ shareKbps: Number(e.target.value) })}
              options={choicesWith([2000, 4000, 8000, 16000, 25000, 50000, 100000, 0], s.shareKbps).map((v) => ({ value: String(v), label: speedWord(v) }))} />
          </Row>
          <Row label={t('Largest picture')} desc={t('Friends’ servers make movies smaller to fit.')}>
            <Select value={String(s.shareMaxHeight)} disabled={busy} onChange={(e) => void save({ shareMaxHeight: Number(e.target.value) })}
              options={choicesWith([480, 720, 1080, 2160, 0], s.shareMaxHeight).map((v) => ({ value: String(v), label: v ? t('{lines}p', { lines: v }) : t('Any size') }))} />
          </Row>
        </Section>
      )}
      </div>
      <div>
      {live && r.codes.length > 0 && <Now relay={r} />}
      {r.happened.length > 0 && <Happened list={r.happened} />}
      {live && (
        <Section title={t('Running it')}>
          <Row label={t('This server’s relay')} desc={t('While nobody has a code it does nothing and lets nobody in.')}>
            <Switch label={t('This server’s relay')} checked={r.on} disabled={busy} onChange={(v) => void turn(v)} />
          </Row>
          <Row label={t('Start it again')} desc={t('Every device connected from outside, yours too, is back within seconds.')}>
            <Button size="sm" busy={busy} onClick={() => void act(() => restartP2pRelay(http), t('It started again'))}>{t('Restart')}</Button>
          </Row>
        </Section>
      )}
      <Section>
        <Row label={t('Is it your own server you can’t reach?')} desc={t('That is set up under Away from home. This page is for helping others.')}>
          <LinkButton size="sm" to={AWAY}>{t('Away from home')}</LinkButton>
        </Row>
      </Section>
      </div>
      </div>
      {turning && settings.value && <TurnOn view={settings.value} save={saved} busy={busy} friends close={() => setTurning(false)} />}
      {making && <MakeCode close={() => setMaking(false)} made={made} />}
      {shown && <ShowCode {...shown} close={() => setShown(null)} />}
    </>
  )
}

/** What helping a friend takes, for whoever hasn't done it before. */
function How() {
  return <Steps steps={[
    { icon: <IconKey size={28} />, title: t('You make a code'), text: t('One for each friend. Send it as text, as a QR code or as a file.') },
    { icon: <IconNetwork size={28} />, title: t('Your friend adds it'), text: t('On their server: Settings, Away from home, Add a relay.') },
    { icon: <IconDevices size={28} />, title: t('Their devices get in'), text: t('Where nothing else works, they come in through yours. You can take the code back any time.') },
  ]} />
}

/** Nobody gets in from outside: the two ways to change that, and when neither helps. */
function OpenPort({ port }: { port: number }) {
  return (
    <div className="away-hints">
      <p><b>{t('The easy way:')}</b> {t('turn on UPnP in your router’s settings, if it has it. The server can then open its port by itself.')}</p>
      <p><b>{t('By hand:')}</b> {t('in the router, forward port {port}, both TCP and UDP, to the computer this server runs on.', { port: String(port) })}</p>
      <p>{t('Some internet providers share one address between many homes. Then neither works, and a relay on a rented computer is the way to help a friend.')}</p>
    </div>
  )
}

function Codes({ relay, make, show, reload }: { relay: P2pRelay; make: () => void; show: (c: Shown) => void; reload: () => void }) {
  const { http } = useSession()
  const [busy, setBusy] = useState('')
  const open = async (c: P2pRelayCode) => {
    setBusy(c.id)
    try { show({ id: c.id, name: c.name, code: (await getP2pRelayCode(http, c.id)).code }) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy('') }
  }
  const back = async (c: P2pRelayCode) => {
    if (!await ask({
      title: t('Take back the code for {name}?', { name: c.name }),
      body: c.used ? t('The servers that came in with it are cut off now, and can’t use your relay any more.') : t('It stops working. No server has used it.'),
      confirm: t('Take it back'), danger: true,
    })) return
    setBusy(c.id)
    try { await takeBackP2pRelayCode(http, c.id); toast(t('Taken back')) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(''); reload() }
  }
  return (
    <Section title={t('Relay codes')} desc={t('One for each friend, so you can take one back without touching the others.')}
      actions={relay.reached === 'yes' && <Button size="sm" variant="primary" onClick={make}><IconPlus size={16} />{t('Make a code')}</Button>}>
      {relay.codes.map((c) => (
        <Row key={c.id} label={<bdi>{c.name}</bdi>} desc={[
          c.used >= c.most ? tn('Used by its server', 'Used by all {count} servers it was for', c.most) : c.used ? t('Used by {used} of {most} servers', { used: c.used, most: c.most }) : t('Not used yet'),
          t('Made {day}', { day: date(c.madeAt, { dateStyle: 'medium' }) }),
        ].join(' · ')}>
          <Button size="sm" busy={busy === c.id} disabled={relay.reached === 'off'} onClick={() => void open(c)} aria-label={t('Show the code for {name}', { name: c.name })}>{t('Show')}</Button>
          <Button size="sm" disabled={busy === c.id} onClick={() => void back(c)} aria-label={t('Take back the code for {name}?', { name: c.name })}>{t('Take back')}</Button>
        </Row>
      ))}
    </Section>
  )
}

function Now({ relay }: { relay: P2pRelay }) {
  return (
    <Section title={t('Using it now')}>
      <dl className="away-figures">
        <div><dt>{t('Devices through it')}</dt><dd>{num(relay.circuits)}</dd></div>
        <div><dt>{t('Speed now')}</dt><dd>{relay.bps >= 1000 ? speedWord(Math.round(relay.bps / 1000)) : '–'}</dd></div>
        <div><dt>{t('Passed on since it started')}</dt><dd>{relay.bytes ? fileSizeText(relay.bytes) : '–'}</dd></div>
      </dl>
      {!relay.servers.length && <p className="set-prose">{t('No friend’s server is connected to it at the moment.')}</p>}
      {relay.servers.map((g) => (
        <Row key={g.id} label={<bdi>{g.name || t('A server without a name')}</bdi>} desc={[
          g.circuits ? tn('One device through it', '{count} devices through it', g.circuits) : t('Connected, and nobody is using it'),
          g.bytes ? fileSizeText(g.bytes) : '',
          g.name ? '' : t('ID ends in {ending}', { ending: g.id.slice(-8) }),
        ].filter(Boolean).join(' · ')} />
      ))}
    </Section>
  )
}

const FEW = 6
const happened = (refused: string) => !refused ? t('{name} was let in')
  : refused === 'key' ? t('{name} was turned away: its code was taken back, was already used, or never was one of yours')
    : refused === 'full' ? t('{name} was turned away: the relay holds as many servers as it can')
      : refused === 'busy' ? t('{name} was turned away: it asked too often') : t('{name} was turned away: what it sent couldn’t be read')

function Happened({ list }: { list: P2pRelayHappened[] }) {
  const [all, setAll] = useState(false)
  return (
    <Section title={t('What happened')} desc={t('Since the relay started.')}>
      <ul className="app-pad net-list away-log">
        {(all ? list : list.slice(0, FEW)).map((h, i) => (
          <li key={h.at + h.server + i}>
            <span>{linked(happened(h.refused ?? ''), { name: <bdi><b>{h.name || t('A server without a name')}</b></bdi> })}</span>
            <small>{date(h.at, { dateStyle: 'medium', timeStyle: 'short' })}{h.name ? '' : ' · ' + t('ID ends in {ending}', { ending: h.server.slice(-8) })}</small>
          </li>
        ))}
      </ul>
      {!all && list.length > FEW && <div className="app-pad"><Button size="sm" onClick={() => setAll(true)}>{t('Show all')}</Button></div>}
    </Section>
  )
}

function MakeCode({ close, made }: { close: () => void; made: (c: Shown) => void }) {
  const { http } = useSession()
  const [name, setName] = useState('')
  const [servers, setServers] = useState('1')
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const { form, problems, check } = useFormState<'name'>()
  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (busy || !check(name.trim() ? {} : { name: t('Say who it is for.') })) return
    setBusy(true); setFailure('')
    try { made({ name: name.trim(), ...await createP2pRelayCode(http, { name: name.trim(), servers: Number(servers) }) }) } catch (err) { setFailure(why(err)); setBusy(false) }
  }
  return (
    <Dialog title={t('Make a relay code')} size="sm" onClose={close}>
      <form ref={form} className="ui-dialog-form" noValidate onSubmit={(e) => void submit(e)}>
        <Field label={t('Who is it for?')} error={problems.name} hint={t('Only you see this.')}>
          <Input value={name} onChange={(e) => setName(e.target.value)} maxLength={LIMITS.P2pRelayCodeNew.name.maxLength} autoComplete="off" autoFocus />
        </Field>
        <Field label={t('How many servers may use it?')}>
          <Select value={servers} onChange={(e) => setServers(e.target.value)} options={[1, 2, 3, 5, 10, 20].map((n) => ({ value: String(n), label: tn('One server', '{count} servers', n) }))} />
        </Field>
        {failure && <div className="error" role="alert">{failure}</div>}
        <div className="actions app-actions">
          <Button variant="ghost" onClick={close}>{t('Cancel')}</Button>
          <Button type="submit" variant="primary" busy={busy}>{t('Make the code')}</Button>
        </div>
      </form>
    </Dialog>
  )
}

function ShowCode({ id, name, code, close }: Shown & { close: () => void }) {
  const { http } = useSession()
  const [file, setFile] = useState<P2pRelayFile | null>(null)
  const [busy, setBusy] = useState(false)
  const save = async () => {
    setBusy(true)
    try { const made = file ?? await createP2pRelayCodeFile(http, id); saveBytes(made.file, made.fileName); setFile(made) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  return (
    <Dialog title={t('The code for {name}', { name })} onClose={close} actions={<Button variant="primary" autoFocus onClick={close}>{t('Done')}</Button>}>
      <div className="away-code">
        {file ? <p>{t('On your friend’s server: Settings, Away from home, Add a relay, Open a file.')}</p> : <>
          <p>{t('On your friend’s server: Settings, Away from home, Add a relay. Scan this there, or paste the code.')}</p>
          <div className="app-qr"><QrCode text={code} label={t('QR code of the relay code')} /></div>
          <CopyLine value={code} block />
          <p>{t('Send it only to them: whoever has it can use your relay until you take it back.')}</p>
        </>}
        <div className="inv-secret">
          <p>{file ? t('The file’s password. It is shown only now:') : t('Or save it as a file. A password is made for it.')}</p>
          {file && <CopyLine value={file.filePassword} block copyWord={t('Copy the password')} />}
          {file && <p className="inv-warn">{t('Send the password another way than the file, for example by phone. Don’t put both in one message.')}</p>}
          <Button busy={busy} onClick={() => void save()}>{file ? t('Save it again') : t('Save as a file')}</Button>
        </div>
      </div>
    </Dialog>
  )
}
