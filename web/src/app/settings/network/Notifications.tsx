// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What you are told about and when it may make a sound, what this device does with it, and for an administrator, where
// else their notifications may go.
import { useEffect, useState, type FormEvent } from 'react'
import { language, t } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { Input, Select, Switch } from '../../../ui/Field'
import { toast } from '../../../ui/Toast'
import {
  getNotificationChannels, getMyLimits, getNotificationChoices, getNotificationDevice, saveNotificationChannels, setNotificationChoices, setNotificationDevice,
  testNotificationChannels, testNotificationDevice,
  type NotificationChannels, type NotificationChoices, type NotificationDevice, type NotificationKind, type NotificationLockScreen,
  type QuietHours,
} from '../../api/client.generated'
import { useReload } from '../../forms'
import { allow, setDeviceOn, syncDevice, systemPermission } from '../../notify/push'
import { useMe, useSession } from '../../session'
import { useChanges } from '../../events'
import { LoadFailed, PageHead, Row, Section, Spinner, Tick } from '../../ui/parts'
import { why } from '../../words'

export function NotificationSettings() {
  const me = useMe()
  return (
    <>
      <PageHead title={t('Notifications')} desc={t('What the bell tells you about. Each profile chooses its own.')} />
      <Mine />
      {me.role === 'admin' && <Channels />}
    </>
  )
}

function words(kind: NotificationKind, me: string): [string, string] {
  switch (kind) {
    case 'titles': return [t('New titles'), t('A scan adds new movies, albums, books and the like.')]
    case 'episodes': return [t('New episodes'), t('A scan finds new episodes of a show you can watch.')]
    case 'recordings': return [t('Recordings'), t('A recording you set up finishes or fails.')]
    case 'downloads': return [t('Copies for your devices'), t('A copy for one of your devices is ready, or couldn’t be made.')]
    case 'invites': return [t('Invitations'), t('Someone invites you to watch together.')]
    case 'requests': return [t('Requests'), me === 'admin' ? t('Someone would like a title here, or yours was answered or has come.') : t('A title you asked for was answered or has come.')]
    case 'people': return [t('From people here'), t('Someone sends you a title, or marks one as watched together.')]
    case 'signins': return [t('New sign-ins'), t('A new device signs in as you.')]
    case 'scans': return [t('Failed scans'), t('A library scan stops on an error.')]
    case 'modules': return [t('Modules'), t('A module has a new version, or stopped working.')]
    case 'server': return [t('The server'), t('A new version is out, a drive is nearly full or a scheduled backup failed.')]
    case 'weekly': return [t('A weekly letter'), t('Once a week, what arrived and what was watched.')]
    case 'messages': return [t('Messages'), t('What modules have to tell you.')]
    default: return [kind, '']
  }
}

/** The person's choices, on all their devices, and then this device's. */
function Mine() {
  const { http } = useSession()
  const me = useMe()
  const { value, failed, reload, set } = useReload(() => getNotificationChoices(http))
  // What this account is kept from doing can never tell it anything, so it isn't offered.
  const limits = useReload(() => getMyLimits(http))
  useChanges(['me', 'accounts'], limits.reload)
  if (failed && !value) return <LoadFailed what={t('Your choices')} why={why(failed)} retry={reload} />
  if (!value || (!limits.value && limits.failed == null)) return <Spinner />
  const may = limits.value?.features
  const never: Partial<Record<NotificationKind, boolean>> = { recordings: may?.recordings === false, downloads: may?.downloads === false, invites: may?.watchParties === false }
  const choices = value.choices.filter((c) => !never[c.kind])
  const change = async (more: Partial<NotificationChoices>) => {
    try { set(await setNotificationChoices(http, { choices: [], ...more })) } catch (e) { toast(why(e), { tone: 'danger' }); reload() }
  }
  return (
    <>
      <Section title={t('What you’re told about')} desc={t('Only changes your own profile. Turned off, nothing of that kind is kept for you.')}>
        {choices.map((c) => {
          const [name, about] = words(c.kind, me.role)
          return (
            <Row key={c.kind} label={name} desc={about || undefined}>
              <Switch label={name} checked={c.on} onChange={(on) => void change({ choices: [{ kind: c.kind, on }] })} />
            </Row>
          )
        })}
      </Section>
      <Quiet saved={value.quietHours} save={(quietHours) => void change({ quietHours })} />
      <Section title={t('Locked screen')}>
        <Row label={t('What a locked screen shows')} desc={t('A browser can’t tell whether the screen is locked, so here this applies to every system notification.')}>
          <Select value={value.lockScreen ?? 'all'} onChange={(e) => void change({ lockScreen: e.target.value as NotificationLockScreen })}
            options={[{ value: 'all', label: t('Everything') }, { value: 'kind', label: t('Only what it is about') }, { value: 'nothing', label: t('Nothing') }]} />
        </Row>
      </Section>
      <ThisDevice kinds={choices.filter((c) => c.on).map((c) => c.kind)} />
    </>
  )
}

const WEEK = [1, 2, 3, 4, 5, 6, 7]
// 1 January 2024 was a Monday.
const dayName = (day: number, long = false) => new Intl.DateTimeFormat(language(), { weekday: long ? 'long' : 'short' }).format(new Date(2024, 0, day))

function Quiet({ saved, save }: { saved?: QuietHours; save: (q: QuietHours) => void }) {
  // Times are this device's own.
  const timeZone = Intl.DateTimeFormat().resolvedOptions().timeZone
  const now: QuietHours = saved ?? { on: false, from: '22:00', to: '07:00', timeZone }
  const [from, setFrom] = useState(now.from)
  const [to, setTo] = useState(now.to)
  useEffect(() => { setFrom(now.from); setTo(now.to) }, [now.from, now.to])
  const change = (more: Partial<QuietHours>) => save({ ...now, from: from || now.from, to: to || now.to, ...more, timeZone })
  // Saved when the field is left, not at each digit.
  const left = () => { if (from && to && (from !== now.from || to !== now.to)) change({}) }
  const days = now.days?.length ? now.days : WEEK
  return (
    <Section title={t('Quiet hours')} desc={t('Nothing makes a sound meanwhile. Times are in {zone}.', { zone: saved?.timeZone ?? timeZone })}>
      <Row label={t('Quiet hours')}><Switch label={t('Quiet hours')} checked={now.on} onChange={(on) => change({ on })} /></Row>
      {now.on && <>
        <Row label={t('From')}><Input type="time" value={from} onChange={(e) => setFrom(e.target.value)} onBlur={left} /></Row>
        <Row label={t('Until')} desc={t('An earlier time than the start lasts past midnight.')}><Input type="time" value={to} onChange={(e) => setTo(e.target.value)} onBlur={left} /></Row>
        <Row label={t('Starting on')}>
          <div className="app-actions">
            {WEEK.map((day) => {
              const on = days.includes(day)
              return (
                <Button key={day} size="sm" variant={on ? 'primary' : undefined} aria-pressed={on} aria-label={dayName(day, true)}
                  // At least one day stays: none at all would mean every day.
                  onClick={() => { if (!on || days.length > 1) change({ days: on ? days.filter((d) => d !== day) : [...days, day].sort() }) }}>{dayName(day)}</Button>
              )
            })}
          </div>
        </Row>
        <Row label={t('Let urgent ones through')} desc={t('New sign-ins still make a sound.')}>
          <Switch label={t('Let urgent ones through')} checked={!!now.letUrgent} onChange={(letUrgent) => change({ letUrgent })} />
        </Row>
      </>}
    </Section>
  )
}

function ThisDevice({ kinds }: { kinds: NotificationKind[] }) {
  const { http } = useSession()
  const me = useMe()
  // A push service that can't be reached leaves the rest usable: Set up says why when pressed.
  const { value, failed, reload, set } = useReload(() => syncDevice(http).catch(() => getNotificationDevice(http)))
  const [busy, setBusy] = useState(false)
  if (failed && !value) return <LoadFailed what={t('This device')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  const run = async (what: () => Promise<NotificationDevice>) => {
    setBusy(true)
    try { set(await what()) } catch (e) { toast(why(e), { tone: 'danger' }); reload() } finally { setBusy(false) }
  }
  const test = async () => {
    setBusy(true)
    try { await testNotificationDevice(http); toast(t('Sent. It should appear in a moment.'), { tone: 'ok' }) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  const permission = systemPermission()
  const system = !permission ? t('This browser can’t show them here. It may need a secure (https) address, or the app added to the home screen.')
    : permission === 'denied' ? t('Blocked by the browser. Change this site’s permission in the browser’s settings.')
      : permission === 'notAsked' ? t('Allow them to hear of invitations, new sign-ins and new episodes while this page is closed or in the background. Your browser asks you next.')
        : value.push ? t('On. This device is told even while the page is closed.') : t('Allowed, but this device isn’t set up yet.')
  return (
    <Section title={t('This device')}>
      <Row label={t('Notifications on this device')} desc={t('Turned off, they still wait in the list.')}>
        <Switch label={t('Notifications on this device')} checked={value.on} disabled={busy} onChange={(on) => void run(() => setDeviceOn(http, on))} />
      </Row>
      {value.on && <>
        <Row label={t('System notifications')} desc={system}>
          {permission === 'notAsked' ? <Button variant="primary" busy={busy} onClick={() => void run(() => allow(http))}>{t('Allow notifications')}</Button>
            : permission === 'allowed' && !value.push ? <Button busy={busy} onClick={() => void run(() => syncDevice(http))}>{t('Set up')}</Button>
              : undefined}
        </Row>
        {kinds.map((kind) => {
          const [name] = words(kind, me.role)
          const shown = !value.muted.includes(kind)
          return (
            <Row key={kind} label={name} desc={shown ? undefined : t('Only in the list on this device.')}>
              <Switch label={t('Show {kind} on this device', { kind: name })} checked={shown} disabled={busy}
                onChange={(on) => void run(() => setNotificationDevice(http, { muted: on ? value.muted.filter((k) => k !== kind) : [...value.muted, kind] }))} />
            </Row>
          )
        })}
        {value.push && permission === 'allowed' && <div className="app-pad app-actions"><Button busy={busy} onClick={() => void test()}>{t('Send a test')}</Button></div>}
      </>}
    </Section>
  )
}

function Channels() {
  const { http } = useSession()
  const { value, failed, reload, set } = useReload(() => getNotificationChannels(http))
  if (failed && !value) return <LoadFailed what={t('Email and webhook')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  return <ChannelForm saved={value} set={set} />
}

function ChannelForm({ saved, set }: { saved: NotificationChannels; set: (v: NotificationChannels) => void }) {
  const { http } = useSession()
  const [smtp, setSmtp] = useState(saved.smtp)
  const [channel, setChannel] = useState(saved.channel)
  const [password, setPassword] = useState('')
  const [secret, setSecret] = useState('')
  const [clearPassword, setClearPassword] = useState(false)
  const [clearSecret, setClearSecret] = useState(false)
  const [busy, setBusy] = useState(false)
  const [result, setResult] = useState<{ ok: boolean; text: string } | null>(null)
  const mail = (p: Partial<typeof smtp>) => setSmtp((s) => ({ ...s, ...p }))
  const chan = (p: Partial<typeof channel>) => setChannel((c) => ({ ...c, ...p }))
  const dirty = !!password || !!secret || clearPassword || clearSecret
    || (['host', 'port', 'security', 'user', 'from'] as const).some((k) => smtp[k] !== saved.smtp[k])
    || (['emailOn', 'emailTo', 'webhookOn', 'webhookUrl'] as const).some((k) => channel[k] !== saved.channel[k])

  const save = async (e: FormEvent) => {
    e.preventDefault()
    if (busy) return
    setBusy(true); setResult(null)
    try {
      const now = await saveNotificationChannels(http, {
        smtp: { host: smtp.host.trim(), port: smtp.port, security: smtp.security, user: smtp.user, from: smtp.from.trim(), password: clearPassword ? undefined : password || undefined, clearPassword: clearPassword || undefined },
        channel: { emailOn: channel.emailOn, emailTo: channel.emailTo.trim(), webhookOn: channel.webhookOn, webhookUrl: channel.webhookUrl.trim(), webhookSecret: clearSecret ? undefined : secret || undefined, clearSecret: clearSecret || undefined },
      })
      set(now); setSmtp(now.smtp); setChannel(now.channel)
      setPassword(''); setSecret(''); setClearPassword(false); setClearSecret(false)
      toast(t('Saved'))
    } catch (err) { setResult({ ok: false, text: why(err) }) } finally { setBusy(false) }
  }
  const test = async () => {
    setBusy(true); setResult(null)
    try { await testNotificationChannels(http); setResult({ ok: true, text: t('Sent. Check your email or your webhook’s service.') }) } catch (e) { setResult({ ok: false, text: why(e) }) } finally { setBusy(false) }
  }
  return (
    <form noValidate onSubmit={(e) => void save(e)}>
      <Section title={t('Send them on')} desc={t('Nothing leaves this server unless you set it up here. The kinds you chose above can also go to your email or to a webhook of your own.')}>
        <Row label={t('Email')} desc={t('Sent through a mail server you have an account with.')}>
          <Switch label={t('Email')} checked={channel.emailOn} onChange={(emailOn) => chan({ emailOn })} />
        </Row>
        <Row label={t('Send to')}><Input type="email" autoComplete="email" maxLength={254} value={channel.emailTo} onChange={(e) => chan({ emailTo: e.target.value })} /></Row>
        <Row label={t('Mail server')} desc={t('Its name, as your email provider gives it.')}><Input maxLength={253} value={smtp.host} onChange={(e) => mail({ host: e.target.value })} spellCheck={false} autoCapitalize="none" /></Row>
        <Row label={t('Security')} desc={t('Without encryption, only a mail server on this computer can be used.')}>
          <Select value={smtp.security} onChange={(e) => mail({ security: e.target.value as typeof smtp.security, port: e.target.value === 'tls' ? 465 : e.target.value === 'none' ? 25 : 587 })}
            options={[{ value: 'starttls', label: t('STARTTLS (usually port 587)') }, { value: 'tls', label: t('TLS (usually port 465)') }, { value: 'none', label: t('None: this computer only') }]} />
        </Row>
        <Row label={t('Port')}><Input type="number" min={1} max={65535} value={smtp.port || ''} onChange={(e) => mail({ port: Number(e.target.value) })} /></Row>
        <Row label={t('User name')}><Input autoComplete="off" maxLength={200} value={smtp.user} onChange={(e) => mail({ user: e.target.value })} /></Row>
        <Row label={t('Password')} desc={smtp.passwordSet ? t('One is saved. Type a new one to change it.') : undefined}>
          <Input type="password" autoComplete="new-password" maxLength={500} value={password} disabled={clearPassword} onChange={(e) => setPassword(e.target.value)} />
        </Row>
        {saved.smtp.passwordSet && <div className="app-pad"><Tick checked={clearPassword} onChange={setClearPassword} title={t('Take the saved password away')} /></div>}
        <Row label={t('From address')} desc={t('Leave empty to send from the user name.')}><Input type="email" maxLength={254} value={smtp.from} onChange={(e) => mail({ from: e.target.value })} /></Row>
        <Row label={t('Webhook')} desc={t('Each notification is sent as JSON to an address on a service of your own.')}>
          <Switch label={t('Webhook')} checked={channel.webhookOn} onChange={(webhookOn) => chan({ webhookOn })} />
        </Row>
        <Row label={t('Webhook address')}><Input type="url" maxLength={2000} value={channel.webhookUrl} onChange={(e) => chan({ webhookUrl: e.target.value })} dir="ltr" /></Row>
        <Row label={t('Secret')} desc={channel.secretSet ? t('One is saved. Type a new one to change it.') : t('Optional. Signs each delivery so your service can tell it came from here.')}>
          <Input type="password" autoComplete="new-password" maxLength={200} value={secret} disabled={clearSecret} onChange={(e) => setSecret(e.target.value)} />
        </Row>
        {saved.channel.secretSet && <div className="app-pad"><Tick checked={clearSecret} onChange={setClearSecret} title={t('Take the saved secret away')} /></div>}
        {result && <div className={'app-pad' + (result.ok ? '' : ' error')} role={result.ok ? 'status' : 'alert'}>{result.text}</div>}
        <div className="app-pad app-actions">
          <Button type="submit" variant="primary" busy={busy}>{t('Save')}</Button>
          <Button disabled={busy || dirty || (!saved.channel.emailTo && !saved.channel.webhookUrl)} onClick={() => void test()}>{t('Send a test')}</Button>
          {dirty && <span className="muted">{t('Save before sending a test.')}</span>}
        </div>
      </Section>
    </form>
  )
}
