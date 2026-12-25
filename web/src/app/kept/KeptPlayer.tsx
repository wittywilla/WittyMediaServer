// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Plays a title from this device: the file kept here, its subtitles and chapters, with the player's own controls
// (player/bar). It asks the server for nothing. Where the person gets to is kept here, and told to the server once it can
// be reached (keeper.ts).
import { useCallback, useEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent } from 'react'
import { useNavigate, useParams } from 'react-router-dom'
import { t } from '../../i18n'
import { DOUBLE_TAP_MS, isFinger, pictureTap, sideOf, tapRun, type TapRun } from '../../player/gestures'
import { SkipMark, useSkipMark } from '../../player/SkipMark'
import { globalView } from '../../player/viewPrefs'
import { useTvMode } from '../../tvmode/mode'
import { Button } from '../../ui/Button'
import { EmptyState } from '../../ui/EmptyState'
import { isBackKey } from '../../ui/spatial'
import { useMedia } from '../../ui/useMedia'
import { keepMuted, keepVolume, mutedKept, volumeKept } from '../music/prefs'
import { barKey, stepSpeed } from '../player/bar/keys'
import { SimpleChrome } from '../player/bar/SimpleChrome'
import { TilePicker, type Tile } from '../player/bar/TilePicker'
import { VideoChrome, type ChromeHandle } from '../player/bar/VideoChrome'
import { progressOf, trackName } from '../player/media'
import { usePlayerHostActions } from '../player/PlayerHost'
import { trackWords } from '../player/streaming'
import { useSession } from '../session'
import { useTitle } from '../ui/a11y'
import { Spinner } from '../ui/parts'
import { keepPlace, tellPlace, timeHere } from './keeper'
import { keyOf, nextKept, playable, type Kept } from './model.ts'
import { filmOf, getExtras, listKept, type Words } from './store.ts'
import { howKept } from './words'
import '../player/player.css'
import './kept.css'

const SPEEDS = [0.5, 0.75, 1, 1.25, 1.5, 2]
const SAVE_MS = 5000

type Loaded = { k: Kept; film: string; words: (Words & { url: string })[]; marks: { start: number; name: string }[]; next?: Kept }

/** The page in the app (/downloads/:item). Whatever the app was playing makes way for it. */
export default function KeptPlay() {
  const { item = '' } = useParams()
  const { me } = useSession()
  const { close } = usePlayerHostActions()
  useEffect(() => { close() }, [close])
  return <KeptPlayer key={item} account={me!.id} item={item} />
}

export function KeptPlayer({ account, item }: { account: string; item: string }) {
  const navigate = useNavigate()
  const [on, setOn] = useState<Loaded | null>(null)
  const [no, setNo] = useState<string | null>(null)
  const leave = useCallback(() => { if ((window.history.state?.idx ?? 0) > 0) void navigate(-1); else void navigate('/downloads', { replace: true }) }, [navigate])
  useEffect(() => {
    let live = true
    const urls: string[] = []
    const url = (b: Blob) => { const u = URL.createObjectURL(b); urls.push(u); return u }
    void (async () => {
      const key = keyOf(account, item), now = await timeHere()
      const all = await listKept(account), k = all.find((x) => x.key === key)
      if (!k) { if (live) setNo(t('This title isn’t on this device.')); return }
      if (!playable(k, now)) { if (live) setNo(howKept(k, now)); return }
      const [film, extras] = await Promise.all([filmOf(key), getExtras(key)])
      if (!live) return
      setOn({ k, film: url(film), words: extras.words.map((w) => ({ ...w, url: url(new Blob([w.text], { type: 'text/vtt' })) })), marks: extras.chapters, next: nextKept(k, all, now) })
    })().catch(() => { if (live) setNo(t('The file can’t be read. Remove this download and download it again.')) })
    return () => { live = false; urls.forEach((u) => URL.revokeObjectURL(u)) }
  }, [account, item])
  if (no !== null) return <div className="kp-page"><EmptyState title={t('This can’t be played here')} text={no} action={<Button variant="primary" onClick={leave}>{t('Back')}</Button>} /></div>
  return on ? <Player {...on} leave={leave} /> : <div className="ap ap-full"><Spinner /></div>
}

const typing = (target: EventTarget) => /^(INPUT|TEXTAREA|SELECT)$/.test((target as HTMLElement).tagName)

function Player({ k, film, words, marks, next, leave }: Loaded & { leave: () => void }) {
  const navigate = useNavigate()
  const video = useRef<HTMLVideoElement | null>(null)
  const root = useRef<HTMLDivElement | null>(null)
  const chrome = useRef<ChromeHandle | null>(null)
  const [look] = useState(globalView)
  const [time, setTime] = useState({ now: k.positionMs / 1000, duration: (k.runtimeMs ?? 0) / 1000, paused: true })
  const [sound, setSound] = useState({ muted: mutedKept(), volume: volumeKept() })
  const [speed, setSpeed] = useState(1)
  const [full, setFull] = useState(false)
  const [shown, setShown] = useState(true)
  const [broken, setBroken] = useState(false)
  const [picker, setPicker] = useState<'words' | 'speed' | null>(null)
  const [sub, setSub] = useState<number>(() => words.findIndex((w) => w.default && !w.commentary))
  const tv = useTvMode()
  const wide = useMedia('(min-width: 901px) and (pointer: fine)')
  const detailed = !tv && (look.controls === 'detailed' || (look.controls === 'auto' && wide))
  useTitle(k.title)

  // ---------------------------------------------------------------- the place
  const saved = useRef(0)
  const save = useCallback((tell = false) => {
    const v = video.current
    if (!v || v.readyState === 0) return
    saved.current = Date.now()
    const p = progressOf(v.currentTime, v.duration)
    void keepPlace(k.key, p.positionMs, !!p.watched).then(() => (tell ? tellPlace(k.key) : undefined)).catch(() => {})
  }, [k.key])
  useEffect(() => {
    const hidden = () => { if (document.visibilityState === 'hidden') save() }
    document.addEventListener('visibilitychange', hidden)
    window.addEventListener('pagehide', hidden)
    return () => { document.removeEventListener('visibilitychange', hidden); window.removeEventListener('pagehide', hidden) }
  }, [save])

  // ---------------------------------------------------------------- playing
  useEffect(() => {
    const v = video.current
    if (!v) return
    v.volume = sound.volume
    v.muted = sound.muted
    root.current?.focus({ preventScroll: true })
    // Near the end it is over: from the start then.
    const begin = () => { const at = k.positionMs / 1000; if (at > 0 && at < v.duration * 0.95) v.currentTime = at; void v.play().catch(() => {}) }
    if (v.readyState > 0) begin(); else v.addEventListener('loadedmetadata', begin, { once: true })
    return () => { v.removeEventListener('loadedmetadata', begin); save(true) }
  }, []) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    const tracks = video.current?.textTracks
    if (tracks) for (let i = 0; i < tracks.length; i++) tracks[i].mode = i === sub ? 'showing' : 'disabled'
  }, [sub])
  const seek = (s: number) => { const v = video.current; if (!v || v.readyState === 0) return; v.currentTime = Math.max(0, Math.min(v.duration || 0, s)); wake() }
  const seekBy = (s: number) => seek((video.current?.currentTime ?? 0) + s)
  const toggle = () => { const v = video.current; if (!v) return; if (v.paused) void v.play().catch(() => {}); else v.pause() }
  const setVolume = (volume: number) => { const v = video.current; if (!v) return; v.volume = Math.max(0, Math.min(1, volume)); v.muted = false; setSound({ volume: v.volume, muted: false }); keepVolume(v.volume); keepMuted(false) }
  const mute = () => { const v = video.current; if (!v) return; v.muted = !v.muted; setSound((s) => ({ ...s, muted: v.muted })); keepMuted(v.muted) }
  const pace = (x: number) => { if (video.current) video.current.playbackRate = x; setSpeed(x) }
  // For the keys of a headset and the lock screen.
  useEffect(() => {
    const m = navigator.mediaSession
    if (!m) return
    m.metadata = new MediaMetadata({ title: k.title, artist: k.show ?? '' })
    const set = (a: MediaSessionAction, f: (() => void) | null) => { try { m.setActionHandler(a, f) } catch { /* not one of this browser's */ } }
    set('play', () => void video.current?.play()); set('pause', () => video.current?.pause()); set('seekbackward', () => seekBy(-10)); set('seekforward', () => seekBy(30))
    return () => { m.metadata = null; for (const a of ['play', 'pause', 'seekbackward', 'seekforward'] as const) set(a, null) }
  }, []) // eslint-disable-line react-hooks/exhaustive-deps

  // ---------------------------------------------------------------- full screen
  type AnyVideo = HTMLVideoElement & { webkitEnterFullscreen?: () => void }
  const canFull = !!document.documentElement.requestFullscreen || typeof (HTMLVideoElement.prototype as AnyVideo).webkitEnterFullscreen === 'function'
  const fullscreen = () => {
    if (document.fullscreenElement) void document.exitFullscreen().catch(() => {})
    else if (root.current?.requestFullscreen) void root.current.requestFullscreen().catch(() => {})
    else (video.current as AnyVideo | null)?.webkitEnterFullscreen?.()
  }
  useEffect(() => {
    const heard = () => setFull(!!document.fullscreenElement)
    document.addEventListener('fullscreenchange', heard)
    return () => { document.removeEventListener('fullscreenchange', heard); if (document.fullscreenElement) void document.exitFullscreen().catch(() => {}) }
  }, [])

  // ---------------------------------------------------------------- the controls come and go
  const hide = useRef(0)
  const wake = () => {
    setShown(true)
    window.clearTimeout(hide.current)
    if (look.hideAfter <= 0) return
    const go = () => { if (document.activeElement?.matches('.pb :focus-visible')) hide.current = window.setTimeout(go, look.hideAfter * 1000); else if (!video.current?.paused && !chrome.current?.menuOpen()) setShown(false) }
    hide.current = window.setTimeout(go, look.hideAfter * 1000)
  }
  useEffect(() => { if (time.paused) setShown(true); else wake() }, [time.paused]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => () => window.clearTimeout(hide.current), [])

  const keys = (e: KeyboardEvent) => {
    if (picker || e.defaultPrevented || (e.target as Element).closest?.('.modal-backdrop')) return
    wake()
    const onPicture = e.target === root.current
    const take = (f: () => void) => { e.preventDefault(); f() }
    if (e.key === 'Escape' && document.fullscreenElement) return take(fullscreen)
    if (isBackKey(e) || e.key === 'Escape') return take(leave)
    // OK on the picture: to the controls. On a control, it presses that.
    if (onPicture && e.key === 'Enter') return take(() => requestAnimationFrame(() => root.current?.querySelector<HTMLElement>('.pbs-play, .pb-play')?.focus({ preventScroll: true })))
    if ((!onPicture && (e.key === ' ' || e.key === 'Enter')) || typing(e.target)) return
    const asks = barKey(e, onPicture)
    if (asks?.do === 'seek') return take(() => seekBy(asks.by))
    if (asks?.do === 'volume') return tv ? undefined : take(() => setVolume(sound.volume + asks.by))
    if (asks?.do === 'mute') return take(mute)
    if (asks?.do === 'speed') return take(() => pace(stepSpeed(SPEEDS, speed, asks.step)))
    if (asks?.do === 'fullscreen' && canFull) return take(fullscreen)
    if (asks?.do === 'help' && detailed) return take(() => chrome.current?.open('help'))
    if (e.key === ' ' || e.key === 'k' || e.key === 'MediaPlayPause') return take(toggle)
    if (e.key === 'MediaRewind') return take(() => seekBy(-10))
    if (e.key === 'MediaFastForward') return take(() => seekBy(30))
  }

  // A press on the picture, by the rule every player keeps (player/gestures.ts).
  const run = useRef<TapRun | null>(null), pointer = useRef('mouse'), guard = useRef(0)
  const skips = useSkipMark()
  const press = (e: PointerEvent<HTMLVideoElement>) => {
    if (e.button > 0) return
    pointer.current = e.pointerType
    const box = e.currentTarget.getBoundingClientRect(), finger = isFinger(e.pointerType)
    if (finger) {
      const x = (e.clientX - box.left) / Math.max(1, box.width)
      const step = tapRun(run.current, { at: e.timeStamp, side: sideOf(document.dir === 'rtl' ? 1 - x : x) })
      run.current = step.run
      if (step.skip) {
        seekBy(step.by)
        if (step.begins && !time.paused) setShown(false)
        skips.show({ side: step.skip < 0 ? 'left' : 'right', total: step.total, x, y: (e.clientY - box.top) / Math.max(1, box.height) })
        return
      }
    }
    const did = pictureTap({ pointerType: e.pointerType, hidden: !shown, paused: time.paused, menuOpen: false, onBar: e.clientY > box.bottom - box.height / 5 })
    if (did === 'show') {
      wake()
      const el = root.current
      if (el && finger) { el.dataset.guard = ''; window.clearTimeout(guard.current); guard.current = window.setTimeout(() => delete el.dataset.guard, DOUBLE_TAP_MS + 50) }
    } else if (did === 'hide') setShown(false)
    else if (did === 'toggle-play') { toggle(); wake() }
  }

  const names = trackWords()
  const tiles: Tile[] = picker === 'speed' ? SPEEDS.map((x, id) => ({ id, title: x === 1 ? t('Normal') : `${x}×`, active: x === speed }))
    : [{ id: -1, title: t('Off'), active: sub < 0 }, ...words.map((w, id) => ({ id, title: trackName({ ...w, index: id, codec: 'webvtt' }, id, names), active: id === sub }))]
  const closePicker = () => { setPicker(null); requestAnimationFrame(() => root.current?.focus({ preventScroll: true })) }
  const shared = {
    shown, title: k.show ?? k.title, sub: [k.show ? [k.at, k.title].filter(Boolean).join(' · ') : k.year ? String(k.year) : '', t('On this device')].filter(Boolean),
    onBack: leave, onNextEpisode: next ? () => void navigate('/downloads/' + encodeURIComponent(next.item), { replace: true }) : undefined,
    now: time.now, duration: time.duration, buffered: time.duration, marks, seekBar: look.seekBar, chapterMarks: look.chapterMarks, onSeek: seek,
    paused: time.paused, onToggle: toggle, onSeekBy: seekBy, onSubtitles: words.length ? () => setPicker('words') : undefined,
    speed: { now: speed, all: SPEEDS, pick: pace }, fullscreen: full, onFullscreen: fullscreen,
  }
  return (
    <div ref={root} tabIndex={-1} className={'ap ap-full' + (shown ? ' ap-shown' : '')} role="dialog" aria-modal="true" aria-label={k.title} onKeyDown={keys}
      onPointerMove={(e) => { if (!isFinger(e.pointerType)) wake() }}>
      <video ref={video} src={film} playsInline preload="auto" style={{ '--sub-scale': look.subtitleSize } as CSSProperties} className={'ap-video ap-sub-' + look.subtitleStyle + (look.picture === 'fill' ? ' ap-fill' : '')}
        onPointerUp={press} onDoubleClick={() => { if (!isFinger(pointer.current) && canFull) fullscreen() }}
        onTimeUpdate={(e) => { const v = e.currentTarget; setTime((was) => ({ ...was, now: v.currentTime, duration: v.duration || was.duration })); if (!v.paused && Date.now() - saved.current > SAVE_MS) save() }}
        onDurationChange={(e) => { const { duration } = e.currentTarget; setTime((was) => ({ ...was, duration: duration || was.duration })) }}
        onPlay={() => setTime((was) => ({ ...was, paused: false }))} onPause={() => { setTime((was) => ({ ...was, paused: true })); save(true) }} onEnded={() => save(true)} onError={() => setBroken(true)}>
        {words.map((w, n) => <track key={n} kind="subtitles" src={w.url} srcLang={w.language} label={trackName({ ...w, index: n, codec: 'webvtt' }, n, names)} />)}
      </video>
      <SkipMark mark={skips.mark} />
      {broken ? <div className="ap-failed"><EmptyState title={t('This can’t be played here')} text={t('The file can’t be read. Remove this download and download it again.')} action={<Button variant="primary" onClick={leave}>{t('Back')}</Button>} /></div>
        : detailed ? <VideoChrome ref={chrome} {...shared} muted={sound.muted} volume={sound.volume} onMute={mute} onVolume={setVolume} />
          : <SimpleChrome ref={chrome} {...shared} onSpeed={() => setPicker('speed')} canFullscreen={canFull} />}
      {picker && <TilePicker heading={picker === 'speed' ? t('Speed') : t('Subtitles')} tiles={tiles} onClose={closePicker} onPick={(id) => { if (picker === 'speed') pace(SPEEDS[id]); else setSub(id) }} />}
    </div>
  )
}
