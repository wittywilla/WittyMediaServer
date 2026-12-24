// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What you are told about, and for an administrator, where else their notifications may go. The notifications
// themselves are drawn by the server.
import { useState, type FormEvent } from 'react'
import { t } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { Input, Select, Switch } from '../../../ui/Field'
import { toast } from '../../../ui/Toast'
import {
  getNotificationChannels, getNotificationChoices, saveNotificationChannels, setNotificationChoices, testNotificationChannels,
  type NotificationChannels, type NotificationKind,
} from '../../api/client.generated'
import { useReload } from '../../forms'
import { useMe, useSession } from '../../session'
import { LoadFailed, PageHead, Row, Section, Spinner, Tick } from '../../ui/parts'
import { why } from '../../words'

export function NotificationSettings() {
  const me = useMe()
  return (
    <>
      <PageHead title={t('Notifications')} desc={t('What the bell tells you about. Each profile chooses its own.')} />
      <Kinds />
      {me.role === 'admin' && <Channels />}
    </>
  )
}

function words(kind: NotificationKind): [string, string] {
  switch (kind) {
    case 'episodes': return [t('New episodes'), t('A scan finds new episodes of a show you can watch.')]
    case 'recordings': return [t('Recordings'), t('A recording you set up finishes or fails.')]
    case 'scans': return [t('Failed scans'), t('A library scan stops on an error.')]
    case 'modules': return [t('Module updates'), t('A module has a new version.')]
    case 'server': return [t('Server updates'), t('A new server version is out.')]
    case 'messages': return [t('Messages'), t('What modules and the people here have to tell you.')]
    default: return [kind, '']
  }
}

function Kinds() {
  const { http } = useSession()
  const { value, failed, reload, set } = useReload(() => getNotificationChoices(http))
  if (failed && !value) return <LoadFailed what={t('Your choices')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  const change = async (kind: NotificationKind, on: boolean) => {
    try { set(await setNotificationChoices(http, { choices: [{ kind, on }] })) } catch (e) { toast(why(e), { tone: 'danger' }); reload() }
  }
  return (
    <Section title={t('What you’re told about')} desc={t('Only changes your own profile. Turned off, nothing of that kind is kept for you.')}>
      {value.choices.map((c) => {
        const [name, about] = words(c.kind)
        return (
          <Row key={c.kind} label={name} desc={about || undefined}>
            <Switch label={name} checked={c.on} onChange={(v) => void change(c.kind, v)} />
          </Row>
        )
      })}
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
