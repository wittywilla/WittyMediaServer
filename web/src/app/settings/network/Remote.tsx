// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Remote access: how it stands in the server's own words, who can connect, the chosen way in set up step by step, a
// test from outside, and the limits for watching away from home.
import { useEffect, useState, type FormEvent, type ReactNode } from 'react'
import { Link } from 'react-router-dom'
import { date, t, tn } from '../../../i18n'
import { QrCode } from '../../../components/QrCode'
import { Button, btnClass } from '../../../ui/Button'
import { Segmented } from '../../../ui/Choice'
import { Field, Input, Select, Switch } from '../../../ui/Field'
import { ask, Dialog } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import {
  changeRemote, checkRemote, endPlainSessions, getRemote, lookForRouter, obtainCertificate, startRemoteTest,
  type RemoteChange, type RemoteRouter, type RemoteStep, type RemoteView,
} from '../../api/client.generated'
import { useFormState, useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, PageHead, Row, Section, Spinner, Tick } from '../../ui/parts'
import { why } from '../../words'
import { goodPublicUrl, plainAwayChange, planFor, portOf, proves, whoCan, type Ask, type Who } from './model'
import { CopyLine } from './parts'
import './network.css'

type Save = (change: RemoteChange, done?: string) => Promise<boolean>
type Props = { view: RemoteView; save: Save; busy: boolean }

export function RemoteSettingsPage() {
  const { http } = useSession()
  const { value: view, failed, reload, set } = useReload(() => getRemote(http))
  const [busy, setBusy] = useState(false)
  // While a test waits or a certificate is being asked for, the page looks more often; only while it can be seen.
  const live = !!view?.https.obtaining || (!!view?.test && !proves(view.test.hit) && Date.parse(view.test.expiresAt) > Date.now())
  useEffect(() => {
    const timer = window.setInterval(() => { if (!document.hidden) reload() }, live ? 3000 : 15000)
    return () => window.clearInterval(timer)
  }, [live, reload])

  const head = <PageHead title={t('Remote access')} desc={t('Reach this server from your other devices, at home or away.')} />
  if (failed && !view) return <>{head}<LoadFailed what={t('Remote access')} why={why(failed)} retry={reload} /></>
  if (!view) return <>{head}<Spinner /></>

  const save: Save = async (change, done) => {
    setBusy(true)
    try {
      const now = await changeRemote(http, change)
      set(now)
      if (now.error) toast(now.error, { tone: 'danger' })
      else if (done) toast(now.ended ? `${done} ${tn('One device was signed out.', '{count} devices were signed out.', now.ended)}` : done)
      return true
    } catch (e) { toast(why(e), { tone: 'danger' }); return false } finally { setBusy(false) }
  }
  const who = whoCan(view.settings, view.forced)
  const props = { view, save, busy }
  return (
    <>
      {head}
      <Standing view={view} />
      <Section title={t('Connect a device')}>
        <Row label={t('Sign in a phone, TV or computer')} desc={t('With a code or a QR code.')}>
          <Link className={btnClass(undefined, 'sm')} to="/away">{t('Connect a device')}</Link>
        </Row>
        <Row label={t('Away from home')} desc={t('Away from home with nothing to set up on your router: connection ID, invites and paired devices.')}>
          <Link className={btnClass(undefined, 'sm')} to="/settings/p2p">{t('Open')}</Link>
        </Row>
        <Row label={t('Sign-in protection')} desc={t('Signed-in devices, two-step sign-in and waiting after wrong passwords.')}>
          <Link className={btnClass(undefined, 'sm')} to="/settings/security">{t('Open')}</Link>
        </Row>
      </Section>
      <Chooser {...props} who={who} />
      {who === 'private' && <PrivateSteps {...props} />}
      {who === 'internet' && <InternetSteps {...props} reload={reload} set={set} />}
      {(who !== 'home' || view.settings.allowPlainAway) && <PlainAway {...props} set={set} />}
      {who !== 'home' && <ConnectionTest view={view} reload={reload} />}
      {who !== 'home' && <Limits key={JSON.stringify([view.settings.maxHeight, view.settings.maxBitrate, view.settings.homeNets, view.settings.awayNets])} {...props} />}
    </>
  )
}

const levelWord = (level: string) => level === 'good' ? t('Working') : level === 'fault' ? t('Problem') : t('Not confirmed yet')
const stateWord = (state: string) => state === 'ok' ? t('Working') : state === 'problem' || state === 'fail' ? t('Problem') : state === 'warn' ? t('Check this') : t('Not confirmed yet')
const connectedFrom = (place: string, address: string) => place === 'machine' ? t('You are connected on this computer, from {address}.', { address })
  : place === 'home' ? t('You are connected on your home network, from {address}.', { address })
    : place === 'vpn' ? t('You are connected through your VPN, from {address}.', { address }) : t('You are connected from the internet, from {address}.', { address })
const visitFrom = (place: string) => place === 'machine' ? t('The visit came from this computer, so it proves nothing about away. Turn off Wi-Fi on the phone and open the address again.')
  : place === 'home' ? t('The visit came from your home network, so it proves nothing about away. Turn off Wi-Fi on the phone and open the address again.')
    : place === 'vpn' ? t('The visit came through your VPN, so it proves nothing about away. Turn off Wi-Fi on the phone and open the address again.')
      : t('The visit came from the internet, so it proves nothing about away. Turn off Wi-Fi on the phone and open the address again.')

function Standing({ view }: { view: RemoteView }) {
  const s = view.standing
  return (
    <Section title={s.subject} desc={s.summary}>
      <div className="app-pad" role="status">
        <p><b>{levelWord(s.level)}</b></p>
        <ul><li>{s.home}</li><li>{s.away}</li></ul>
        <p className="muted">{s.checked}</p>
        {view.plainSessions > 0 && <p>{tn('One device is signed in without encryption.', '{count} devices are signed in without encryption.', view.plainSessions)}</p>}
      </div>
      {s.warning && <div className="app-pad error" role="alert">{s.warning}</div>}
      {view.error && <div className="app-pad error" role="alert">{view.error}</div>}
      {view.notices.length > 0 && (
        <ul className="app-pad net-list">
          {view.notices.map((n, i) => (
            <li key={i}>{n.level === 'warn' && <b>{t('Warning:')} </b>}{n.text}{n.link?.startsWith('/') && !n.link.startsWith('//') && <> <Link to={n.link}>{t('Go there')}</Link></>}</li>
          ))}
        </ul>
      )}
      <ul className="app-pad net-list" aria-label={t('Addresses')}>
        {view.routes.map((r) => (
          <li key={r.kind + r.label}>
            <b>{r.label}</b><span className="net-pill">{stateWord(r.state)}</span>
            {r.urls.map((u) => <div key={u}><CopyLine value={u} /></div>)}
            {r.detail && <small>{r.detail}</small>}
          </li>
        ))}
      </ul>
      <p className="app-pad muted">{connectedFrom(view.you.place, view.you.ip)}</p>
    </Section>
  )
}

const QUESTIONS: Record<Ask, () => Parameters<typeof ask>[0]> = {
  cutsYou: () => ({ title: t('Choose home network only while you’re away from home?'), body: t('You’re connected from outside your home, so this cuts your connection too. You can only choose something else again from home.'), confirm: t('Home network only'), danger: true }),
  closesHttps: () => ({ title: t('Close the HTTPS port as well?'), body: t('A private network doesn’t need it. This turns off HTTPS and automatic port mapping. Also delete any port forward you made on your router.'), confirm: t('Close it and use a private network') }),
  opensInternet: () => ({ title: t('Let devices away from home in, through the internet?'), body: t('As soon as a way in is set up, anyone with the address can reach the sign-in page. First give every adult account a long, unique password, and turn on two-step sign-in.'), confirm: t('Choose it'), danger: true }),
}

// Chosen by pressing, never by passing over with the arrows: moving through the page must not let the internet in.
function Chooser({ view, save, busy, who }: Props & { who: Who }) {
  const away = view.you.place !== 'machine' && view.you.place !== 'home'
  const choose = async (next: Who) => {
    if (busy) return
    const plan = planFor(next, view.settings, view.forced, away)
    if (!plan) return
    for (const a of plan.asks) if (!await ask(QUESTIONS[a]())) return
    await save(plan.change, t('Saved'))
  }
  const rows: [Who, string, string][] = [
    ['home', t('Home network only'), view.forced ? t('Not possible here: remote access is turned on where the server is started.') : t('Connections from outside your home are refused.')],
    ['private', t('Home and away, through a private network'), t('A VPN app on your devices. No port is opened on your router.')],
    ['internet', t('Home and away, through the internet'), t('A port on your router, a reverse proxy or a rented server.')],
  ]
  return (
    <Section title={t('Who can connect')}>
      <div className="app-pad net-choices" role="group" aria-label={t('Who can connect')}>
        {rows.map(([id, name, text]) => (
          <button key={id} type="button" className="net-choice" aria-pressed={who === id} disabled={busy || (id === 'home' && view.forced)} onClick={() => void choose(id)}>
            <b>{name}</b><span className="muted">{text}</span>
          </button>
        ))}
      </div>
    </Section>
  )
}

const VPN_SITES = { Tailscale: 'https://tailscale.com/download', NetBird: 'https://netbird.io/download' }

function PrivateSteps({ view, save, busy }: Props) {
  const name = view.settings.method === 'netbird' ? 'NetBird' : 'Tailscale'
  const found = view.vpns.filter((v) => v.kind === name || v.kind === 'VPN')
  return (
    <Section title={t('Set up the private network')}>
      <div className="app-pad">
        <Segmented label={t('Private network app')} value={name} onChange={(v) => { if (!busy) void save({ method: v === 'NetBird' ? 'netbird' : 'tailscale' }) }}
          options={[{ value: 'Tailscale', label: 'Tailscale' }, { value: 'NetBird', label: 'NetBird' }]} />
        <ol>
          <li>{t('On this computer, install {name} and sign in.', { name })} <a href={VPN_SITES[name]} target="_blank" rel="noreferrer">{t('Get {name}', { name })}</a>{found.length > 0 && <> {t('Found: this computer is {address}.', { address: found[0].ip })}</>}</li>
          <li>{t('Install {name} on your phone or laptop too, and sign in with the same account.', { name })}</li>
          <li>{t('Keep it switched on there, and open this address:')} <code dir="ltr">{`http://${found[0]?.ip ?? '…'}:${view.homePort}`}</code></li>
        </ol>
        <p className="muted">{t('The private network is a separate service that isn’t part of this server. Devices on it count as away from home: they get the limits below and need a password.')}</p>
      </div>
    </Section>
  )
}

function InternetSteps({ view, save, busy, reload, set }: Props & { reload: () => void; set: (v: RemoteView) => void }) {
  const method = view.settings.method === 'proxy' || view.settings.method === 'vps' ? view.settings.method : 'router'
  return (
    <>
      <Section title={t('Way in from the internet')}>
        <div className="app-pad">
          <p><b>{t('With this choice your sign-in page is on the internet.')}</b> {t('Use long, unique passwords and two-step sign-in, and keep this server updated. Never forward port {port}: it’s the unencrypted door, for home only.', { port: view.homePort })}</p>
          <Segmented label={t('Way in from the internet')} value={method} onChange={(v) => { if (!busy) void save({ method: v }) }}
            options={[{ value: 'router', label: t('A port on your router') }, { value: 'proxy', label: t('A reverse proxy you already run') }, { value: 'vps', label: t('A rented server (VPS)') }]} />
          <p className="muted">{method === 'router' ? t('Works from any device, with no app to install. It needs HTTPS and strong passwords.')
            : method === 'proxy' ? t('Your proxy handles HTTPS in front of this server.')
            : t('A small server on the internet passes visitors to your home over a private network, so no port opens at home.')}</p>
        </div>
      </Section>
      {method === 'router' ? <>
        <Certificate key={JSON.stringify([view.settings.httpsMode, view.settings.domain, view.settings.email, view.settings.acceptTerms, view.settings.certFile, view.settings.keyFile, view.settings.httpsPort])} view={view} save={save} busy={busy} set={set} />
        <Router view={view} save={save} busy={busy} reload={reload} />
      </> : <Proxy key={method + view.settings.publicUrl + view.settings.trustedProxies} view={view} save={save} busy={busy} vps={method === 'vps'} />}
    </>
  )
}

function Certificate({ view, save, busy, set }: Props & { set: (v: RemoteView) => void }) {
  const { http } = useSession()
  const s = view.settings
  const h = view.https
  const [mode, setMode] = useState(s.httpsMode)
  const [domain, setDomain] = useState(s.domain)
  const [email, setEmail] = useState(s.email)
  const [agree, setAgree] = useState(s.acceptTerms)
  const [certFile, setCert] = useState(s.certFile)
  const [keyFile, setKey] = useState(s.keyFile)
  const [port, setPort] = useState(String(s.httpsPort || ''))
  const { form, problems, check } = useFormState<'domain' | 'agree' | 'certFile' | 'keyFile' | 'port'>()
  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (busy) return
    const found: Partial<Record<'domain' | 'agree' | 'certFile' | 'keyFile' | 'port', string>> = {}
    if (mode === 'acme' && !domain.trim()) found.domain = t('Type your domain name.')
    if (mode === 'acme' && !agree) found.agree = t('The certificate needs the agreement accepted.')
    if (mode === 'cert' && !certFile.trim()) found.certFile = t('Type the full path of the certificate.')
    if (mode === 'cert' && !keyFile.trim()) found.keyFile = t('Type the full path of the key.')
    if (portOf(port) === undefined) found.port = t('A port is a number from 1 to 65535.')
    if (!check(found)) return
    if (mode === 'off' && s.httpsMode !== 'off' && !await ask({ title: t('Close the HTTPS port?'), body: t('Devices away from home can no longer connect through it.'), confirm: t('Close it'), danger: true })) return
    await save({ httpsMode: mode, domain: domain.trim(), email: email.trim(), acceptTerms: agree, certFile: certFile.trim(), keyFile: keyFile.trim(), httpsPort: portOf(port), ...(mode === 'off' ? { portMapping: false } : {}) }, t('Saved'))
  }
  const obtain = async () => {
    try { set(await obtainCertificate(http)); toast(t('Asking for the certificate…')) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const c = h.certificate
  return (
    <Section title={t('Certificate')} desc={t('Encrypts passwords and video on the way.')}>
      <form ref={form} className="app-pad ui-dialog-form" noValidate onSubmit={(e) => void submit(e)}>
        <Segmented label={t('Certificate')} value={mode} onChange={setMode} options={[{ value: 'off', label: t('Off') }, { value: 'acme', label: t('Free, fetched by itself') }, { value: 'cert', label: t('My own certificate') }]} />
        {mode === 'acme' && <>
          <Field label={t('Your domain name')} required error={problems.domain}><Input value={domain} onChange={(e) => setDomain(e.target.value)} maxLength={253} placeholder="media.example.com" autoCapitalize="none" spellCheck={false} dir="ltr" /></Field>
          <Field label={t('Email for expiry notices (optional)')}><Input type="email" value={email} onChange={(e) => setEmail(e.target.value)} maxLength={254} /></Field>
          <Tick checked={agree} onChange={setAgree} title={t('I accept the certificate service’s subscriber agreement')} text={t('The certificate comes from Let’s Encrypt, a free non-profit service. It learns your domain name and email, and your domain name is listed publicly. To prove the domain is yours, it connects to your outside port 443, which must already lead here.')} />
          <p><a href="https://letsencrypt.org/repository/" target="_blank" rel="noreferrer">{t('Read the agreement')}</a></p>
          {problems.agree && <div className="error" role="alert">{problems.agree}</div>}
        </>}
        {mode === 'cert' && <>
          <Field label={t('Certificate file (full path)')} required error={problems.certFile} hint={t('When the files are renewed, the server picks up the new ones within a minute.')}><Input value={certFile} onChange={(e) => setCert(e.target.value)} maxLength={1000} spellCheck={false} dir="ltr" /></Field>
          <Field label={t('Private key file (full path)')} required error={problems.keyFile}><Input value={keyFile} onChange={(e) => setKey(e.target.value)} maxLength={1000} spellCheck={false} dir="ltr" /></Field>
        </>}
        {mode !== 'off' && <Field label={t('HTTPS port on this computer')} error={problems.port} hint={t('Empty is the usual 9443.')}><Input inputMode="numeric" value={port} onChange={(e) => setPort(e.target.value)} maxLength={5} /></Field>}
        <div className="app-actions">
          <Button type="submit" variant="primary" busy={busy}>{t('Save')}</Button>
          {s.httpsMode === 'acme' && h.running && <Button busy={h.obtaining} onClick={() => void obtain()}>{h.obtaining ? t('Asking for the certificate…') : t('Get the certificate now')}</Button>}
        </div>
        <div role="status">
          {h.running && <p>{t('HTTPS port {port} is open.', { port: h.port })}</p>}
          {h.running && (c
            ? <p>{c.selfSigned && <b>{t('This certificate is self-signed, so browsers will warn about it.')} </b>}{t('Certificate for {names} from {issuer}, until {date}.', { names: c.names.join(', '), issuer: c.issuer, date: date(c.expiresAt) })} {c.daysLeft < 0 ? t('It has ended.') : tn('One day left.', '{count} days left.', c.daysLeft)}</p>
            : <p>{t('No certificate yet.')}</p>)}
        </div>
        {h.error && <div className="error" role="alert">{h.error}</div>}
      </form>
    </Section>
  )
}

function Router({ view, save, busy, reload }: Props & { reload: () => void }) {
  const { http } = useSession()
  const s = view.settings
  const m = view.mapping
  const [looking, setLooking] = useState(false)
  const [found, setFound] = useState<RemoteRouter | undefined>()
  const [outside, setOutside] = useState(String(s.externalPort || ''))
  const [problem, setProblem] = useState('')
  const probe = found ?? view.router
  const look = async () => {
    setLooking(true)
    try { setFound(await lookForRouter(http)); reload() } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setLooking(false) }
  }
  const savePort = async (e: FormEvent) => {
    e.preventDefault()
    const n = portOf(outside)
    if (n === undefined) { setProblem(t('A port is a number from 1 to 65535.')); return }
    setProblem('')
    await save({ externalPort: n }, t('Saved'))
  }
  return (
    <Section title={t('Your router')} desc={t('Give your home a name (a dynamic DNS name or a domain of your own), then forward outside port {outside} (TCP) on your router to this computer, port {port}. Forward only this port.', { outside: s.externalPort || 443, port: view.https.port || s.httpsPort || 9443 })}>
      <form className="set-row stack" noValidate onSubmit={(e) => void savePort(e)}>
        <Field label={t('Port people use from outside')} error={problem} hint={t('Empty is the usual 443.')}><Input inputMode="numeric" value={outside} onChange={(e) => setOutside(e.target.value)} maxLength={5} /></Field>
        <div className="app-actions"><Button type="submit" busy={busy}>{t('Save')}</Button></div>
      </form>
      <Row label={t('Check my router')} desc={t('Asks the router on your home network what it can do. Changes nothing on it.')}>
        <Button size="sm" busy={looking} onClick={() => void look()}>{looking ? t('Looking…') : t('Check my router')}</Button>
      </Row>
      {probe && (
        <div className="app-pad" role="status">
          {!probe.found ? <p>{probe.error || t('No router answered.')}</p>
            : probe.shared ? <p><b>{t('Port forwarding can’t work like this.')}</b> {t('Your router’s outside address, {address}, is not on the public internet: your provider shares addresses, or there’s a second router in front. Use a private network, or ask your provider for a public address.', { address: probe.externalIp ?? '' })}</p>
            : <p>{t('Your router answers ({protocol}). Its outside address is {address}.', { protocol: probe.protocol ?? '', address: probe.externalIp ?? '' })}</p>}
        </div>
      )}
      <Row label={t('Do this automatically')} desc={s.httpsMode === 'off' ? t('Needs HTTPS turned on first.') : t('Ask the router to open only the HTTPS port, and close it again when this is turned off or the server stops. Some routers don’t offer this.')}>
        <Switch label={t('Automatic port mapping')} checked={s.portMapping} disabled={busy || s.httpsMode === 'off'} onChange={(v) => void save({ portMapping: v })} />
      </Row>
      {m.on && (
        <div className="app-pad" role="status">
          <p>{!m.working ? m.error || t('Asking the router…')
            : m.externalIp ? t('The port is open on your router ({protocol}), at {address}.', { protocol: m.protocol ?? '', address: m.externalIp })
            : t('The port is open on your router ({protocol}).', { protocol: m.protocol ?? '' })}</p>
          {m.shared && <p><b>{t('That address is shared with others, so the internet still can’t reach it.')}</b></p>}
        </div>
      )}
    </Section>
  )
}

function Proxy({ view, save, busy, vps }: Props & { vps: boolean }) {
  const s = view.settings
  const [url, setUrl] = useState(s.publicUrl)
  const [proxies, setProxies] = useState(s.trustedProxies)
  const { form, problems, check } = useFormState<'url'>()
  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (busy || !check(goodPublicUrl(url) ? {} : { url: t('The address starts with https://.') })) return
    await save({ publicUrl: url.trim(), trustedProxies: proxies.trim() }, t('Saved'))
  }
  const target = `${vps ? view.vpns[0]?.ip ?? '…' : '127.0.0.1'}:${view.homePort}`
  return (
    <Section title={vps ? t('Your rented server') : t('Your reverse proxy')}>
      <div className="app-pad">
        <ol>
          {vps && <li>{t('Rent a small server, point your domain name at it, and connect it to this computer with a private network.')}</li>}
          <li>{t('Run a reverse proxy with HTTPS that passes visitors on to {target}, with the X-Forwarded-For and X-Forwarded-Proto headers and no limit on the size of requests.', { target })}</li>
          <li>{t('Tell this server about it below, then run the connection test.')}</li>
        </ol>
      </div>
      <form ref={form} className="app-pad ui-dialog-form" noValidate onSubmit={(e) => void submit(e)}>
        <Field label={t('The outside address')} error={problems.url}><Input value={url} onChange={(e) => setUrl(e.target.value)} maxLength={300} placeholder="https://media.example.com" autoCapitalize="none" spellCheck={false} dir="ltr" /></Field>
        <Field label={t('The proxy’s address, as this server sees it')} hint={vps ? t('The rented server’s address on your private network. Forwarded addresses are believed from these machines only.') : t('Forwarded addresses are believed from these machines only. Separate several with commas.')}>
          <Input value={proxies} onChange={(e) => setProxies(e.target.value)} maxLength={2000} placeholder="127.0.0.1" spellCheck={false} dir="ltr" />
        </Field>
        <div className="app-actions"><Button type="submit" variant="primary" busy={busy}>{t('Save')}</Button></div>
      </form>
    </Section>
  )
}

function PlainAway({ view, save, busy, set }: Props & { set: (v: RemoteView) => void }) {
  const { http } = useSession()
  const on = view.settings.allowPlainAway
  const [asking, setAsking] = useState(false)
  const [accept, setAccept] = useState(false)
  const n = view.plainSessions
  const turn = async (v: boolean) => {
    if (v) { setAccept(false); setAsking(true); return }
    if (n > 0 && !await ask({ title: t('Refuse unencrypted connections away from home again?'), body: tn('One device signed in without encryption, so it is signed out too.', '{count} devices signed in without encryption, so they are signed out too.', n), confirm: t('Refuse them and sign out') })) return
    await save(plainAwayChange(false, false)!, t('Unencrypted connections away from home are refused again.'))
  }
  const allow = async () => {
    const change = plainAwayChange(true, accept)
    // The server asks for the password again, by itself.
    if (change && await save(change, t('Unencrypted connections away from home are allowed.'))) setAsking(false)
  }
  const endAll = async () => {
    if (!await ask({ title: t('Sign out every device that signed in without encryption?'), body: t('They have to sign in again.'), confirm: t('Sign them out'), danger: true })) return
    try {
      const { ended } = await endPlainSessions(http)
      toast(tn('One device signed out', '{count} devices signed out', ended))
      set(await getRemote(http))
    } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <Section title={t('Unencrypted connections away from home')} desc={t('This server refuses unencrypted connections from the internet, so passwords can’t be read on the way. Leave this off unless you reach it through a tunnel of your own that it can’t recognize.')}>
      <Row label={t('Allow unencrypted connections away from home')} desc={on ? t('On. Sign-ins made this way last a day at most.') : t('Off. Connections from the internet must use HTTPS.')}>
        <Switch label={t('Allow unencrypted connections away from home')} checked={on} disabled={busy} onChange={(v) => void turn(v)} />
      </Row>
      {n > 0 && <div className="app-pad"><Button size="sm" onClick={() => void endAll()}>{tn('Sign out the device that signed in unencrypted', 'Sign out the {count} devices that signed in unencrypted', n)}</Button></div>}
      {asking && (
        <Dialog alert size="sm" title={t('Allow unencrypted connections away from home?')} onClose={() => setAsking(false)}
          actions={<><Button variant="ghost" onClick={() => setAsking(false)}>{t('Cancel')}</Button><Button variant="danger" busy={busy} disabled={!accept} onClick={() => void allow()}>{t('Allow them')}</Button></>}>
          <p>{t('Anyone on the way can then read passwords and see what is watched.')}</p>
          <Tick checked={accept} onChange={setAccept} title={t('I understand and accept that risk')} />
        </Dialog>
      )}
    </Section>
  )
}

function ConnectionTest({ view, reload }: { view: RemoteView; reload: () => void }) {
  const { http } = useSession()
  const [address, setAddress] = useState('')
  const [steps, setSteps] = useState<RemoteStep[] | null>(null)
  const [busy, setBusy] = useState<'' | 'check' | 'test'>('')
  const chosen = view.addresses.includes(address) ? address : view.addresses[0] ?? ''
  const test = view.test && Date.parse(view.test.expiresAt) > Date.now() ? view.test : undefined
  const run = async () => {
    setBusy('check'); setSteps(null)
    try { setSteps((await checkRemote(http)).steps) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy('') }
  }
  const start = async () => {
    setBusy('test')
    try { await startRemoteTest(http, { address: chosen }); reload() } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy('') }
  }
  const hit = test?.hit
  let result: ReactNode = t('Waiting for the visit…')
  if (hit && proves(hit)) result = <b>{t('It works: a device outside your home reached this server.')}</b>
  else if (hit) result = visitFrom(hit.place)
  return (
    <Section title={t('Connection test')}>
      <Row label={t('Checklist from inside')} desc={t('Looks at the outside address, the domain name, the HTTPS port and whether the address answers.')}>
        <Button size="sm" busy={busy === 'check'} onClick={() => void run()}>{t('Run the check')}</Button>
      </Row>
      {steps && (
        <ul className="app-pad net-list" role="status">
          {steps.map((c) => <li key={c.name}><b>{c.name}</b><span className="net-pill">{stateWord(c.state)}</span><small>{c.detail}</small></li>)}
        </ul>
      )}
      <Row label={t('Test from outside')} desc={t('Open a one-time address with a phone on mobile data. Only that proves it works away from home.')}>
        {view.addresses.length
          ? <><Select aria-label={t('Address to test')} value={chosen} onChange={(e) => setAddress(e.target.value)} options={view.addresses.map((a) => ({ value: a, label: a }))} />
            <Button size="sm" busy={busy === 'test'} onClick={() => void start()}>{t('Start a test')}</Button></>
          : <span className="muted">{t('There is no outside address to try yet.')}</span>}
      </Row>
      {test && (
        <div className="app-pad">
          {!proves(hit) && <>
            <CopyLine value={test.url} />
            <div className="app-qr"><QrCode text={test.url} label={t('QR code of the test address')} /></div>
            <p className="muted">{t('The address works until {time}.', { time: date(test.expiresAt, { timeStyle: 'short' }) })}</p>
          </>}
          <p role="status">{result}</p>
        </div>
      )}
      {view.lastProof && <p className="app-pad muted">{t('Last proven from outside: {time}.', { time: date(view.lastProof.at, { dateStyle: 'medium', timeStyle: 'short' }) })}</p>}
    </Section>
  )
}

const HEIGHTS = [360, 480, 720, 1080, 1440, 2160]

function Limits({ view, save, busy }: Props) {
  const s = view.settings
  const [height, setHeight] = useState(s.maxHeight)
  const [rate, setRate] = useState(s.maxBitrate)
  const [homeNets, setHome] = useState(s.homeNets)
  const [awayNets, setAway] = useState(s.awayNets)
  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (!busy) void save({ maxHeight: height, maxBitrate: rate.trim(), homeNets: homeNets.trim(), awayNets: awayNets.trim() }, t('Saved'))
  }
  return (
    <Section title={t('Limits for watching away from home')}>
      <form className="app-pad ui-dialog-form" noValidate onSubmit={submit}>
        <Field label={t('Largest picture')}>
          <Select value={String(height)} onChange={(e) => setHeight(Number(e.target.value))}
            options={[{ value: '0', label: t('No limit') }, ...[...new Set([...HEIGHTS, ...(s.maxHeight ? [s.maxHeight] : [])])].sort((a, b) => a - b).map((h) => ({ value: String(h), label: `${h}p` }))]} />
        </Field>
        <Field label={t('Most data a second')} hint={t('Such as 4M. Empty is no limit.')}><Input value={rate} onChange={(e) => setRate(e.target.value)} maxLength={20} dir="ltr" /></Field>
        <Field label={t('Extra networks that count as home')} hint={t('Addresses or networks, separated by commas.')}><Input value={homeNets} onChange={(e) => setHome(e.target.value)} maxLength={2000} spellCheck={false} dir="ltr" /></Field>
        <Field label={t('Networks that count as away')} hint={t('Even when they look like home. Separated by commas.')}><Input value={awayNets} onChange={(e) => setAway(e.target.value)} maxLength={2000} spellCheck={false} dir="ltr" /></Field>
        <div className="app-actions"><Button type="submit" variant="primary" busy={busy}>{t('Save')}</Button></div>
      </form>
    </Section>
  )
}
