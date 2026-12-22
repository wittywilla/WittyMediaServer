// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The other devices, each with what it is doing, a remote, and what can be moved to it or from it. In the "Play on"
// dialog and on the page at /remote.
import { useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { t } from '../../i18n'
import { IconDevices, IconTv } from '../../icons'
import { Button } from '../../ui/Button'
import { toast } from '../../ui/Toast'
import { sendRemoteCommand, type RemoteCommand, type RemoteDevice } from '../api/client.generated'
import { playPath } from '../player/media'
import { useSession } from '../session'
import { LoadFailed, Spinner, Tick } from '../ui/parts'
import { why } from '../words'
import DeviceRemote from './DeviceRemote'
import { useRemote, type Handed } from './RemoteProvider'
import { placeNow, plays } from './rules'
import { useDevices } from './useDevices'
import './remote.css'

const doing = (d: RemoteDevice) => {
  if (!d.online) return t('Can’t be reached right now')
  const s = d.state.status
  if (!s || s === 'idle') return t('Nothing playing')
  if (d.hidden || !d.title) return t('Playing something')
  return s === 'paused' ? t('Paused: {title}', { title: d.title }) : t('Playing {name}', { name: d.title })
}

export function DeviceList({ handed, onDone }: { handed?: Handed; onDone?: () => void }) {
  const { http } = useSession()
  const { device, allowed, target, setTarget } = useRemote()
  const navigate = useNavigate()
  const { devices, failed, serverNow } = useDevices()
  const [open, setOpen] = useState('')
  const [busy, setBusy] = useState('')
  // What was last refused stays on screen, for a screen reader and for anyone who missed the toast.
  const [problem, setProblem] = useState<{ id: string; text: string } | null>(null)

  const refused = (d: RemoteDevice, e: unknown) => { const text = why(e); setProblem({ id: d.id, text }); toast(text, { tone: 'warn' }) }
  const send = (d: RemoteDevice) => async (command: RemoteCommand) => {
    try { await sendRemoteCommand(http, d.id, command); setProblem(null); return true } catch (e) { refused(d, e); return false }
  }
  const give = async (d: RemoteDevice) => {
    if (!handed || busy) return
    setBusy(d.id)
    const queue = device?.queueOf(handed.item)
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
  return (
    <div className="ro">
      {!allowed ? <p>{t('This profile can’t play on other devices here.')}</p>
        : !others ? (failed ? <LoadFailed what={t('Devices')} why={why(failed)} /> : <Spinner />)
          : !others.length ? <p>{t('No other devices right now. Open this server on another device, and it shows here.')}</p>
            : (
              <ul className="ro-list">
                {others.map((d) => {
                  const steer = open === d.id && d.online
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
                          {d.online && <Button size="sm" aria-expanded={steer} onClick={() => setOpen(steer ? '' : d.id)}>{t('Remote')}</Button>}
                        </div>
                      </div>
                      {problem?.id === d.id && <p className="error" role="alert">{problem.text}</p>}
                      {steer && <DeviceRemote d={d} serverNow={serverNow} send={send(d)} />}
                    </li>
                  )
                })}
              </ul>
            )}
      <Tick checked={target} onChange={setTarget} title={t('Let other devices play here')} text={t('This browser shows in their lists while it is open.')} />
    </div>
  )
}
