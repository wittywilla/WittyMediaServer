// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The app's player for films, episodes, videos and music: asks the server how to play the title (startPlayback, with
// what this browser plays), plays the answer (the file as it is, or HLS through hls.js where the browser doesn't play
// HLS itself), keeps the person's place (saveProgress) and tells the server when it stops (stopPlayback). The host
// (PlayerHost) draws it full screen on its own page, or as a small bar in the corner elsewhere, as the same element.
// Loaded only when something plays: hls.js only when a stream needs it.

import { useCallback, useEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type ReactNode } from 'react'
import { t } from '../../i18n'
import { IconCheck, IconClose, IconExpand, IconNext, IconPrev } from '../../icons'
import { advanceQueue, changeQueue, getItem, moveInQueue, removeFromQueue, saveProgress, setQueueCurrent, startPlayback, stopPlayback, type Item, type Playback, type Queue, type QueueDirection } from '../api/client.generated'
import type { Http } from '../api/http'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { thisDevice } from './device'
import { clock, isHls, progressOf, SAVE_EVERY_MS, soundOnly, trackName } from './media'
import { canStep, currentIndex, entryLine, isPlaying, moveTo, nextRepeat, previousOrRestart } from './queue'
import { useQueue } from './useQueue'
import type { PlayerView } from './PlayerHost'
import { isBackKey } from '../../ui/spatial'
import './player.css'

type Hls = { loadSource: (url: string) => void; attachMedia: (m: HTMLMediaElement) => void; destroy: () => void }
type Chosen = { audioTrack?: number; subtitleTrack?: number }

// As the Rust client: back 10 seconds and on 30, and the controls go after three seconds of playing untouched.
const BACK_S = 10
const FORWARD_S = 30
const HIDE_AFTER_MS = 3000
const SPEEDS = [0.5, 0.75, 1, 1.25, 1.5, 2]

export default function MediaPlayer({ http, itemId, resume, view }: { http: Http; itemId: string; resume: boolean; view: PlayerView }) {
  const video = useRef<HTMLVideoElement | null>(null)
  const hls = useRef<Hls | null>(null)
  const [item, setItem] = useState<Item | null>(null)
  const [playback, setPlayback] = useState<Playback | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [time, setTime] = useState({ now: 0, duration: 0, paused: true, waiting: true })
  const [shownSub, setShownSub] = useState<number | null>(null)
  const [speed, setSpeed] = useState(1)
  const [shown, setShown] = useState(true)
  const [sheet, setSheet] = useState<Tab | null>(null)
  // The panel gives the focus back to what opened it when it closes, so a remote and a screen reader stay in place.
  const opener = useRef<HTMLElement | null>(null)
  const openSheet = (tab: Tab) => { opener.current = document.activeElement as HTMLElement | null; setSheet(tab) }
  const closeSheet = () => {
    setSheet(null)
    requestAnimationFrame(() => { const to = opener.current?.isConnected ? opener.current : root.current; to?.focus({ preventScroll: true }) })
  }
  const hide = useRef<ReturnType<typeof setTimeout> | null>(null)
  const current = useRef<Playback | null>(null)
  const lastSave = useRef(0)
  // The title playing now: the one asked for, until the queue moves on to another.
  const [nowItem, setNowItem] = useState(itemId)
  const now = useRef(itemId)
  const q = useQueue(http)

  // Asks the server for the title at a place, with the tracks chosen, and plays the answer.
  const start = useCallback(async (positionMs: number | undefined, chosen: Chosen = {}, given?: Playback) => {
    setFailed(null)
    const was = current.current
    try {
      const p = given ?? await startPlayback(http, now.current, { device: thisDevice(), ...(positionMs === undefined ? {} : { positionMs }), ...chosen })
      if (was && was.id !== p.id) void stopPlayback(http, was.id).catch(() => {})
      current.current = p
      setPlayback(p)
      setShownSub(p.subtitleTrack ?? p.subtitleTracks.find((s) => s.default && s.url)?.index ?? null)
      const v = video.current
      if (!v) return
      hls.current?.destroy()
      hls.current = null
      v.removeAttribute('src')
      if (isHls(p) && !v.canPlayType('application/vnd.apple.mpegurl')) {
        const { default: Hls } = await import('hls.js')
        const h = new Hls({ startPosition: p.positionMs / 1000 }) as unknown as Hls
        h.loadSource(p.url)
        h.attachMedia(v)
        hls.current = h
      } else {
        v.src = p.url
        const at = () => { v.currentTime = p.positionMs / 1000; v.removeEventListener('loadedmetadata', at) }
        v.addEventListener('loadedmetadata', at)
      }
      void v.play().catch(() => { /* the browser wants a press first: the play button is there */ })
    } catch (e) { setFailed(e) }
  }, [http])

  // Another title, in the same player: the place in this one kept, then that one played (the answer given, or asked for).
  const switchTo = useCallback(async (next: string, given?: Playback) => {
    const m = video.current
    if (m && current.current) void saveProgress(http, now.current, progressOf(m.currentTime, m.duration)).catch(() => {})
    now.current = next
    setNowItem(next)
    setItem(null)
    getItem(http, next).then((i) => { if (now.current === next) setItem(i) }, () => {})
    await start(given ? given.positionMs : undefined, {}, given)
  }, [http, start])

  // The queue's next or previous entry, as the server works it out (repeat and shuffle are its). At its end, it stops.
  const step = useCallback(async (direction: QueueDirection) => {
    const queue = q.latest.current
    if (!queue?.current) return
    try {
      const r = await advanceQueue(http, { direction, from: queue.current, device: thisDevice() }, { version: queue.version })
      q.take(r.queue)
      const entry = r.queue.items[currentIndex(r.queue)]
      if (r.playback && entry) await switchTo(entry.itemId, r.playback)
    } catch (e) { setFailed(e) }
  }, [http, q, switchTo])
  const playEntry = useCallback(async (entryId: string) => {
    const entry = q.latest.current?.items.find((e) => e.entryId === entryId)
    if (!entry) return
    await q.change((version) => setQueueCurrent(http, { entryId }, { version }))
    await switchTo(entry.itemId)
  }, [http, q, switchTo])

  // The title and the first answer; when it goes, the server is told it stopped and where it got to.
  useEffect(() => {
    let on = true
    getItem(http, itemId).then((i) => { if (on) setItem(i) }, () => {})
    void start(resume ? undefined : 0)
    return () => {
      on = false
      const v = video.current
      if (v && current.current) void saveProgress(http, now.current, progressOf(v.currentTime, v.duration)).catch(() => {})
      if (current.current) void stopPlayback(http, current.current.id).catch(() => {})
      current.current = null
      hls.current?.destroy()
      hls.current = null
    }
  }, [http, itemId]) // eslint-disable-line react-hooks/exhaustive-deps

  // Where it is, for the controls, and the person's place kept every so often, on pause and at the end.
  useEffect(() => {
    const v = video.current
    if (!v) return
    const keep = (force: boolean) => {
      if (!current.current || (!force && Date.now() - lastSave.current < SAVE_EVERY_MS)) return
      lastSave.current = Date.now()
      void saveProgress(http, now.current, progressOf(v.currentTime, v.duration)).catch(() => {})
    }
    const upd = () => setTime({ now: v.currentTime, duration: v.duration || (current.current?.runtimeMs ?? 0) / 1000, paused: v.paused, waiting: v.readyState < 3 && !v.paused })
    const tick = () => { upd(); keep(false) }
    const paused = () => { upd(); keep(true) }
    // At its end, the queue's next entry, when this title is the queue's and it has one.
    const ended = () => { paused(); if (isPlaying(q.latest.current, now.current) && canStep(q.latest.current).next) void step('next') }
    // The browser couldn't play what it was given: said, with a try again that asks the server afresh.
    const broke = () => { if (v.error && current.current) setFailed(new Error(t('This browser couldn’t play it.'))) }
    const events: [string, () => void][] = [['error', broke], ['timeupdate', tick], ['pause', paused], ['ended', ended], ['play', upd], ['playing', upd], ['waiting', upd], ['durationchange', upd], ['seeked', upd]]
    events.forEach(([e, f]) => v.addEventListener(e, f))
    return () => events.forEach(([e, f]) => v.removeEventListener(e, f))
  }, [http, itemId, q.latest, step])

  // Subtitles the browser draws (a sidecar WebVTT): shown or hidden here, with no new request.
  useEffect(() => {
    const v = video.current
    if (!v) return
    for (let i = 0; i < v.textTracks.length; i++) {
      const tt = v.textTracks[i]
      tt.mode = String(shownSub) === tt.id ? 'showing' : 'disabled'
    }
  }, [shownSub, playback])

  const v = () => video.current
  const toggle = () => { const m = v(); if (!m) return; if (m.paused) void m.play().catch(() => {}); else m.pause() }
  const seekBy = (s: number) => { const m = v(); if (m) m.currentTime = Math.max(0, Math.min(m.duration || Infinity, m.currentTime + s)) }
  const here = () => Math.round((v()?.currentTime || 0) * 1000)
  const chooseAudio = (index: number) => void start(here(), { audioTrack: index, subtitleTrack: playback?.subtitleTrack })
  const chooseSubtitle = (index: number | null) => {
    const track = playback?.subtitleTracks.find((s) => s.index === index)
    const burned = playback?.subtitleTrack !== undefined
    // Drawn by the browser: only shown. Burned into the picture: asked for again with it, or without it to take it away.
    if (index === null || track?.url) { setShownSub(index); if (burned) void start(here(), { audioTrack: playback?.audioTrack }); return }
    setShownSub(null)
    void start(here(), { audioTrack: playback?.audioTrack, subtitleTrack: index })
  }
  const chooseSpeed = (x: number) => { const m = v(); if (m) { m.defaultPlaybackRate = x; m.playbackRate = x } setSpeed(x) }

  // The controls show on a press or a key and go after a while of playing, as the Rust client's do.
  const wake = () => {
    setShown(true)
    if (hide.current) clearTimeout(hide.current)
    hide.current = setTimeout(() => { if (!v()?.paused) setShown(false) }, HIDE_AFTER_MS)
  }
  useEffect(() => () => { if (hide.current) clearTimeout(hide.current) }, [])
  useEffect(() => { if (time.paused) setShown(true) }, [time.paused])

  // Keys, as on a remote: on the picture, OK shows the controls and the arrows seek; on the controls, the arrows move
  // between them (tv.ts); Back or Escape goes back to the page with it playing in the corner.
  const root = useRef<HTMLDivElement | null>(null)
  useEffect(() => { if (!view.docked) root.current?.focus({ preventScroll: true }) }, [view.docked])
  const keys = (e: KeyboardEvent) => {
    if (view.docked || sheet || e.defaultPrevented) return
    wake()
    const onPicture = e.target === root.current
    if (isBackKey(e) || e.key === 'Escape') { e.preventDefault(); view.dock(); return }
    if (onPicture && e.key === 'Enter') { e.preventDefault(); requestAnimationFrame(() => root.current?.querySelector<HTMLElement>('.ap-play')?.focus({ preventScroll: true })); return }
    if (!onPicture && (e.key === ' ' || e.key === 'Enter')) return
    if (e.key === ' ' || e.key === 'k') { e.preventDefault(); toggle() }
    else if (onPicture && e.key === 'ArrowLeft') { e.preventDefault(); seekBy(-BACK_S) }
    else if (onPicture && e.key === 'ArrowRight') { e.preventDefault(); seekBy(FORWARD_S) }
  }

  const queue = q.queue
  const inQueue = isPlaying(queue, nowItem)
  const entry = inQueue ? queue!.items[currentIndex(queue)] : undefined
  const title = item?.title || entry?.title || t('Playing')
  const subtitle = entry?.subtitle
  // Sound alone (music, a radio play) is drawn as music: the server says, else the title's kind.
  const sound = playback ? !playback.hasVideo : soundOnly(item?.kind)
  const steps = inQueue ? canStep(queue) : { previous: false, next: false }
  const previous = () => { if (previousOrRestart(time.now) === 'restart' || !steps.previous) { const m = v(); if (m) m.currentTime = 0 } else void step('previous') }
  const queuePanel = queue && (
    <QueueList queue={queue} onPlay={(id) => void playEntry(id)}
      onShuffle={(on) => void q.change((version) => changeQueue(http, { shuffle: on }, { version })).catch(setFailed)}
      onRepeat={() => void q.change((version) => changeQueue(http, { repeat: nextRepeat(queue.repeat) }, { version })).catch(setFailed)}
      onMove={(id, by) => { const to = queue && moveTo(queue, id, by); if (to !== null && to !== undefined) void q.change((version) => moveInQueue(http, id, { index: to }, { version })).catch(setFailed) }}
      onRemove={(id) => void q.change((version) => removeFromQueue(http, id, { version })).catch(setFailed)} />
  )
  const words = { track: (n: number) => t('Track {n}', { n }), forced: t('forced') }
  const left = Math.max(0, time.duration - time.now)
  const audio = playback?.audioTracks.map((a, n) => ({ id: a.index, label: trackName(a, n, words), on: a.index === (playback.audioTrack ?? playback.audioTracks.find((x) => x.default)?.index ?? playback.audioTracks[0].index) })) ?? []
  const subtitles = playback ? [{ id: -1, label: t('Off'), on: shownSub === null && playback.subtitleTrack === undefined },
    ...playback.subtitleTracks.map((s, n) => ({ id: s.index, label: trackName(s, n, words), on: s.index === (shownSub ?? playback.subtitleTrack) }))] : []
  const speeds = SPEEDS.map((x) => ({ id: x, label: x === 1 ? t('Normal') : `${x}×`, on: x === speed }))
  return (
    <div ref={root} tabIndex={view.docked ? undefined : -1} className={'ap' + (view.docked ? ' ap-docked' : ' ap-full') + (sound ? ' ap-sound' : '') + (shown || view.docked ? ' ap-shown' : '')}
      role={view.docked ? undefined : 'dialog'} aria-modal={view.docked ? undefined : true} aria-label={view.docked ? undefined : title}
      onKeyDown={keys} onPointerMove={view.docked ? undefined : wake}>
      <video ref={video} className="ap-video" playsInline preload="auto" aria-hidden={sound || undefined} crossOrigin="use-credentials"
        onClick={view.docked ? undefined : () => (shown ? setShown(false) : wake())}>
        {playback?.subtitleTracks.filter((s) => s.url).map((s, n) => (
          <track key={s.index} id={String(s.index)} kind="subtitles" src={s.url} srcLang={s.language} label={trackName(s, n, words)} />
        ))}
      </video>
      {sound && !view.docked && <div className="ap-sound-title" aria-hidden="true"><span>{title}</span>{subtitle && <span className="ap-sound-sub">{subtitle}</span>}</div>}
      {failed ? <div className="ap-failed"><LoadFailed what={title} why={why(failed)} retry={() => void start(here() || undefined)} /></div> : null}
      {!failed && time.waiting && !view.docked && <div className="ap-wait"><Spinner /></div>}
      {view.docked ? (
        <div className="ap-bar">
          <span className="ap-bar-title">{title}{subtitle && <span className="ap-bar-sub">{subtitle}</span>}</span>
          {inQueue && <button type="button" className="ap-pill" onClick={previous} aria-label={t('Previous')}><IconPrev /></button>}
          <button type="button" className="ap-pill ap-accent" onClick={toggle}>{time.paused ? t('Play') : t('Pause')}</button>
          {inQueue && <button type="button" className="ap-pill" onClick={() => void step('next')} disabled={!steps.next} aria-label={t('Next')}><IconNext /></button>}
          <button type="button" className="ap-pill" onClick={view.expand} aria-label={t('Back to the player')}><IconExpand /></button>
          <button type="button" className="ap-pill" onClick={view.close} aria-label={t('Stop')}><IconClose /></button>
        </div>
      ) : (
        <div className="ap-controls" hidden={!shown}>
          <div className="ap-top">
            <button type="button" className="ap-pill" onClick={view.dock}>{t('Back')}</button>
            <h1 className="ap-title">{title}{subtitle && <span className="ap-title-sub">{subtitle}</span>}</h1>
            {inQueue && <button type="button" className="ap-pill" onClick={() => openSheet('queue')}>{t('Up next')}</button>}
            <button type="button" className="ap-pill" onClick={() => openSheet('audio')} aria-label={t('Audio, subtitles and speed')}>{t('Settings')}</button>
          </div>
          <div className="ap-bottom">
            <div className="ap-times">
              <span>{clock(time.now)}</span>
              {time.duration > 0 && <span aria-label={t('{time} left', { time: clock(left) })}>−{clock(left)}</span>}
            </div>
            <input type="range" className="ap-seek" min={0} max={Math.max(1, Math.round(time.duration))} step={1} value={Math.round(time.now)}
              aria-label={t('Seek')} aria-valuetext={t('{now} of {total}', { now: clock(time.now), total: clock(time.duration) })}
              style={{ '--done': `${time.duration > 0 ? (time.now / time.duration) * 100 : 0}%` } as CSSProperties}
              onChange={(e) => { const m = v(); if (m) m.currentTime = Number(e.target.value) }} />
            <div className="ap-row">
              {inQueue && <button type="button" className="ap-pill ap-step" onClick={previous}>{t('Previous')}</button>}
              <button type="button" className="ap-pill ap-accent ap-play" onClick={toggle}>{time.paused ? t('Play') : t('Pause')}</button>
              {inQueue && <button type="button" className="ap-pill ap-step" onClick={() => void step('next')} disabled={!steps.next}>{t('Next')}</button>}
              <button type="button" className="ap-pill ap-step" onClick={() => seekBy(-BACK_S)} aria-label={t('Back {n} seconds', { n: BACK_S })}>−{BACK_S} s</button>
              <button type="button" className="ap-pill ap-step" onClick={() => seekBy(FORWARD_S)} aria-label={t('Forward {n} seconds', { n: FORWARD_S })}>+{FORWARD_S} s</button>
            </div>
          </div>
        </div>
      )}
      {sheet && !view.docked && (
        <Sheet tab={sheet} onTab={setSheet} onClose={closeSheet}
          lists={{ audio: [audio, chooseAudio], subtitles: [subtitles, (id) => chooseSubtitle(id < 0 ? null : id)], speed: [speeds, chooseSpeed] }}
          queue={inQueue ? queuePanel : undefined} />
      )}
    </div>
  )
}

type Tab = 'audio' | 'subtitles' | 'speed' | 'queue'
type ListTab = Exclude<Tab, 'queue'>
type Choice = { id: number; label: string; on: boolean }
const TABS: [Tab, string][] = [['queue', 'Up next'], ['audio', 'Audio'], ['subtitles', 'Subtitles'], ['speed', 'Speed']]

// Audio, subtitles and speed, in a panel down the right with the picture still going behind it (the Rust client's sheet).
// With a queue, its tab comes first: what plays next, to play, move or take out.
function Sheet({ tab, onTab, onClose, lists, queue }: { tab: Tab; onTab: (t: Tab) => void; onClose: () => void; lists: Record<ListTab, [Choice[], (id: number) => void]>; queue?: ReactNode }) {
  const box = useRef<HTMLDivElement | null>(null)
  useEffect(() => { box.current?.querySelector<HTMLElement>('[aria-checked="true"], [role="menuitemradio"], .ap-queue button')?.focus({ preventScroll: true }) }, [tab])
  const tabs = TABS.filter(([k]) => k !== 'queue' || queue)
  const [list, pick] = tab === 'queue' ? [[], () => {}] as [Choice[], (id: number) => void] : lists[tab]
  const keys = (e: KeyboardEvent) => {
    if (e.key === 'Escape' || isBackKey(e)) { e.preventDefault(); e.stopPropagation(); onClose(); return }
    const all = [...(box.current?.querySelectorAll<HTMLElement>('[role="menuitemradio"]') ?? [])]
    const i = all.indexOf(document.activeElement as HTMLElement)
    const to = e.key === 'ArrowDown' ? i + 1 : e.key === 'ArrowUp' ? i - 1 : -2
    if (to > -2 && all.length) { e.preventDefault(); all[(to + all.length) % all.length].focus() }
  }
  return (
    <>
      {/* The picture behind, dimmed: pressing it puts the panel away, as the Rust client's does. */}
      <button type="button" className="ap-dim" tabIndex={-1} aria-label={t('Close settings')} onClick={onClose} />
      <div className="ap-sheet" ref={box} role="dialog" aria-modal="true" aria-label={t('Playback settings')} onKeyDown={keys}>
        <div className="ap-tabs" role="tablist">
          {tabs.map(([k, label]) => (
            <button key={k} type="button" role="tab" aria-selected={k === tab} className={'ap-tab' + (k === tab ? ' on' : '')} onClick={() => onTab(k)}>{t(label)}</button>
          ))}
        </div>
        {tab === 'queue' && queue ? queue : (
          <div className="ap-list" role="menu" aria-label={t(TABS.find(([k]) => k === tab)![1])}>
            {list.length ? list.map((c) => (
              <button key={c.id} type="button" role="menuitemradio" aria-checked={c.on} className={'ap-choice' + (c.on ? ' on' : '')} onClick={() => pick(c.id)}>
                <span>{c.label}</span>{c.on && <IconCheck />}
              </button>
            )) : <p className="ap-none">{t('Nothing here to choose from.')}</p>}
          </div>
        )}
      </div>
    </>
  )
}

// The queue: Shuffle and Repeat first, then every entry in order. Those already played stand above the one playing,
// dimmed, so someone can go back to one. Each is pressed to play it; all but the one playing have Move up, Move down
// and Remove, as buttons a remote and a screen reader reach (no dragging needed).
function QueueList({ queue, onPlay, onMove, onRemove, onShuffle, onRepeat }: {
  queue: Queue; onPlay: (id: string) => void; onMove: (id: string, by: -1 | 1) => void; onRemove: (id: string) => void
  onShuffle: (on: boolean) => void; onRepeat: () => void
}) {
  const at = currentIndex(queue)
  const repeat = queue.repeat === 'all' ? t('all') : queue.repeat === 'one' ? t('one') : t('off')
  return (
    <div className="ap-queue-box">
      <div className="ap-queue-modes">
        <button type="button" role="switch" aria-checked={queue.shuffle} className={'ap-choice ap-mode' + (queue.shuffle ? ' on' : '')} onClick={() => onShuffle(!queue.shuffle)}>
          <span>{t('Shuffle')}</span><span className="ap-switch" aria-hidden="true" />
        </button>
        <button type="button" className={'ap-choice ap-mode' + (queue.repeat !== 'off' ? ' on' : '')} onClick={onRepeat}>
          {t('Repeat: {mode}', { mode: repeat })}
        </button>
      </div>
      {at === queue.items.length - 1 && <p className="ap-none">{t('Nothing plays after this.')}</p>}
      <ol className="ap-list ap-queue" aria-label={t('Up next')}>
        {queue.items.map((e, n) => {
          const line = entryLine(e)
          const playing = n === at
          return (
            <li key={e.entryId} className={'ap-queue-row' + (n < at ? ' played' : '') + (playing ? ' now' : '')} aria-current={playing || undefined}>
              <button type="button" className="ap-choice ap-queue-play" onClick={() => onPlay(e.entryId)} aria-label={playing ? t('Now playing: {title}', { title: line }) : t('Play {title}', { title: line })}>
                <span className="ap-queue-title">{e.title}</span>{e.subtitle && <span className="ap-queue-sub">{e.subtitle}</span>}
                {playing && <span className="ap-queue-sub">{t('Now playing')}</span>}
              </button>
              {!playing && <>
                <button type="button" className="ap-pill ap-small" onClick={() => onMove(e.entryId, -1)} disabled={n === 0} aria-label={t('Move {title} up', { title: line })}>↑</button>
                <button type="button" className="ap-pill ap-small" onClick={() => onMove(e.entryId, 1)} disabled={n === queue.items.length - 1} aria-label={t('Move {title} down', { title: line })}>↓</button>
                <button type="button" className="ap-pill ap-small" onClick={() => onRemove(e.entryId)} aria-label={t('Remove {title}', { title: line })}><IconClose /></button>
              </>}
            </li>
          )
        })}
      </ol>
    </div>
  )
}
