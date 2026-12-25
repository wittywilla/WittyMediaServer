// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The other devices, each with what it is doing, a remote, and what can be moved to it or from it. In the "Play on"
// dialog and on the page at /remote.
import { lazy, Suspense, useRef, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { t } from '../../i18n'
import { IconDevices, IconTv } from '../../icons'
import { Button } from '../../ui/Button'
import { useBackCloses } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { getItem, getQueue, listItems, sendRemoteCommand, type RemoteCommand, type RemoteDevice } from '../api/client.generated'
import { playPath } from '../player/media'
import { useSession } from '../session'
import { Failed } from '../api/http'
import { LoadFailed, Spinner, Tick } from '../ui/parts'
import { why } from '../words'
import { useRemote, type Handed } from './RemoteProvider'
import { handOver, placeNow, plays, seasonRest } from './rules'
import { useDevices } from './useDevices'
import './remote.css'

const RemoteScreen = lazy(() => import('./RemoteScreen'))

const doing = (d: RemoteDevice) => {
  if (!d.online) return t('{name} isn’t connected. It comes back here by itself.', { name: d.name })
  const s = d.state.status
  if (d.state.screen === 'tv') return t('Live TV')
  if (!s || s === 'idle') return t('Nothing playing')
  if (s === 'buffering') return t('Loading')
  if (d.hidden || !d.title) return t('Playing something')
  return s === 'paused' ? t('Paused: {title}', { title: d.title }) : t('Playing {name}', { name: d.title })
}

/** Why a device didn't do what was asked, with its name. */
function refusal(e: unknown, name: string): string {
  switch (e instanceof Failed ? e.code : '') {
    case 'offline': case 'no-device': return t('{name} isn’t connected. It comes back here by itself.', { name })
    case 'unsupported': return t('{name} can’t do that.', { name })
    case 'timeout': return t('{name} didn’t answer in time.', { name })
    case 'busy': return t('{name} is still busy with what was asked before.', { name })
    case 'rate': return t('Too many presses at once. Wait a moment.')
    case 'no-item': return t('{name} can’t find that title.', { name })
    case 'nothing-playing': return t('{name} isn’t playing anything.', { name })
    case 'disabled': return t('Remote control is turned off on this server.')
    // A refusal in the device's own words, and not-allowed-there in the server's.
    default: return why(e)
  }
}

export function DeviceList({ handed, onDone }: { handed?: Handed; onDone?: () => void }) {
  const { http } = useSession()
  const { device, allowed, target, setTarget, queueItems } = useRemote()
  const navigate = useNavigate()
  const { devices, failed, refused: hidden, serverNow } = useDevices(allowed)
  // The device whose remote fills the screen, and what it last said while it was connected.
  const [open, setOpen] = useState('')
  const heard = useRef<RemoteDevice | null>(null)
  const close = () => { setOpen(''); setProblem(null) }
  // Back (a phone's gesture too) closes the remote, not the page.
  useBackCloses(!!open, () => close(), 'remoteScreen')
  const [busy, setBusy] = useState('')
  // What was last refused stays on screen, for a screen reader and for anyone who missed the toast.
  const [problem, setProblem] = useState<{ id: string; text: string } | null>(null)

  // The remote on the screen says it itself.
  const refused = (d: RemoteDevice, e: unknown) => { const text = refusal(e, d.name); setProblem({ id: d.id, text }); if (!open) toast(text, { tone: 'warn' }) }
  const send = (d: RemoteDevice) => async (command: RemoteCommand) => {
    try { await sendRemoteCommand(http, d.id, command); setProblem(null); return true } catch (e) { refused(d, e); return false }
  }
  const rest = async (id: string) => {
    const item = await getItem(http, id)
    if (item.kind !== 'episode' || !item.parentId) return undefined
    return seasonRest((await listItems(http, { parent: item.parentId, limit: 500 })).items, id, queueItems)
  }
  const give = async (d: RemoteDevice) => {
    if (!handed || busy) return
    setBusy(d.id)
    // The whole queue goes along: the one another device sent here, else this sign-in's own queue while the title is what it plays.
    let queue = handed.queue ?? device?.queueOf(handed.item)
    if (!queue) queue = await getQueue(http).then((q) => handOver(q, handed.item, queueItems), () => undefined)
    // An episode on its own takes the rest of its season along.
    if (!queue && handed.kind === 'video') queue = await rest(handed.item).catch(() => undefined)
    const ok = await send(d)({ type: 'play', ...(queue ?? { itemId: handed.item }), ...handed.now?.() })
    setBusy('')
    if (!ok) return
    // Only once it plays there: a device that refuses leaves it playing here.
    handed.stop?.()
    toast(t('Playing on {name}', { name: d.name }))
    onDone?.()
  }
  const take = async (d: RemoteDevice) => {
    if (busy || !d.state.itemId) return
    setBusy(d.id)
    try {
      if (device?.id) {
        // The server hands it over whole: the place, the tracks and the queue.
        const { sourceStopped } = await sendRemoteCommand(http, device.id, { type: 'cast', from: d.id })
        if (sourceStopped === false) toast(t('It plays here now, but {name} didn’t stop.', { name: d.name }), { tone: 'warn' })
      } else {
        // Nothing can be sent to this browser, so it opens the title itself.
        navigate(playPath(d.state.itemId, { at: placeNow(d.state, d.stateAt, serverNow()) }))
        await sendRemoteCommand(http, d.id, { type: 'stop' })
      }
      onDone?.()
    } catch (e) { refused(d, e) } finally { setBusy('') }
  }

  const others = devices?.filter((d) => !device?.isMe(d.id))
  // A device that comes back may be a new one by its id (a fresh tab there): the same account's same name is taken for it.
  const last = heard.current
  const live = others?.find((d) => d.id === open && d.online)
    ?? (open && last ? others?.find((d) => d.online && d.name === last.name && d.userId === last.userId && d.kind === last.kind) : undefined)
  if (live) { heard.current = live; if (live.id !== open) setOpen(live.id) }
  const steered = open && allowed && !hidden ? live ?? (last?.id === open ? last : null) : null
  return (
    <div className="ro">
      {!allowed ? <p>{t('This profile can’t play on other devices here.')}</p>
        : hidden ? null
        : !others ? (failed ? <LoadFailed what={t('Devices')} why={why(failed)} /> : <Spinner />)
          : !others.length ? <p className="ro-none">{t('No other devices right now. Open this server on another device, and it shows here.')}</p>
            : (
              <ul className="ro-list">
                {others.map((d) => {
                  return (
                    <li key={d.id} className="ro-device" data-off={d.online ? undefined : ''}>
                      <div className="ro-head">
                        <span className="ro-icon" aria-hidden="true">{d.kind === 'tv' ? <IconTv /> : <IconDevices />}</span>
                        <div className="ro-what">
                          <strong>{d.name}</strong>
                          <span>{d.mine ? '' : d.userName + ' · '}{doing(d)}</span>
                        </div>
                        <div className="ro-do">
                          {handed && plays(d, handed.kind) && <Button size="sm" variant="primary" busy={busy === d.id} onClick={() => void give(d)}>{t('Play there')}</Button>}
                          {!handed && d.online && !d.hidden && d.state.itemId && d.state.status !== 'idle' && <Button size="sm" busy={busy === d.id} onClick={() => void take(d)}>{t('Move here')}</Button>}
                          {d.online && <Button variant={handed ? undefined : 'primary'} aria-haspopup="dialog" onClick={() => { heard.current = d; setProblem(null); setOpen(d.id) }}>{t('Remote')}</Button>}
                        </div>
                      </div>
                      {problem?.id === d.id && !steered && <p className="error" role="alert">{problem.text}</p>}
                    </li>
                  )
                })}
              </ul>
            )}
      {steered && (
        <Suspense fallback={null}>
          <RemoteScreen d={steered} away={!live} lost={!!failed} status={doing(steered)} problem={problem?.id === steered.id ? problem.text : ''}
            serverNow={serverNow} send={send(steered)} onClose={close} />
        </Suspense>
      )}
      <Tick checked={target} onChange={setTarget} title={t('Let other devices play here')} text={t('This browser shows in their lists while it is open.')} />
    </div>
  )
}
