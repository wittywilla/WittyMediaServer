// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The remote for one other device, filling the screen: made for a phone held in one hand. What is pressed most sits at
// the bottom, within reach of a thumb; what is playing and the choices about it sit above. It is dark under every look,
// for a dark room. Only what the device can answer now is shown (rules.ts, controls); while it is away the keys stay
// where they were, held, and it says so.
import { useEffect, useId, useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { t } from '../../i18n'
import { IconBack, IconClose, IconDown, IconHome, IconLeft, IconMenu, IconMinus, IconMute, IconNext, IconPause, IconPlay, IconPlus, IconPrev, IconRight, IconStop, IconTv, IconUp, IconVolume, IconDevices } from '../../icons'
import { refusalFelt, tapFelt } from '../../ui/haptic'
import { getAppChoices, getItem, type RemoteCommand, type RemoteDevice, type RemoteTrack } from '../api/client.generated'
import { coverUrl } from '../music/cover'
import { clock } from '../player/media'
import { useSession } from '../session'
import { controls, placeNow, playerOf } from './rules'
import './remoteScreen.css'

export type Send = (command: RemoteCommand) => Promise<boolean>
const SPEEDS = [0.5, 0.75, 1, 1.25, 1.5, 1.75, 2, 2.5, 3, 3.5, 4]
/** The server takes only so many commands a second: a slider being dragged, or text being typed, sends its latest value this often. */
const SPACED_MS = 250
/** A key held down repeats after this long, this often (slower than the server's limit). */
const HOLD_MS = 450, REPEAT_MS = 260

/** Sends the latest value given, at most once every SPACED_MS. */
function useSpaced<T>(send: (v: T) => void) {
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined)
  const latest = useRef<T | undefined>(undefined)
  const to = useRef(send)
  to.current = send
  useEffect(() => () => clearTimeout(timer.current), [])
  return {
    push: (v: T) => {
      latest.current = v
      timer.current ??= setTimeout(() => { timer.current = undefined; to.current(latest.current!) }, SPACED_MS)
    },
    drop: () => { clearTimeout(timer.current); timer.current = undefined },
  }
}

/** One key. With `repeat` it goes on while held, as a remote's arrows and volume do. */
function Key({ label, onPress, repeat, cls = '', pressed, children }: {
  label: string; onPress: () => void; repeat?: boolean; cls?: string; pressed?: boolean; children: ReactNode
}) {
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined)
  const press = useRef(onPress)
  press.current = onPress
  const go = () => { tapFelt(); press.current() }
  const stop = () => clearTimeout(timer.current)
  useEffect(() => stop, [])
  const down = (e: PointerEvent) => {
    if (e.button !== 0) return
    stop()
    go()
    const again = () => { timer.current = setTimeout(() => { go(); again() }, REPEAT_MS) }
    timer.current = setTimeout(() => { go(); again() }, HOLD_MS)
  }
  return (
    <button type="button" className={'rm-key ' + cls} aria-label={label} title={label} aria-pressed={pressed}
      {...(repeat ? {
        onPointerDown: down, onPointerUp: stop, onPointerLeave: stop, onPointerCancel: stop, onBlur: stop,
        onContextMenu: (e: React.MouseEvent) => e.preventDefault(),
        // A keyboard's Enter, a controller and a screen reader click without a pointer; a pointer has pressed already.
        onClick: (e: React.MouseEvent) => { if (e.detail === 0) go() },
      } : { onClick: go })}>
      {children}
    </button>
  )
}

/** A slider that is the device's while no one holds it: held, it shows the hand; let go, what was asked for until the device says how it is now. */
function Slider({ value, max, step, stateAt, label, text, spaced, onSet }: {
  value: number; max: number; step: number; stateAt: number; label: string; text: (v: number) => string; spaced?: boolean; onSet: (v: number) => void
}) {
  const [held, setHeld] = useState<{ v: number; at: number } | null>(null)
  const later = useSpaced(onSet)
  useEffect(() => { if (held?.at && held.at !== stateAt) setHeld(null) }, [held, stateAt])
  // A device that never says it again doesn't keep the slider away from the truth.
  useEffect(() => { if (!held?.at) return; const id = setTimeout(() => setHeld(null), 3_000); return () => clearTimeout(id) }, [held])
  const change = (v: number) => { setHeld({ v, at: 0 }); if (spaced) later.push(v) }
  const release = () => {
    if (!held || held.at) return
    later.drop()
    onSet(held.v)
    setHeld({ v: held.v, at: stateAt || 1 })
  }
  const shown = held?.v ?? value
  return <input type="range" className="rm-range" min={0} max={max} step={step} value={Math.min(shown, max)} aria-label={label} aria-valuetext={text(shown)}
    style={{ '--rm-at': `${max ? (100 * Math.min(shown, max)) / max : 0}%` } as React.CSSProperties}
    onChange={(e) => change(Number(e.target.value))} onPointerUp={release} onTouchEnd={release} onKeyUp={release} onBlur={release} />
}

function Choice({ label, value, onPick, children }: { label: string; value: string; onPick: (v: string) => void; children: ReactNode }) {
  return (
    <label className="rm-choice">
      <span>{label}</span>
      <select value={value} onChange={(e) => { tapFelt(); onPick(e.target.value) }}>{children}</select>
    </label>
  )
}
const trackWords = (x: RemoteTrack, i: number) => x.label || x.lang || t('Track {n}', { n: i + 1 })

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
    <section className="rm-queue" aria-label={t('Queue on {name}', { name: d.name })}>
      <button type="button" className="rm-key rm-chip" aria-expanded={open} onClick={() => { tapFelt(); setOpen(!open) }}>{t('Queue')} · {t('{n} of {total}', { n: at + 1, total: ids.length })}</button>
      {open && (
        <ol>
          {ids.map((id, i) => (
            <li key={i}>
              <button type="button" className="rm-entry" aria-current={i === at ? 'true' : undefined} disabled={!whole || i === at}
                onClick={() => { tapFelt(); void send({ type: 'play', queue: ids, queueIndex: i }) }}>
                {id && id !== '0' ? titles[id] ?? t('Loading…') : t('Something you can’t see')}
              </button>
            </li>
          ))}
        </ol>
      )}
    </section>
  )
}

/** Fills the text box that has the focus on the other device, as it is typed here. */
function Typing({ d, send }: { d: RemoteDevice; send: Send }) {
  const [open, setOpen] = useState(false)
  const [text, setText] = useState('')
  const later = useSpaced<string>((v) => void send({ type: 'type', text: v }))
  return (
    <section className="rm-typing">
      <button type="button" className="rm-key rm-chip" aria-expanded={open} onClick={() => { tapFelt(); setOpen(!open) }}>{t('Type there')}</button>
      {open && (
        <form onSubmit={(e) => { e.preventDefault(); later.drop(); void send({ type: 'type', text }).then((ok) => { if (ok) void send({ type: 'navigate', key: 'select' }) }) }}>
          <input type="text" autoFocus value={text} enterKeyHint="go" autoComplete="off" aria-label={t('Text for the box that is selected on {name}', { name: d.name })}
            placeholder={t('Select a text box there, then type')} onChange={(e) => { const v = e.target.value; setText(v); later.push(v) }} />
        </form>
      )}
    </section>
  )
}

/** The picture of what plays there, when this profile may see it. */
function usePicture(itemId: string | undefined, hidden: boolean | undefined) {
  const { http } = useSession()
  const [got, setGot] = useState<{ id: string; src: string } | null>(null)
  useEffect(() => {
    if (!itemId || hidden) return
    let on = true
    getItem(http, itemId).then((i) => {
      const id = i.pictures?.poster ?? i.pictures?.thumbnail
      if (on) setGot({ id: itemId, src: id ? coverUrl(id, { w: 640, h: 960 }) : '' })
    }, () => {})
    return () => { on = false }
  }, [http, itemId, hidden])
  return got && got.id === itemId && !hidden ? got.src : ''
}

/** A key of this device's keyboard, as the remote's: j and l step, k and space play, m mutes. */
const SHORTCUTS: Record<string, string> = { k: 'playpause', ' ': 'playpause', j: 'back10', l: 'on30', m: 'mute' }
const ARROWS: Record<string, string> = { ArrowUp: 'up', ArrowDown: 'down', ArrowLeft: 'left', ArrowRight: 'right' }

export default function RemoteScreen({ d, away, lost, problem, status, serverNow, send, onClose }: {
  /** The device as last heard from while it was connected. */
  d: RemoteDevice
  /** It isn't connected now. */
  away: boolean
  /** The server can't be reached from here now. */
  lost: boolean
  problem: string
  /** What it is doing, in words. */
  status: string
  serverNow: () => number
  send: Send
  onClose: () => void
}) {
  const id = useId()
  const can = controls(d)
  const s = d.state
  const held = away || lost
  const playing = s.status === 'playing' || s.status === 'buffering'
  const typing = (d.capabilities.features ?? []).includes('type')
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
    if (s.status !== 'playing' || held) return
    const timer = setInterval(() => { if (!document.hidden) tick((n) => n + 1) }, 1_000)
    return () => clearInterval(timer)
  }, [s.status, held])
  const length = s.durationSec ?? 0
  // Held, the place stays where it was last heard: what it does now isn't known.
  const now = placeNow(s, d.stateAt, held ? d.stateAt : serverNow())
  const picture = usePicture(s.itemId, d.hidden)

  // The volume asked for, shown until the device says its own again, so that a held key counts on from it.
  const [asked, setAsked] = useState<{ v: number; at: number } | null>(null)
  useEffect(() => { if (!asked) return; const timer = setTimeout(() => setAsked(null), 2_000); return () => clearTimeout(timer) }, [asked])
  const volume = asked?.v ?? Math.round((s.volume ?? 0) * 100)
  const louder = (by: number) => {
    const v = Math.min(100, Math.max(0, volume + by))
    setAsked({ v, at: d.stateAt })
    void send({ type: 'volume', level: v / 100 })
  }

  const act = (what: string) => {
    if (held) return false
    if (what === 'playpause' && can.play) void send({ type: playing ? 'pause' : 'resume' })
    else if (what === 'back10' && can.seek) void send({ type: 'seek', bySec: -10 })
    else if (what === 'on30' && can.seek) void send({ type: 'seek', bySec: 30 })
    else if (what === 'mute' && can.volume) void send({ type: 'mute', muted: !s.muted })
    else return false
    tapFelt()
    return true
  }
  const press = (key: string) => void send({ type: 'navigate', key })
  const onKeyDown = (e: KeyboardEvent) => {
    const at = e.target as HTMLElement
    if (e.ctrlKey || e.metaKey || e.altKey || at.matches('input, select, textarea')) return
    // On the arrow keys of the remote, this keyboard's arrows are those keys. A television's own remote moves about here instead.
    const arrow = ARROWS[e.key]
    if (arrow && can.keys && !held && at.closest('.rm-pad') && !document.documentElement.classList.contains('tv-mode')) {
      e.preventDefault(); e.stopPropagation(); press(arrow); return
    }
    // Space on a button presses that button.
    if (e.key === ' ' && at.matches('button')) return
    if (SHORTCUTS[e.key] && act(SHORTCUTS[e.key])) { e.preventDefault(); e.stopPropagation() }
  }

  // Failing is felt as well as read.
  useEffect(() => { if (problem) refusalFelt() }, [problem])

  const choices = !d.hidden && can.play && (can.audio || can.subtitles || can.rate) || (s.queue?.length ?? 0) > 1 || typing
  // A short screen keeps the choices behind one key.
  const [more, setMore] = useState(false)
  const deck = can.seek || can.play || can.stop || can.volume || can.keys
  const note = lost ? t('The server can’t be reached. Trying again.') : away ? t('{name} isn’t connected. It comes back here by itself.', { name: d.name }) : ''
  return createPortal(
    // Escape, and Back on a remote, close it by a press on the backdrop (a11y.tsx).
    <div className="modal-backdrop rm-wrap" onClick={(e) => { if (e.target === e.currentTarget) onClose() }}>
      <div className="rm" role="dialog" aria-modal="true" aria-labelledby={id} onKeyDown={onKeyDown}
        // Lets a touch screen show the pressed look.
        onTouchStart={() => {}} onClick={(e) => e.stopPropagation()}>
        <header className="rm-head">
          <button type="button" className="rm-key rm-round" aria-label={t('Close the remote')} title={t('Close the remote')} onClick={onClose}><IconClose /></button>
          <div className="rm-who">
            <h2 id={id}>{d.name}</h2>
            <p role="status">{held ? '' : status}</p>
          </div>
          {can.stop && !held ? <Key label={t('Stop')} cls="rm-round" onPress={() => void send({ type: 'stop' })}><IconStop /></Key> : <span className="rm-round" aria-hidden="true" />}
        </header>
        <div className="rm-said">
          <p className="rm-note" role="status">{note}</p>
          {problem && !held && <p className="rm-problem" role="alert">{problem}</p>}
        </div>

        <div className="rm-now">
          <div className="rm-art" aria-hidden="true">
            {picture ? <img src={picture} alt="" onError={(e) => { e.currentTarget.hidden = true }} /> : d.kind === 'tv' ? <IconTv /> : <IconDevices />}
          </div>
          {d.title && !d.hidden && s.status !== 'idle' && <p className="rm-title">{d.title}</p>}
          {!can.play && !can.stop && <p className="rm-hint">{can.keys ? t('Use the arrows to move around over there.') : t('Start something there, or send something from here with “Play on”.')}</p>}
          {player === 'book' && length > 0 && <p className="rm-hint">{t('{n}% through', { n: Math.round(100 * now / length) })}</p>}
          {choices && <button type="button" className="rm-key rm-chip rm-options" aria-expanded={more} onClick={() => { tapFelt(); setMore(!more) }}>{t('Options')}</button>}
          <div className={'rm-more' + (more ? ' open' : '')} inert={held}>
            {!d.hidden && can.play && can.audio && (
              <Choice label={t('Audio')} value={s.audio ?? ''} onPick={(audio) => void send({ type: 'audio', audio })}>
                {!s.audio && <option value="" disabled />}
                {s.audioTracks!.map((x, i) => <option key={x.id} value={x.id}>{trackWords(x, i)}</option>)}
              </Choice>
            )}
            {!d.hidden && can.play && can.subtitles && (
              <Choice label={t('Subtitles')} value={s.subtitle ?? 'off'} onPick={(subtitle) => void send({ type: 'subtitle', subtitle })}>
                <option value="off">{t('Off')}</option>
                {s.subtitleTracks!.map((x, i) => <option key={x.id} value={x.id}>{trackWords(x, i)}</option>)}
              </Choice>
            )}
            {!d.hidden && can.rate && (
              <Choice label={t('Speed')} value={String(s.rate ?? 1)} onPick={(rate) => void send({ type: 'rate', rate: Number(rate) })}>
                {[...new Set([...SPEEDS.filter((x) => x <= fastest), s.rate ?? 1])].sort((a, b) => a - b).map((x) => <option key={x} value={String(x)}>{x === 1 ? t('Normal') : `${x}×`}</option>)}
              </Choice>
            )}
            <Queue d={d} send={send} />
            {typing && <Typing d={d} send={send} />}
          </div>
        </div>

        {deck && (
          // Pictures of directions and of time stay as they are in a right-to-left language.
          <div className="rm-deck" inert={held} dir="ltr">
            {(can.keys || can.seek) && (
              <div className="rm-hands">
                {can.seek && (
                  <div className="rm-line rm-seek">
                    <span aria-hidden="true">{clock(now)}</span>
                    <Slider value={Math.floor(now)} max={Math.max(1, Math.floor(length))} step={1} stateAt={d.stateAt} label={t('Position on {name}', { name: d.name })}
                      text={(v) => t('{now} of {total}', { now: clock(v), total: clock(length) })} onSet={(positionSec) => void send({ type: 'seek', positionSec })} />
                    <span aria-hidden="true">{clock(length)}</span>
                  </div>
                )}
                {can.keys && (
                  <div className="rm-keys" role="group" aria-label={t('Keys')}>
                    <div className="rm-pad">
                      <Key repeat label={t('Up')} cls="up" onPress={() => press('up')}><IconUp /></Key>
                      <Key repeat label={t('Left')} cls="left" onPress={() => press('left')}><IconLeft /></Key>
                      <Key label={t('Select')} cls="ok" onPress={() => press('select')}>{t('OK')}</Key>
                      <Key repeat label={t('Right')} cls="right" onPress={() => press('right')}><IconRight /></Key>
                      <Key repeat label={t('Down')} cls="down" onPress={() => press('down')}><IconDown /></Key>
                    </div>
                    <div className="rm-nav">
                      <Key label={t('Back')} onPress={() => press('back')}><IconBack /><span>{t('Back')}</span></Key>
                      <Key label={t('Home')} onPress={() => press('home')}><IconHome /><span>{t('Home')}</span></Key>
                      <Key label={t('Menu')} onPress={() => press('menu')}><IconMenu /><span>{t('Menu')}</span></Key>
                    </div>
                  </div>
                )}
              </div>
            )}
            <div className="rm-media">
              {can.play && (
                <div className="rm-transport">
                  {can.step ? <Key label={before} cls="rm-round" onPress={() => void send({ type: 'previous' })}><IconPrev /></Key> : null}
                  {can.seek && <Key label={t('Back {n} seconds', { n: 10 })} cls="rm-round rm-jump" onPress={() => void send({ type: 'seek', bySec: -10 })}>−10</Key>}
                  <Key label={playing ? t('Pause') : t('Play')} cls="rm-play" onPress={() => void send({ type: playing ? 'pause' : 'resume' })}>{playing ? <IconPause /> : <IconPlay />}</Key>
                  {can.seek && <Key label={t('Forward {n} seconds', { n: 30 })} cls="rm-round rm-jump" onPress={() => void send({ type: 'seek', bySec: 30 })}>+30</Key>}
                  {can.step ? <Key label={after} cls="rm-round" onPress={() => void send({ type: 'next' })}><IconNext /></Key> : null}
                </div>
              )}
              {can.volume && (
                <div className="rm-line rm-volume">
                  <Key label={s.muted ? t('Unmute') : t('Mute')} cls="rm-round" pressed={!!s.muted} onPress={() => void send({ type: 'mute', muted: !s.muted })}>{s.muted ? <IconMute /> : <IconVolume />}</Key>
                  <Key repeat label={t('Volume down')} cls="rm-round" onPress={() => louder(-5)}><IconMinus /></Key>
                  <Slider value={s.muted ? 0 : volume} max={100} step={5} stateAt={d.stateAt} spaced label={t('Volume on {name}', { name: d.name })}
                    text={(v) => `${v}%`} onSet={(v) => void send({ type: 'volume', level: v / 100 })} />
                  <Key repeat label={t('Volume up')} cls="rm-round" onPress={() => louder(5)}><IconPlus /></Key>
                </div>
              )}
            </div>
          </div>
        )}
      </div>
    </div>,
    document.body)
}
