// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState } from 'react'
import { date, t, tn } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { Segmented } from '../../../ui/Choice'
import { Dialog } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import type { Task } from '../../api/client.generated'
import { useSession } from '../../session'
import { Section } from '../../ui/parts'
import { why } from '../../words'
import { channelRoutes } from './channelsApi'
import { newestOn, planDefault, planModule, published, risky, type Channel, type FollowedChannel, type ModuleChannels, type Outcome, type Plan } from './channelModel.ts'
import { CHANNELS } from './list'
import './modules.css'

export const channelName = (c: Channel): string => {
  switch (c) {
    case 'nightly': return t('Nightly')
    case 'testing': return t('Testing')
    case 'alpha': return t('Alpha')
    case 'beta': return t('Beta')
    default: return t('Stable')
  }
}

const warning = (c: Channel): string => {
  switch (c) {
    case 'nightly': return t('Built every night from work in progress. It can break at any time.')
    case 'testing': return t('Work in progress, for trying out. It can break.')
    default: return t('Early releases. Expect faults and unfinished parts.')
  }
}

const day = (s: string) => date(s, { dateStyle: 'medium' })

type Choices = { channel: Channel; line: string }[]

/** The five channels as one choice, with what is said of the one picked. Nothing changes until the button is pressed and the change agreed to. */
function Picker({ label, now, choices, off, ask }: { label: string; now: Channel | undefined; choices: Choices; off: boolean; ask: (c: Channel) => void }) {
  const [chosen, setChosen] = useState(now)
  useEffect(() => setChosen(now), [now])
  const about = choices.find((c) => c.channel === chosen)
  return (
    <fieldset className="mod-channels" disabled={off}>
      <legend className="sr-only">{label}</legend>
      <Segmented<Channel | ''> label={label} value={chosen ?? ''} onChange={(c) => setChosen(c || undefined)}
        options={choices.map(({ channel }) => ({ value: channel, label: channelName(channel), disabled: off }))} />
      {about && (
        <div className="mod-channel-about" role="status">
          <span><b>{channelName(about.channel)}</b>{now === about.channel && <span className="set-pill live">{t('In use')}</span>}</span>
          <span className="muted">{about.line}</span>
          {risky(about.channel) && <span className="mod-why">{warning(about.channel)}</span>}
        </div>
      )}
      <Button disabled={!chosen || chosen === now} onClick={() => chosen && ask(chosen)}>
        {chosen && chosen !== now ? t('Switch to {channel}', { channel: channelName(chosen) }) : t('Switch channel')}
      </Button>
    </fieldset>
  )
}

const said = (o: Outcome): string => {
  if (o.kind === 'nothing-published') return t('{name}: nothing is published there yet. It stays at {version} until something is.', { name: o.name, version: o.from })
  if (o.kind === 'stays') return t('{name}: nothing changes now. It stays at {version}.', { name: o.name, version: o.from })
  const move = t('{name} moves from {from} to {to}.', { name: o.name, from: o.from, to: o.to })
  const older = o.older ? ' ' + t('That is an older version, which an administrator may go back to by switching.') : ''
  const via = o.from_channel ? ' ' + t('The build comes from the steadier {channel} channel.', { channel: channelName(o.from_channel) }) : ''
  return move + older + via
}

function Confirm({ title, plan, note, send, close }: { title: string; plan: Plan; note?: string; send: () => Promise<void>; close: () => void }) {
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const go = async () => {
    setBusy(true)
    setFailure('')
    try { await send(); close() } catch (e) { setFailure(why(e)); setBusy(false) }
  }
  return (
    <Dialog alert title={title} onClose={close}
      actions={<><Button variant="ghost" onClick={close}>{t('Cancel')}</Button><Button variant={plan.risky || plan.older ? 'danger' : 'primary'} busy={busy} onClick={() => void go()}>{t('Switch')}</Button></>}>
      {plan.risky && <p className="mod-why">{warning(plan.channel)}</p>}
      {note && <p>{note}</p>}
      {plan.outcomes.length > 0 && <ul>{plan.outcomes.map((o) => <li key={o.name}>{said(o)}</li>)}</ul>}
      <p className="muted">{t('A module whose data is too new or too old for a build stays as it is, and its page says why.')}</p>
      {failure && <div className="error" role="alert">{failure}</div>}
    </Dialog>
  )
}

type Props = { channels: ModuleChannels; off: boolean; changed: () => void; follow: (task: Task) => void }

/** The channel for every module that has none of its own. */
export function DefaultChannel({ channels, off, changed, follow }: Props) {
  const { http } = useSession()
  const [asking, setAsking] = useState<Channel | null>(null)
  const set = channelRoutes.setDefaultModuleChannel
  if (!set) return null
  const plan = asking && planDefault(channels, asking)
  const choices = CHANNELS.map((channel) => {
    const p = published(channels.modules, channel)
    const line = !channels.modules.length ? '' : !p.count ? t('Nothing published yet')
      : tn('{count} of your modules has a build here', '{count} of your modules have a build here', p.count)
        + (p.latest ? ' · ' + t('newest published {date}', { date: day(p.latest) }) : '')
    return { channel, line }
  })
  return (
    <Section title={t('Release channel')} desc={t('Which builds modules get, unless a module has a channel of its own.')}>
      <Picker label={t('Release channel for the server')} now={channels.default} choices={choices} off={off} ask={setAsking} />
      {asking && plan && <Confirm title={t('Switch the server to {channel}?', { channel: channelName(asking) })} plan={plan} close={() => setAsking(null)}
        note={[
          plan.outcomes.length ? tn('{count} module follows the server’s channel and moves with it.', '{count} modules follow the server’s channel and move with it.', plan.outcomes.length) : t('No installed module follows the server’s channel.'),
          plan.own ? tn('{count} module has its own channel and isn’t changed.', '{count} modules have their own channel and aren’t changed.', plan.own) : '',
        ].filter(Boolean).join(' ')}
        send={async () => {
          const r = await set(http, { default: asking })
          if (r.task) follow(r.task)
          toast(t('The server now follows {channel}', { channel: channelName(asking) }))
          changed()
        }} />}
    </Section>
  )
}

/** One module's channel: its own, or the server's. */
export function ModuleChannel({ module: m, channels, off, changed, follow }: Props & { module: FollowedChannel }) {
  const { http } = useSession()
  const [asking, setAsking] = useState<{ choice: Channel | undefined } | null>(null)
  const set = channelRoutes.setModuleChannel
  if (!set) return null
  const choices = CHANNELS.map((channel) => {
    const n = newestOn(m, channel)
    const line = !n?.version ? t('Nothing published yet')
      : t('Newest: {version}', { version: n.shown || n.version }) + (n.publishedAt ? ' · ' + day(n.publishedAt) : '')
    return { channel, line }
  })
  return (
    <Section id="channel" title={t('Release channel')} desc={m.channel ? t('This module has a channel of its own.') : t('This module follows the server’s channel, {channel}.', { channel: channelName(channels.default) })}
      actions={m.channel && <Button size="sm" disabled={off} onClick={() => setAsking({ choice: undefined })}>{t('Follow the server’s channel')}</Button>}>
      {m.waiting && <div className="mod-note warn" role="status"><div><b>{t('It hasn’t moved to {channel} yet', { channel: channelName(m.waiting.channel) })}</b><div>{m.waiting.words}</div></div></div>}
      <Picker label={t('Release channel for {name}', { name: m.name })} now={m.follows} choices={choices} off={off} ask={(choice) => setAsking({ choice })} />
      {asking && <Confirm title={t('Switch {name} to {channel}?', { name: m.name, channel: channelName(asking.choice ?? channels.default) })}
        plan={planModule(m, asking.choice, channels.default)} close={() => setAsking(null)}
        note={asking.choice ? undefined : t('It follows the server’s channel from now on, and moves when that changes.')}
        send={async () => {
          const r = await set(http, m.id, asking.choice ? { channel: asking.choice } : {})
          if (r.task) follow(r.task)
          toast(t('Saved'))
          changed()
        }} />}
    </Section>
  )
}
