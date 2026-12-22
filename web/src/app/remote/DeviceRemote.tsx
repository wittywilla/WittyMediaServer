// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The remote for one other device: only the buttons it can answer now (rules.ts, controls).
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { t } from '../../i18n'
import { IconBack, IconDown, IconHome, IconLeft, IconMenu, IconMute, IconNext, IconPause, IconPlay, IconPrev, IconRight, IconStop, IconUp, IconVolume } from '../../icons'
import { Button, IconButton } from '../../ui/Button'
import { Field, Select } from '../../ui/Field'
import { getAppChoices, getItem, type RemoteCommand, type RemoteDevice, type RemoteTrack } from '../api/client.generated'
import { clock } from '../player/media'
import { useSession } from '../session'
import { controls, placeNow, playerOf } from './rules'

export type Send = (command: RemoteCommand) => Promise<boolean>
const SPEEDS = [0.5, 0.75, 1, 1.25, 1.5, 1.75, 2, 2.5, 3, 3.5, 4]
/** The server takes only so many commands a second: a slider being dragged sends its latest value this often. */
const SPACED_MS = 250

/** A slider that is the device's while no one holds it: held, it shows the hand; let go, what was asked for until the device says how it is now. */
function Slider({ value, max, step, stateAt, label, text, spaced, onSet }: {
  value: number; max: number; step: number; stateAt: number; label: string; text: (v: number) => string; spaced?: boolean; onSet: (v: number) => void
}) {
  const [held, setHeld] = useState<{ v: number; at: number } | null>(null)
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined)
  const latest = useRef(0)
  const set = useRef(onSet)
  set.current = onSet
  useEffect(() => { if (held && !timer.current && held.at && held.at !== stateAt) setHeld(null) }, [held, stateAt])
  // A device that never says it again doesn't keep the slider away from the truth.
  useEffect(() => { if (!held?.at) return; const id = setTimeout(() => setHeld(null), 3_000); return () => clearTimeout(id) }, [held])
  useEffect(() => () => clearTimeout(timer.current), [])
  const change = (v: number) => {
    latest.current = v
    setHeld({ v, at: 0 })
    if (spaced) timer.current ??= setTimeout(() => { timer.current = undefined; set.current(latest.current) }, SPACED_MS)
  }
  const release = () => {
    if (!held || held.at) return
    clearTimeout(timer.current)
    timer.current = undefined
    onSet(held.v)
    setHeld({ v: held.v, at: stateAt || 1 })
  }
  const shown = held?.v ?? value
  return <input type="range" className="ro-range" min={0} max={max} step={step} value={Math.min(shown, max)} aria-label={label} aria-valuetext={text(shown)}
    onChange={(e) => change(Number(e.target.value))} onPointerUp={release} onTouchEnd={release} onKeyUp={release} onBlur={release} />
}

function Queue({ d, send }: { d: RemoteDevice; send: Send }) {
  const { http } = useSession()
  const ids = d.state.queue ?? []
  const at = d.state.queueIndex ?? 0
  const [open, setOpen] = useState(false)
  const [titles, setTitles] = useState<Record<string, string>>({})
  // Entries this profile may not see come as 0: they can't be named, or sent back.
  const whole = ids.every((id) => id && id !== '0')
  const key = ids.join(',')
  useEffect(() => {
    if (!open) return
    let on = true
    void (async () => {
      for (const id of new Set(ids)) {
        if (!on) return
        if (!id || id === '0') continue
        await getItem(http, id).then((i) => { if (on) setTitles((was) => ({ ...was, [id]: i.title })) }, () => {})
      }
    })()
    return () => { on = false }
  }, [http, open, key]) // eslint-disable-line react-hooks/exhaustive-deps
  if (ids.length < 2) return null
  return (
    <section className="ro-queue" aria-label={t('Queue on {name}', { name: d.name })}>
      <Button size="sm" aria-expanded={open} onClick={() => setOpen(!open)}>{t('Queue')} · {t('{n} of {total}', { n: at + 1, total: ids.length })}</Button>
      {open && (
        <ol>
          {ids.map((id, i) => (
            <li key={i}>
              <button type="button" className="ro-entry" aria-current={i === at ? 'true' : undefined} disabled={!whole || i === at} onClick={() => void send({ type: 'play', queue: ids, queueIndex: i })}>
                {id && id !== '0' ? titles[id] ?? t('Loading…') : t('Something you can’t see')}
              </button>
            </li>
          ))}
        </ol>
      )}
    </section>
  )
}

function Tracks({ label, tracks, value, off, onPick }: { label: string; tracks: RemoteTrack[]; value?: string; off?: boolean; onPick: (id: string) => void }) {
  return (
    <Field label={label}>
      <Select value={value ?? (off ? 'off' : '')} onChange={(e) => onPick(e.target.value)}>
        {off && <option value="off">{t('Off')}</option>}
        {!off && !value && <option value="" disabled />}
        {tracks.map((x, i) => <option key={x.id} value={x.id}>{x.label || x.lang || t('Track {n}', { n: i + 1 })}</option>)}
      </Select>
    </Field>
  )
}

export default function DeviceRemote({ d, serverNow, send }: { d: RemoteDevice; serverNow: () => number; send: Send }) {
  const can = controls(d)
  const s = d.state
  const playing = s.status === 'playing' || s.status === 'buffering'
  // The fastest the server lets anyone play; until it says, the usual two times.
  const { http } = useSession()
  const [fastest, setFastest] = useState(2)
  useEffect(() => { getAppChoices(http).then((c) => setFastest(c.maxSpeedPercent / 100), () => {}) }, [http])
  // What a step goes to, by what is playing.
  const player = s.screen === 'tv' ? 'tv' : playerOf(d.itemKind)
  const [before, after] = player === 'tv' ? [t('Channel down'), t('Channel up')]
    : player === 'radio' ? [t('Previous station'), t('Next station')]
      : player === 'audio' ? [t('Previous track'), t('Next track')]
        : player === 'book' ? [t('Previous page'), t('Next page')]
          : player === 'photo' ? [t('Previous picture'), t('Next picture')]
            : (s.queue?.length ?? 0) > 1 ? [t('Previous'), t('Next')] : [t('Previous chapter'), t('Next chapter')]
  const [, tick] = useState(0)
  useEffect(() => {
    if (s.status !== 'playing') return
    const id = setInterval(() => { if (!document.hidden) tick((n) => n + 1) }, 1_000)
    return () => clearInterval(id)
  }, [s.status])
  const length = s.durationSec ?? 0
  const now = placeNow(s, d.stateAt, serverNow())
  const pad: [string, string, ReactNode][] = [
    ['back', t('Back'), <IconBack />], ['up', t('Up'), <IconUp />], ['home', t('Home'), <IconHome />],
    ['left', t('Left'), <IconLeft />], ['select', t('Select'), 'OK'], ['right', t('Right'), <IconRight />],
    ['menu', t('Menu'), <IconMenu />], ['down', t('Down'), <IconDown />], ['playpause', t('Play or pause'), playing ? <IconPause /> : <IconPlay />],
  ]
  return (
    <div className="ro-remote" role="group" aria-label={t('Remote for {name}', { name: d.name })}>
      {player === 'book' && (s.durationSec ?? 0) > 0 && <p>{t('{n}% through', { n: Math.round(100 * now / s.durationSec!) })}</p>}
      {can.seek && (
        <div className="ro-line">
          <span aria-hidden="true">{clock(now)}</span>
          <Slider value={Math.floor(now)} max={Math.max(1, Math.floor(length))} step={1} stateAt={d.stateAt} label={t('Position on {name}', { name: d.name })}
            text={(v) => t('{now} of {total}', { now: clock(v), total: clock(length) })} onSet={(positionSec) => void send({ type: 'seek', positionSec })} />
          <span aria-hidden="true">{clock(length)}</span>
        </div>
      )}
      {can.play && (
        <div className="ro-line ro-keys">
          {can.step && <IconButton label={before} onClick={() => void send({ type: 'previous' })}><IconPrev /></IconButton>}
          {can.seek && <Button size="sm" aria-label={t('Back {n} seconds', { n: 10 })} onClick={() => void send({ type: 'seek', bySec: -10 })}>−10 s</Button>}
          <IconButton label={playing ? t('Pause') : t('Play')} onClick={() => void send({ type: playing ? 'pause' : 'resume' })}>{playing ? <IconPause /> : <IconPlay />}</IconButton>
          {can.seek && <Button size="sm" aria-label={t('Forward {n} seconds', { n: 30 })} onClick={() => void send({ type: 'seek', bySec: 30 })}>+30 s</Button>}
          {can.step && <IconButton label={after} onClick={() => void send({ type: 'next' })}><IconNext /></IconButton>}
          <IconButton label={t('Stop')} onClick={() => void send({ type: 'stop' })}><IconStop /></IconButton>
        </div>
      )}
      {can.volume && (
        <div className="ro-line">
          <IconButton label={s.muted ? t('Unmute') : t('Mute')} onClick={() => void send({ type: 'mute', muted: !s.muted })}>{s.muted ? <IconMute /> : <IconVolume />}</IconButton>
          <Slider value={Math.round((s.muted ? 0 : s.volume ?? 0) * 100)} max={100} step={5} stateAt={d.stateAt} spaced label={t('Volume on {name}', { name: d.name })}
            text={(v) => `${v}%`} onSet={(v) => void send({ type: 'volume', level: v / 100 })} />
        </div>
      )}
      {!d.hidden && can.play && (
        <div className="ro-picks">
          {can.audio && <Tracks label={t('Audio')} tracks={s.audioTracks!} value={s.audio} onPick={(audio) => void send({ type: 'audio', audio })} />}
          {can.subtitles && <Tracks label={t('Subtitles')} off tracks={s.subtitleTracks!} value={s.subtitle} onPick={(subtitle) => void send({ type: 'subtitle', subtitle })} />}
          {can.rate && (
            <Field label={t('Speed')}>
              <Select value={String(s.rate ?? 1)} onChange={(e) => void send({ type: 'rate', rate: Number(e.target.value) })}>
                {[...new Set([...SPEEDS.filter((x) => x <= fastest), s.rate ?? 1])].sort((a, b) => a - b).map((x) => <option key={x} value={String(x)}>{x === 1 ? t('Normal') : `${x}×`}</option>)}
              </Select>
            </Field>
          )}
        </div>
      )}
      <Queue d={d} send={send} />
      {can.keys && (
        <div className="ro-pad" role="group" aria-label={t('Keys')}>
          {pad.map(([key, label, icon]) => <IconButton key={key} label={label} onClick={() => void send({ type: 'navigate', key })}>{icon}</IconButton>)}
        </div>
      )}
    </div>
  )
}
