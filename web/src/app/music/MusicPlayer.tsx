// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The player for sound: songs, albums, playlists and spoken episodes. The host draws it as the Now playing page on its
// own route and as a bar along the bottom everywhere else, as the same element, so the sound never breaks.
import { lazy, Suspense, useCallback, useEffect, useRef, useState, type CSSProperties, type KeyboardEvent } from 'react'
import { Link, useLocation } from 'react-router-dom'
import { t } from '../../i18n'
import { IconClose, IconDevices, IconDown, IconExpand, IconFull, IconMute, IconNext, IconPause, IconPlay, IconPrev, IconVolume } from '../../icons'
import { Button, IconButton } from '../../ui/Button'
import { isBackKey } from '../../ui/spatial'
import { getItem, getLyrics, getPicturePath, prepareKaraoke, type Lyrics } from '../api/client.generated'
import { BASE, type Http } from '../api/http'
import { clock } from '../player/media'
import type { PlayerView } from '../player/PlayerHost'
import { useMe } from '../session'
import { useRemote, useSteered } from '../remote/RemoteProvider'
import { stateOf, steer } from '../remote/steer'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { Karaoke, useKaraoke } from './Karaoke'
import { isSong, nextEntry, nextRepeat } from './model'
import { FixLyrics } from './FixLyrics'
import { AddToPlaylist } from './Playlist'
import { collapsedKept, keepCollapsed } from './prefs'
import { SoundPanel } from './SoundPanel'
import { useVisualizer, VisualizerSlot } from './VisualizerSlot'
import { QueuePanel } from './QueuePanel'
import { SPEEDS, useEngine, type Engine } from './useEngine'
import '../player/player.css'
import './music.css'

const LyricsPanel = lazy(() => import('../player/LyricsPanel').then((m) => ({ default: m.LyricsPanel })))

const SKIP_S = 15
const SKIP_AHEAD_S = 30
type Panel = 'none' | 'queue' | 'lyrics' | 'karaoke' | 'sound'

const typing = (el: Element | null) => !!el?.closest('input:not([type=range]), textarea, select, [contenteditable=""], [contenteditable="true"]')
const pressable = (el: Element | null) => !!el?.closest('button, a, input, summary, [role="button"], [role="menuitem"], [role="slider"], [role="tab"], [role="checkbox"], [role="switch"]')

export default function MusicPlayer({ http, view }: { http: Http; view: PlayerView }) {
  const [singingParts, setSingingParts] = useState(false)
  const engine = useEngine(http, singingParts)
  const { entry, time, store } = engine
  const q = store.queue
  const itemId = entry?.itemId ?? null
  const song = isSong(entry ?? undefined)
  const [panel, setPanel] = useState<Panel>('none')
  const [singing, setSinging] = useState('')
  const karaoke = useKaraoke(http, song ? itemId : null)
  const inKaraoke = !!itemId && singing === itemId
  const sounding = useCallback((on: boolean) => setSingingParts(on), [])

  // Whether this title can have words: the server says, and looks nothing up online for that.
  const [words, setWords] = useState<{ item: string; lyrics: Lyrics } | null>(null)
  const [fixed, setFixed] = useState(0)
  useEffect(() => {
    if (!itemId || !song) return
    let on = true
    getLyrics(http, itemId).then((lyrics) => { if (on) setWords({ item: itemId, lyrics }) }, () => {})
    return () => { on = false }
  }, [http, itemId, song, fixed, panel])
  const lyrics = itemId && words?.item === itemId ? words.lyrics : null
  const hasWords = !!lyrics
  const me = useMe()
  const [dialog, setDialog] = useState<'none' | 'fix' | 'playlist'>('none')
  const [queued, setQueued] = useState(false)

  // Where the song is from, for the way to its album and its artist.
  const [from, setFrom] = useState<{ item: string; album?: string; artist?: string } | null>(null)
  useEffect(() => {
    if (!itemId || !song || view.docked) return
    let on = true
    void (async () => {
      const album = (await getItem(http, itemId)).parentId
      const artist = album ? (await getItem(http, album)).parentId : undefined
      if (on) setFrom({ item: itemId, album, artist })
    })().catch(() => {})
    return () => { on = false }
  }, [http, itemId, song, view.docked])
  const about = from?.item === itemId ? from : null

  const [visual, setVisual] = useState(false)
  const canVisual = useVisualizer(http, song)
  const visualizing = visual && canVisual && !view.docked

  // In karaoke, the next song's parts are asked for a little after this one starts.
  useEffect(() => {
    if (!singing || singing !== itemId || time.paused) return
    const id = window.setTimeout(() => { const next = nextEntry(store.now()); if (next && isSong(next)) void prepareKaraoke(http, next.itemId, { quick: true }).catch(() => {}) }, 4000)
    return () => window.clearTimeout(id)
  }, [http, singing, itemId, time.paused, store])

  // A disc or a module's screen has its own sound.
  const path = useLocation().pathname
  useEffect(() => { if (/^\/(play\/disc|stream)\//.test(path)) engine.pause() }, [path]) // eslint-disable-line react-hooks/exhaustive-deps

  const [collapsed, setCollapsed] = useState(collapsedKept)
  const collapse = (c: boolean) => { keepCollapsed(c); setCollapsed(c) }
  const fill = () => {
    if (document.fullscreenElement) void document.exitFullscreen().catch(() => {})
    else void root.current?.requestFullscreen?.().catch(() => {})
  }
  // A dialog is drawn outside the player, which a filled screen would hide.
  const over = (d: 'fix' | 'playlist') => { if (document.fullscreenElement) void document.exitFullscreen().catch(() => {}); setDialog(d) }

  const show = (p: Panel) => { setPanel((was) => (was === p && !view.docked ? 'none' : p)); if (view.docked) view.expand() }
  const startKaraoke = () => {
    if (inKaraoke && panel === 'karaoke') { setSinging(''); setPanel('none'); return }
    setSinging(itemId ?? '')
    setPanel('karaoke')
    if (karaoke.state && karaoke.state.state === 'unavailable') void karaoke.prepare()
    engine.play()
  }
  // The next song in karaoke stays in karaoke where it has it.
  useEffect(() => { if (singing && itemId && singing !== itemId) { if (panel === 'karaoke' && karaoke.state) setSinging(itemId) } }, [itemId, karaoke.state, singing, panel])

  const remote = useRemote()
  const tell = () => stateOf(engine.media.current, engine.media.current?.readyState ? time.duration : 0, time.waiting)
  useSteered(itemId ? {
    kind: 'audio', item: itemId,
    state: tell,
    command: (c) => {
      const m = engine.media.current
      if (c.type === 'stop') view.close()
      else if (c.type === 'next') engine.next()
      else if (c.type === 'previous') engine.previous()
      else if (c.type === 'volume') engine.setVolume(c.level ?? engine.volume)
      else if (c.type === 'mute') { if (c.muted === undefined || c.muted !== engine.muted) engine.toggleMute() }
      else if (m && steer(m, c, time.duration) && c.type === 'rate') engine.setSpeed(m.playbackRate)
    },
  } : null, () => engine.media.current, [time.paused, engine.volume, engine.muted])

  // The lock screen and the media keys.
  const actions = useRef(engine)
  actions.current = engine
  useEffect(() => {
    const session = navigator.mediaSession
    if (!session) return
    const handlers: [MediaSessionAction, MediaSessionActionHandler][] = [
      ['play', () => actions.current.play()], ['pause', () => actions.current.pause()], ['stop', () => actions.current.pause()],
      ['nexttrack', () => actions.current.next()], ['previoustrack', () => actions.current.previous()],
      ['seekto', (d) => { if (d.seekTime !== undefined) actions.current.seek(d.seekTime) }],
      ['seekbackward', (d) => actions.current.seekBy(-(d.seekOffset ?? SKIP_S))], ['seekforward', (d) => actions.current.seekBy(d.seekOffset ?? SKIP_AHEAD_S)],
    ]
    const set = (a: MediaSessionAction, h: MediaSessionActionHandler | null) => { try { session.setActionHandler(a, h) } catch { /* not one this browser has */ } }
    handlers.forEach(([a, h]) => set(a, h))
    return () => { handlers.forEach(([a]) => set(a, null)); session.metadata = null; session.playbackState = 'none' }
  }, [])
  useEffect(() => {
    if (!navigator.mediaSession || typeof MediaMetadata === 'undefined' || !entry) return
    navigator.mediaSession.metadata = new MediaMetadata({
      title: entry.title, artist: entry.subtitle ?? '',
      artwork: entry.picture ? [256, 512].map((w) => ({ src: BASE + getPicturePath(entry.picture!, { w }), sizes: w + 'x' + w })) : [],
    })
  }, [entry])
  useEffect(() => { if (navigator.mediaSession) navigator.mediaSession.playbackState = time.paused ? 'paused' : 'playing' }, [time.paused])
  const second = Math.floor(time.now)
  useEffect(() => {
    if (!navigator.mediaSession?.setPositionState || !(time.duration > 0)) return
    try { navigator.mediaSession.setPositionState({ duration: time.duration, position: Math.min(time.now, time.duration), playbackRate: engine.media.current?.playbackRate || 1 }) } catch { /* a length still changing */ }
  }, [second, time.duration, time.paused])

  // Keys, anywhere in the app while this plays, and never while someone types.
  const keys = useRef<(e: globalThis.KeyboardEvent) => void>(() => {})
  keys.current = (e) => {
    if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey) return
    const el = e.target instanceof Element ? e.target : null
    const done = () => e.preventDefault()
    if (e.key === 'MediaPlayPause') { done(); engine.toggle(); return }
    if (e.key === 'MediaPlay') { done(); engine.play(); return }
    if (e.key === 'MediaPause') { done(); engine.pause(); return }
    if (e.key === 'MediaTrackNext') { done(); engine.next(); return }
    if (e.key === 'MediaTrackPrevious') { done(); engine.previous(); return }
    // A dialog over the page has the keys to itself; the full view is this player's own.
    if (typing(el) || el?.closest('[aria-modal="true"]:not(.mu-full)')) return
    const key = e.key.toLowerCase()
    if (e.key === ' ') { if (!pressable(el)) { done(); engine.toggle() } }
    else if (key === 'm') { done(); engine.toggleMute() }
    else if (key === 'l' && (hasWords || panel === 'lyrics')) { done(); show('lyrics') }
    else if (key === 'q') { done(); show('queue') }
    else if (key === 'k' && song && karaoke.state) { done(); if (view.docked) view.expand(); startKaraoke() }
    else if (key === 's' && q) { done(); void engine.changeSettings({ shuffle: !q.shuffle }) }
    else if (key === 'r' && q) { done(); void engine.changeSettings({ repeat: nextRepeat(q.repeat) }) }
    // While it is up the visualizer takes V itself.
    else if (key === 'v' && canVisual && !visualizing) { done(); setVisual(true); if (view.docked) view.expand() }
    else if (key === 'f' && !view.docked) { done(); fill() }
    else if (e.key === ',' || e.key === '.') { done(); engine.seekBy(e.key === '.' ? 10 : -10) }
    else if ((e.key === '<' || e.key === '>') && entry && !song) {
      done()
      const allowed = SPEEDS.filter((x) => x <= 1 || x <= engine.maxSpeed)
      const at = allowed.indexOf(engine.speed)
      engine.setSpeed(allowed[Math.max(0, Math.min(allowed.length - 1, at + (e.key === '>' ? 1 : -1)))])
    } else if (!view.docked && e.key.startsWith('Arrow') && (el === root.current || el === document.body)) {
      done()
      if (e.key === 'ArrowUp' || e.key === 'ArrowDown') root.current?.querySelector<HTMLElement>('.mu-main .mu-play')?.focus()
      else if (e.key === (document.dir === 'rtl' ? 'ArrowLeft' : 'ArrowRight')) engine.next()
      else engine.previous()
    }
  }
  useEffect(() => {
    const on = (e: globalThis.KeyboardEvent) => keys.current(e)
    window.addEventListener('keydown', on)
    return () => window.removeEventListener('keydown', on)
  }, [])

  const root = useRef<HTMLDivElement | null>(null)
  useEffect(() => { if (!view.docked) root.current?.focus({ preventScroll: true }) }, [view.docked])
  const back = (e: KeyboardEvent) => {
    if (view.docked || e.defaultPrevented || (e.key !== 'Escape' && !isBackKey(e))) return
    e.preventDefault()
    if (panel !== 'none') { setPanel('none'); root.current?.focus({ preventScroll: true }) } else view.dock()
  }

  const title = entry?.title ?? (q && !q.items.length ? t('Nothing is queued.') : t('Now playing'))
  const art = (w: number) => entry?.picture
    ? <img className="mu-art" src={BASE + getPicturePath(entry.picture, { w })} alt="" />
    : <span className="mu-art mu-noart" aria-hidden="true">♪</span>
  const listening = (el: 'first' | 'second') => {
    const on = (what: string) => (e: { currentTarget: HTMLAudioElement }) => engine.heard(e.currentTarget, what)
    return (
      <audio ref={engine[el]} preload="auto" crossOrigin="use-credentials"
        onTimeUpdate={on('timeupdate')} onPlay={on('play')} onPause={on('pause')} onPlaying={on('playing')} onWaiting={on('waiting')}
        onDurationChange={on('durationchange')} onSeeked={on('seeked')} onEnded={on('ended')} onError={on('error')} />
    )
  }
  const seekBar = <SeekBar engine={engine} />
  const transport = (
    <div className="mu-transport">
      <IconButton label={t('Previous')} hideTip disabled={!entry} onClick={engine.previous}><IconPrev /></IconButton>
      <IconButton label={time.paused ? t('Play') : t('Pause')} hideTip variant="primary" round className="mu-play" disabled={!q?.items.length} onClick={engine.toggle}>
        {time.paused ? <IconPlay /> : <IconPause />}
      </IconButton>
      <IconButton label={t('Next')} hideTip disabled={!entry} onClick={engine.next}><IconNext /></IconButton>
    </div>
  )
  const sound = <Volume engine={engine} />
  const modes = q && (
    <>
      <Button size="sm" variant={q.shuffle ? 'primary' : 'ghost'} aria-pressed={q.shuffle} onClick={() => void engine.changeSettings({ shuffle: !q.shuffle })}>{t('Shuffle')}</Button>
      <Button size="sm" variant={q.repeat === 'off' ? 'ghost' : 'primary'} onClick={() => void engine.changeSettings({ repeat: nextRepeat(q.repeat) })}>
        {q.repeat === 'one' ? t('Repeat: one') : q.repeat === 'all' ? t('Repeat: all') : t('Repeat: off')}</Button>
    </>
  )

  return (
    <div ref={root} className={view.docked ? 'mu mu-bar' : 'mu mu-full'} tabIndex={view.docked ? undefined : -1}
      role={view.docked ? undefined : 'dialog'} aria-modal={view.docked ? undefined : true} aria-label={view.docked ? undefined : t('Now playing')} onKeyDown={back}>
      {listening('first')}
      {listening('second')}
      {view.docked && collapsed ? (
        <div className="mu-ring" style={{ '--done': (time.duration > 0 ? (time.now / time.duration) * 100 : 0) + '%' } as CSSProperties}>
          <IconButton label={time.paused ? t('Play') : t('Pause')} hideTip variant="primary" round disabled={!q?.items.length} onClick={engine.toggle}>{time.paused ? <IconPlay /> : <IconPause />}</IconButton>
          <IconButton label={t('Show the player')} hideTip size="sm" onClick={() => collapse(false)}><IconExpand /></IconButton>
        </div>
      ) : view.docked ? (
        <div className="mu-bar-in">
          <button type="button" className="mu-bar-what" onClick={view.expand} aria-label={t('Open Now playing: {title}', { title })}>
            {art(96)}
            <span className="mu-words"><bdi className="mu-title">{title}</bdi>{entry?.subtitle && <bdi className="mu-sub">{entry.subtitle}</bdi>}</span>
          </button>
          <div className="mu-bar-mid">
            <div className="mu-row">
              {entry && !song && <Button size="sm" variant="ghost" onClick={() => engine.seekBy(-SKIP_S)}>{t('Back {n} seconds', { n: SKIP_S })}</Button>}
              {transport}
              {entry && !song && <Button size="sm" variant="ghost" onClick={() => engine.seekBy(SKIP_AHEAD_S)}>{t('Forward {n} seconds', { n: SKIP_AHEAD_S })}</Button>}
              {modes}
            </div>
            {seekBar}
          </div>
          <div className="mu-bar-end">
            {!!engine.failed && <span className="error" role="alert">{why(engine.failed)}</span>}
            {sound}
            {hasWords && <Button size="sm" variant="ghost" onClick={() => show('lyrics')}>{t('Lyrics')}</Button>}
            <Button size="sm" variant="ghost" onClick={() => show('queue')}>{t('Queue')}</Button>
            {entry && song && <Button size="sm" variant="ghost" onClick={() => setDialog('playlist')}>{t('Add to a playlist')}</Button>}
            <IconButton label={t('Make the player small')} hideTip onClick={() => collapse(true)}><IconDown /></IconButton>
            <IconButton label={t('Open Now playing')} hideTip onClick={view.expand}><IconExpand /></IconButton>
            <IconButton label={t('Stop and close the player')} hideTip onClick={view.close}><IconClose /></IconButton>
          </div>
        </div>
      ) : (
        <>
          <header className="mu-top">
            <IconButton label={t('Back')} hideTip onClick={view.dock}><IconDown /></IconButton>
            <p>{t('Now playing')}</p>
            {entry && remote.allowed && <IconButton label={t('Play on another device')} hideTip
              onClick={() => remote.open({ item: entry.itemId, title: entry.title, kind: 'audio', stop: view.close, now: () => ({ positionSec: engine.media.current?.currentTime ?? 0 }) })}><IconDevices /></IconButton>}
            {document.fullscreenEnabled && <IconButton label={t('Fill the screen')} hideTip onClick={fill}><IconFull /></IconButton>}
            <IconButton label={t('Stop and close the player')} hideTip onClick={view.close}><IconClose /></IconButton>
          </header>
          <div className="mu-main">
            {visualizing ? <VisualizerSlot http={http} engine={engine} person={me.id} off={() => setVisual(false)} /> : art(720)}
            <h1><bdi>{title}</bdi></h1>
            {entry?.subtitle && <p className="mu-sub"><bdi>{entry.subtitle}</bdi></p>}
            {engine.failed ? <LoadFailed what={title} why={why(engine.failed)} retry={engine.retry} /> : time.waiting && <Spinner />}
            {seekBar}
            {transport}
            <div className="mu-row">
              {modes}
              {entry && !song && <Button size="sm" variant="ghost" onClick={() => engine.seekBy(-SKIP_S)}>{t('Back {n} seconds', { n: SKIP_S })}</Button>}
              {entry && !song && <Button size="sm" variant="ghost" onClick={() => engine.seekBy(SKIP_AHEAD_S)}>{t('Forward {n} seconds', { n: SKIP_AHEAD_S })}</Button>}
            </div>
            <div className="mu-row">
              {sound}
              {entry && !song && <label className="mu-pick"><span>{t('Speed')}</span>
                <select className="input" value={engine.speed} onChange={(e) => engine.setSpeed(Number(e.target.value))}>
                  {SPEEDS.filter((x) => x <= 1 || x <= engine.maxSpeed).map((x) => <option key={x} value={x}>{x === 1 ? t('Normal') : x + '×'}</option>)}
                </select></label>}
              <label className="mu-pick"><span>{t('Sleep timer')}</span>
                <select className="input" value={engine.sleep.kind === 'time' ? String(engine.sleep.minutes) : engine.sleep.kind} onChange={(e) => engine.setSleep(e.target.value)}>
                  <option value="off">{t('Off')}</option>
                  {[15, 30, 45, 60, 90].map((n) => <option key={n} value={n}>{t('{n} minutes', { n })}</option>)}
                  <option value="track">{song ? t('End of this song') : t('End of this episode')}</option>
                </select></label>
            </div>
            {engine.sleep.kind === 'time' && <p className="mu-sub" role="status">{t('Playback stops at {time}', { time: new Date(engine.sleep.until).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' }) })}</p>}
            {entry && !song && engine.speed !== 1 && <p className="mu-chip">{engine.speed + '×'}</p>}
            <div className="mu-row">
              <Button aria-expanded={panel === 'queue'} onClick={() => show('queue')}>{t('Queue')}</Button>
              {hasWords && <Button aria-expanded={panel === 'lyrics'} onClick={() => show('lyrics')}>{t('Lyrics')}</Button>}
              {song && karaoke.state && <Button aria-pressed={inKaraoke} onClick={startKaraoke}>{t('Karaoke')}</Button>}
              <Button aria-expanded={panel === 'sound'} onClick={() => show('sound')}>{t('Sound settings')}</Button>
              {canVisual && <Button aria-pressed={visual} onClick={() => setVisual(!visual)}>{t('Visualizer')}</Button>}
            </div>
            <div className="mu-row">
              {entry && song && <Button size="sm" variant="ghost" onClick={() => over('playlist')}>{t('Add to a playlist')}</Button>}
              {!!q?.items.length && <Button size="sm" variant="ghost" onClick={() => { setQueued(true); over('playlist') }}>{t('Save queue as playlist')}</Button>}
              {about?.album && <Link className="btn sm ghost" to={'/item/' + encodeURIComponent(about.album)}>{t('Go to the album')}</Link>}
              {about?.artist && <Link className="btn sm ghost" to={'/item/' + encodeURIComponent(about.artist)}>{t('Go to the artist')}</Link>}
              {panel === 'lyrics' && lyrics?.canEdit && <Button size="sm" variant="ghost" onClick={() => over('fix')}>{t('Fix lyrics')}</Button>}
              {panel === 'lyrics' && me.role === 'admin' && lyrics && !lyrics.online && !lyrics.lines.length && !lyrics.plain && <Link className="btn sm ghost" to="/settings/lyrics">{t('Turn on online lyrics')}</Link>}
            </div>
          </div>
          {panel === 'sound' && <SoundPanel engine={engine} close={() => setPanel('none')} />}
          {panel === 'queue' && <QueuePanel http={http} engine={engine} close={() => setPanel('none')} />}
          {panel === 'lyrics' && itemId && <div className="mu-panel mu-lyrics">
            <Suspense fallback={<Spinner />}><LyricsPanel key={itemId + ':' + fixed} http={http} itemId={itemId} video={engine.media} isVideo={false} takeFocus={false} close={() => setPanel('none')} /></Suspense>
          </div>}
        </>
      )}
      {inKaraoke && <Karaoke key={itemId} http={http} itemId={itemId!} karaoke={karaoke} media={engine.media} volume={engine.volume} muted={engine.muted}
        hidden={view.docked || panel !== 'karaoke'} onSounding={sounding} close={() => { setSinging(''); setPanel('none') }} />}
      {dialog === 'playlist' && <AddToPlaylist http={http} items={queued ? (q?.items.map((x) => x.itemId) ?? []) : itemId ? [itemId] : []} close={() => { setDialog('none'); setQueued(false) }} />}
      {dialog === 'fix' && lyrics && <FixLyrics http={http} lyrics={lyrics} media={engine.media} saved={() => setFixed((n) => n + 1)} close={() => setDialog('none')} />}
    </div>
  )
}

// A drag seeks where it is let go; the keyboard seeks at once. While held, the bar shows where the finger is.
function SeekBar({ engine }: { engine: Engine }) {
  const { time } = engine
  const dragging = useRef(false)
  const [held, setHeld] = useState<number | null>(null)
  const at = held ?? time.now
  const let_go = () => {
    dragging.current = false
    if (held !== null) engine.seek(held)
    setHeld(null)
  }
  return (
    <div className="mu-seek">
      <span className="mu-num">{clock(at)}</span>
      <input type="range" min={0} max={Math.max(1, Math.round(time.duration))} step={1} value={Math.round(at)} disabled={!engine.entry}
        aria-label={t('Seek')} aria-valuetext={t('{now} of {total}', { now: clock(at), total: clock(time.duration) })}
        style={{ '--done': (time.duration > 0 ? (at / time.duration) * 100 : 0) + '%' } as CSSProperties}
        onPointerDown={() => { dragging.current = true }} onPointerUp={let_go} onPointerCancel={let_go} onBlur={let_go}
        onChange={(e) => { const v = Number(e.target.value); if (dragging.current) setHeld(v); else engine.seek(v) }} />
      <span className="mu-num">{clock(time.duration)}</span>
    </div>
  )
}

function Volume({ engine }: { engine: Engine }) {
  const percent = Math.round((engine.muted ? 0 : engine.volume) * 100)
  return (
    <div className="mu-volume">
      <IconButton label={engine.muted ? t('Unmute') : t('Mute')} hideTip aria-pressed={engine.muted} onClick={engine.toggleMute}>{engine.muted ? <IconMute /> : <IconVolume />}</IconButton>
      <input type="range" min={0} max={100} step={2} value={percent} aria-label={t('Volume')} aria-valuetext={t('{n}%', { n: percent })}
        style={{ '--done': percent + '%' } as CSSProperties} onChange={(e) => engine.setVolume(Number(e.target.value) / 100)} />
    </div>
  )
}
