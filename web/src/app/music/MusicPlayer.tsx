// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The player for sound: songs, albums, playlists and spoken episodes. The host draws it as the Now playing page on its
// own route and as a bar along the bottom everywhere else, as the same element, so the sound never breaks.
import { lazy, Suspense, useCallback, useEffect, useRef, useState, type CSSProperties, type KeyboardEvent } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import { t, tk } from '../../i18n'
import { takeSinging } from './request'
import { IconBack15, IconClose, IconDevices, IconDown, IconExpand, IconFf, IconForward30, IconFull, IconMenu, IconMic, IconMute, IconNext, IconPalette, IconPause, IconPlay, IconPrev, IconRew, IconStack, IconVisualizer, IconVolume } from '../../icons'
import { IconButton } from '../../ui/Button'
import { isBackKey } from '../../ui/spatial'
import { HELP_EVENT, takeHelp } from '../../ui/KeyHelp.event'
import KeysDialog from '../../ui/KeysDialog'
import { useTvMode } from '../../tvmode/mode'
import { Menu, type MenuEntry } from '../../ui/Menu'
import { toast } from '../../ui/Toast'
import { allowed } from '../together/party'
import { useMedia } from '../../ui/useMedia'
import { getItem, getLyrics, getMusicLinks, getSyncplay, prepareKaraoke, type Lyrics, type MusicLinks, startStation } from '../api/client.generated'
import type { Http } from '../api/http'
import { clock, playPath } from '../player/media'
import type { PlayerView } from '../player/PlayerHost'
import { Shuffle } from './Shuffle'
import { CanvasManager } from '../canvas/CanvasStudio'
import { CanvasVideo } from '../canvas/CanvasVideo'
import { useCanvas } from '../canvas/useCanvas'
import { useMe } from '../session'
import { openWatchParty, useRemote, useSteered } from '../remote/RemoteProvider'
import { stateOf, steer } from '../remote/steer'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { GUIDE, Karaoke, useKaraoke } from './Karaoke'
import { isSong, nextEntry, nextRepeat } from './model'
import { setNowSong } from './nowSong'
import { ArtView, useArtColour } from './ArtView'
import { FixLyrics } from './FixLyrics'
import { mayTie, placeIn } from './linkModel'
import { TieDialog } from './TieDialog'
import { useIdle } from './idle'
import { Cover, coverUrl } from './cover'
import { useMusicPrefs, DEFAULT_LOOK, layoutOf, setSongLook } from './look'
import { LookPanel } from './LookPanel'
import { ReadPanel } from './ReadPanel'
import { useLike } from './useLike'
import { AddToPlaylist } from './Playlist'
import { collapsedKept, keepCollapsed, keepLevels, levelsKept, SLEEP_MINUTES, type Levels } from './prefs'
import { SoundPanel } from './SoundPanel'
import { useVisualizer, useVisualizerWithPlayer, VisualizerSlot, type VizShows } from './VisualizerSlot'
import { QueuePanel } from './QueuePanel'
import { SPEEDS, useEngine, type Engine } from './useEngine'
import '../player/player.css'
import './music.css'
import './layouts.css'

// The keys of this player, for its "?" list.
const KEYS: [string, string][] = [
  [tk('Space'), tk('Play or pause')], [', .', tk('Back 10 seconds, forward 10 seconds')], ['S', tk('Shuffle')], ['R', tk('Repeat')], ['Q', tk('Queue')],
  ['L', tk('Lyrics')], ['K', tk('Karaoke')], ['V', tk('Visualizer')], ['M', tk('Mute or unmute')], ['F', tk('Fullscreen')], ['< >', tk('Slower or faster')],
  [tk('Esc'), tk('Close a window, or shrink the player')], ['?', tk('This list')],
]

const LyricTiming = lazy(() => import('../edit/TitleFile').then((m) => ({ default: m.SongEditor })))
const LyricsPanel = lazy(() => import('../player/LyricsPanel').then((m) => ({ default: m.LyricsPanel })))

const SKIP_S = 15
const SKIP_AHEAD_S = 30
// The lock screen's own step back.
const STEP_BACK_S = 10
// Anything else that plays: a game, couch play, a rig, a disc or a module's stream.
const OTHER_PLAYERS = /^\/(play\/disc|stream|game)\/|^\/couch\/[^/]+\/play\/|^\/rigs\/play\//
type Panel = 'none' | 'queue' | 'lyrics' | 'karaoke' | 'sound' | 'look' | 'read'

const ROUND = new Set(['circle', 'vinyl', 'cd'])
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
  const [prefs, change] = useMusicPrefs(http)
  const karaoke = useKaraoke(http, song ? itemId : null, prefs.karWay)
  const inKaraoke = !!itemId && singing === itemId
  useEffect(() => { setNowSong(itemId, !time.paused) }, [itemId, time.paused])
  useEffect(() => () => setNowSong(null, false), [])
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
  const [levels, setAllLevels] = useState(() => levelsKept(me.id))
  const setLevels = useCallback((to: Partial<Levels>) => setAllLevels((was) => { const now = { ...was, ...to }; keepLevels(me.id, now); return now }), [me.id])
  const [dialog, setDialog] = useState<'none' | 'fix' | 'playlist' | 'canvas' | 'videos' | 'keys'>('none')
  const [queued, setQueued] = useState(false)
  // The song whose lyrics are being timed: it stays that one, whatever the queue does meanwhile.
  const [timing, setTiming] = useState<{ item: string; title: string } | null>(null)

  // Where the song is from, for the way to its album and its artist.
  const [from, setFrom] = useState<{ item: string; album?: string; artist?: string } | null>(null)
  useEffect(() => {
    if (!itemId) return
    let on = true
    void (async () => {
      const album = (await getItem(http, itemId)).parentId
      const artist = album ? (await getItem(http, album)).parentId : undefined
      if (on) setFrom({ item: itemId, album, artist })
    })().catch(() => {})
    return () => { on = false }
  }, [http, itemId])
  const about = from?.item === itemId ? from : null

  // The song's music videos, asked for once the whole player is up.
  const [videos, setVideos] = useState<MusicLinks | null>(null)
  const [retied, setRetied] = useState(0)
  useEffect(() => {
    if (!itemId || !song || view.docked) return
    let on = true
    getMusicLinks(http, itemId).then((l) => { if (on) setVideos(l) }, () => {})
    return () => { on = false }
  }, [http, itemId, song, view.docked, retied])
  const links = videos?.itemId === itemId ? videos : null
  const navigate = useNavigate()

  const tv = useTvMode()
  const narrow = useMedia('(max-width: 600px)')
  // The bar on a phone is one row; what it drops is in its "...". The same width as music.css.
  const compact = useMedia('(max-width: 760px)')
  const touch = useMedia('(hover: none) and (pointer: coarse)')
  const keyHint = (k: string) => (touch ? undefined : k)
  // Listening parties, where this profile may use them; not known is no.
  const [party, setParty] = useState(false)
  useEffect(() => {
    if (view.docked) return
    let on = true
    getSyncplay(http).then((i) => { const can = allowed(i); if (on) setParty(can.start || can.join) }, () => {})
    return () => { on = false }
  }, [http, view.docked])
  const like = useLike(http, song ? itemId : null)
  const albumId = about?.album
  const look = { ...prefs.look, ...(albumId ? prefs.albumLooks[albumId] : undefined), ...(itemId ? prefs.songLooks[itemId] : undefined) }
  const canVisual = useVisualizer(http, song)
  // The visualizer is one of the things that can be behind the player.
  const visual = look.backdrop === 'visualizer'
  const visualizing = visual && canVisual && !view.docked
  const [vizShows, setVizShows] = useState<VizShows>('show')
  // Turned off in its own controls, which go with it: the keyboard goes on at the button that turns it on.
  const vizOffHere = useRef(false)
  // Nothing for the light show to draw yet (not played): the cover and its colours are shown until there is.
  const quiet = visualizing && vizShows === 'waits'
  useEffect(() => {
    if (visualizing) return
    setVizShows('show')
    if (vizOffHere.current) root.current?.querySelector<HTMLElement>('.mu-viz-key')?.focus({ preventScroll: true })
    vizOffHere.current = false
  }, [visualizing])
  // The visualizer places the cover and the words itself (vizArt, vizText).
  const layout = layoutOf(visualizing ? 'classic' : look.layout, compact)
  const big = layout.id === 'big'
  const setVisual = (on: boolean) => {
    const backdrop = on ? 'visualizer' as const : DEFAULT_LOOK.backdrop
    if (itemId && prefs.songLooks[itemId]?.backdrop) change({ songLooks: setSongLook(prefs.songLooks, itemId, { backdrop }) })
    else if (albumId && prefs.albumLooks[albumId]?.backdrop) change({ albumLooks: setSongLook(prefs.albumLooks, albumId, { backdrop }) })
    else change({ look: { ...prefs.look, backdrop } })
  }
  const vizOff = () => { vizOffHere.current = true; setVisual(false) }
  useVisualizerWithPlayer(http, canVisual && !view.docked, () => { if (!visual) setVisual(true) })
  const picture = entry?.picture ? coverUrl(entry.picture, { w: 720 }) : ''
  const colour = useArtColour(view.docked ? '' : picture)
  const wantsCanvas = !view.docked && (panel === 'karaoke' ? prefs.karBehind === 'canvas' : look.backdrop === 'canvas' || (visualizing && prefs.vizArt === 'canvas'))
  const canvas = useCanvas(http, wantsCanvas ? itemId : null, false, true)
  const moving = wantsCanvas && canvas.item && canvas.info?.available && !canvas.info.refused && !canvas.blocked ? canvas.info : null
  const canvasHere = (className: string) => (moving ? <CanvasVideo itemId={canvas.item!} info={moving} small={canvas.small} stamp={canvas.stamp} paused={time.paused} className={className} /> : null)
  // One decoder: with "both" the cover's place is what moves.
  // A big cover hides what is behind it, so a canvas video moves in its place there.
  const inArt = look.backdrop === 'canvas' && (look.canvasPlace !== 'behind' || big)

  // In karaoke, the next song's parts are asked for a little after this one starts, when it has words.
  useEffect(() => {
    if (!singing || singing !== itemId || time.paused) return
    const id = window.setTimeout(() => { const next = nextEntry(store.now()); if (next && isSong(next)) void getLyrics(http, next.itemId).then((l) => (l.lines.length || l.plain.trim() ? prepareKaraoke(http, next.itemId, { quick: true, ...(prefs.karWay ? { way: prefs.karWay } : {}) }) : undefined)).catch(() => {}) }, 4000)
    return () => window.clearTimeout(id)
  }, [http, singing, itemId, time.paused, store, prefs.karWay])

  // A disc or a module's screen has its own sound.
  const path = useLocation().pathname
  useEffect(() => { if (OTHER_PLAYERS.test(path)) engine.pause() }, [path]) // eslint-disable-line react-hooks/exhaustive-deps

  const [collapsed, setCollapsed] = useState(collapsedKept)
  const collapse = (c: boolean) => { keepCollapsed(c); setCollapsed(c) }
  const fill = () => {
    if (document.fullscreenElement) void document.exitFullscreen().catch(() => {})
    else void root.current?.requestFullscreen?.().catch(() => {})
  }
  // A dialog is drawn outside the player, which a filled screen would hide.
  const over = (d: 'fix' | 'playlist' | 'canvas' | 'videos' | 'keys') => { if (document.fullscreenElement) void document.exitFullscreen().catch(() => {}); setDialog(d) }

  const show = (p: Panel) => { setPanel((was) => (was === p && !view.docked ? 'none' : p)); if (view.docked) view.expand() }
  const startKaraoke = () => {
    if (inKaraoke && panel === 'karaoke') { setSinging(''); setPanel('none'); return }
    setSinging(itemId ?? '')
    setPanel('karaoke')
    engine.play()
  }
  // A song chosen to sing opens in karaoke.
  useEffect(() => { if (song && karaoke.state && takeSinging(itemId ?? '')) { setSinging(itemId ?? ''); setPanel('karaoke') } }, [song, itemId, karaoke.state])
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
      ['seekbackward', (d) => actions.current.seekBy(-(d.seekOffset ?? STEP_BACK_S))], ['seekforward', (d) => actions.current.seekBy(d.seekOffset ?? SKIP_AHEAD_S)],
    ]
    const set = (a: MediaSessionAction, h: MediaSessionActionHandler | null) => { try { session.setActionHandler(a, h) } catch { /* not one this browser has */ } }
    handlers.forEach(([a, h]) => set(a, h))
    return () => { handlers.forEach(([a]) => set(a, null)); session.metadata = null; session.playbackState = 'none' }
  }, [])
  useEffect(() => {
    if (!navigator.mediaSession || typeof MediaMetadata === 'undefined' || !entry) return
    navigator.mediaSession.metadata = new MediaMetadata({
      title: entry.title, artist: entry.subtitle ?? '',
      artwork: entry.picture ? [256, 512].map((w) => ({ src: coverUrl(entry.picture!, { w }), sizes: w + 'x' + w })) : [],
    })
  }, [entry])
  useEffect(() => { if (navigator.mediaSession) navigator.mediaSession.playbackState = time.paused ? 'paused' : 'playing' }, [time.paused])
  const second = Math.floor(time.now)
  useEffect(() => {
    if (!navigator.mediaSession?.setPositionState || !(time.duration > 0)) return
    try { navigator.mediaSession.setPositionState({ duration: time.duration, position: Math.min(time.now, time.duration), playbackRate: engine.media.current?.playbackRate || 1 }) } catch { /* a length still changing */ }
  }, [second, time.duration, time.paused])

  // The app's "?" asks whatever is in front for its keys (ui/shortcuts.ts): over the full view that is this list.
  useEffect(() => {
    if (view.docked) return
    const list = () => over('keys')
    const give = takeHelp()
    window.addEventListener(HELP_EVENT, list)
    return () => { give(); window.removeEventListener(HELP_EVENT, list) }
  }, [view.docked])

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
    else if (key === 'v' && canVisual && !visualizing && panel !== 'karaoke') { done(); setVisual(true); if (view.docked) view.expand() }
    else if (key === 'f' && !view.docked) { done(); fill() }
    else if (e.key === ',' || e.key === '.') { done(); engine.seekBy(e.key === '.' ? 10 : -10) }
    else if ((e.key === '<' || e.key === '>') && entry && !song) {
      done()
      const allowed = SPEEDS.filter((x) => x <= 1 || x <= engine.maxSpeed)
      const at = allowed.indexOf(engine.speed)
      engine.setSpeed(allowed[Math.max(0, Math.min(allowed.length - 1, at + (e.key === '>' ? 1 : -1)))])
    } else if (!view.docked && (e.key === 'Enter' || e.key.startsWith('Arrow')) && (el === root.current || el === document.body)) {
      done()
      // The play buttons stand from left to right in every language, and so do the keys.
      if (e.key === 'Enter' || e.key === 'ArrowUp' || e.key === 'ArrowDown') root.current?.querySelector<HTMLElement>('.mu-main .mu-play')?.focus()
      else if (e.key === 'ArrowRight') engine.next()
      else engine.previous()
    }
  }
  useEffect(() => {
    const on = (e: globalThis.KeyboardEvent) => keys.current(e)
    window.addEventListener('keydown', on)
    return () => window.removeEventListener('keydown', on)
  }, [])

  const station = async () => {
    if (!itemId) return
    try {
      await store.change(async (version) => store.take(await startStation(http, { songId: itemId }, { version })))
      engine.settle(true)
      toast(t('A station from this song is queued.'), { tone: 'ok' })
    } catch (e) { toast(why(e), { tone: 'danger' }) }
  }

  // A look that pulses needs the graph, asked for once something is playing.
  const { ensureGraph } = engine
  useEffect(() => { if (look.pulse && !view.docked && !time.paused) void ensureGraph() }, [look.pulse, view.docked, time.paused, ensureGraph])

  const root = useRef<HTMLDivElement | null>(null)
  // The bar is one short row on a phone, and wherever it has little room for its words: beside a side menu, at large text.
  const [tight, setTight] = useState(false)
  const oneRow = view.docked && !tv && (compact || tight)
  useEffect(() => {
    const bar = view.docked && !collapsed ? root.current : null
    if (!bar) return
    // The width at which its buttons ran into each other, which no look's sizes say beforehand.
    let least = 0, at = 0
    const look = () => {
      const rem = parseFloat(getComputedStyle(document.documentElement).fontSize), wide = bar.clientWidth
      if (rem !== at) { at = rem; least = 0 }
      const end = bar.querySelector('.mu-bar-end')?.getBoundingClientRect(), row = bar.querySelector('.mu-bar-mid .mu-row')
      const keys = row && [...row.querySelectorAll('button')].filter((b) => b.getClientRects().length).map((b) => b.getBoundingClientRect())
      if (end && keys?.some((k) => k.left < end.right && k.right > end.left)) least = Math.max(least, wide + 1)
      setTight(wide < Math.max(least, 44 * rem))
    }
    const size = new ResizeObserver(look)
    // Its buttons come once the queue is read, so the bar's own size does not say when they are there.
    for (const el of [bar, bar.querySelector('.mu-bar-end'), bar.querySelector('.mu-bar-mid .mu-row')]) if (el) size.observe(el)
    return () => size.disconnect()
  }, [view.docked, collapsed])
  const idle = useIdle(root, !view.docked && panel === 'none' && !time.paused && (visualizing || (prefs.fade && !!moving)), tv || touch)
  // Where the keys start: on a TV the play button, which shows it; elsewhere the view itself.
  const ready = !!q?.items.length
  const start = useCallback(() => ((tv && root.current?.querySelector<HTMLElement>('.mu-main .mu-play:not([disabled])')) || root.current)?.focus({ preventScroll: true }), [tv])
  useEffect(() => { if (!view.docked) start() }, [view.docked, start])
  useEffect(() => { if (!view.docked && ready && document.activeElement === root.current) start() }, [view.docked, ready, start])
  const closePanel = () => { setPanel('none'); start() }
  const back = (e: KeyboardEvent) => {
    // A dialog over the player closes itself first (its keys reach here through the portal).
    if (view.docked || dialog !== 'none' || timing || e.defaultPrevented || (e.key !== 'Escape' && !isBackKey(e))) return
    e.preventDefault()
    if (panel !== 'none') closePanel(); else view.dock()
  }

  const title = entry?.title ?? (q && !q.items.length ? t('Nothing is queued.') : t('Now playing'))
  const after = q ? q.items.slice(q.items.findIndex((x) => x.entryId === q.current) + 1) : []
  const upNext = after.flatMap((x) => (x.picture ? [coverUrl(x.picture, { w: 720 })] : [])).slice(0, 3)
  const art = (w: number) => <Cover className={'mu-art' + (ROUND.has(look.art) ? ' mu-art-round' : '') + ((look.art === 'vinyl' || look.art === 'cd') && !time.paused ? ' mu-art-spin' : '')} src={entry?.picture ? coverUrl(entry.picture, { w }) : undefined} title={entry?.title} />
  const cover = (inPlace?: boolean) => <ArtView src={big && entry?.picture ? coverUrl(entry.picture, { w: 1440 }) : picture} songKey={entry?.itemId} look={big ? { ...look, reflection: false } : look}
    progress={time.duration > 0 ? Math.floor(time.now) / time.duration : 0} next={upNext} playing={!time.paused} title={title} graph={engine.graph.current}
    canvas={inPlace && moving ? canvasHere('mu-art-live') : undefined} />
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
    <div className="mu-transport" dir="ltr">
      <IconButton label={t('Previous')} hideTip={!view.docked} className="mu-prev" disabled={!entry} onClick={engine.previous}><IconPrev /></IconButton>
      <IconButton label={time.paused ? t('Play') : t('Pause')} hideTip={!view.docked} variant="primary" round className="mu-play" disabled={!q?.items.length} onClick={engine.toggle}>
        {time.paused ? <IconPlay /> : <IconPause />}
      </IconButton>
      <IconButton label={t('Next')} hideTip={!view.docked} disabled={!entry} onClick={engine.next}><IconNext /></IconButton>
    </div>
  )
  const sound = <Volume engine={engine} tip={view.docked} />
  const liked = like.liked !== null && (
    <IconButton label={like.liked ? t('Remove the like') : t('Like')} hideTip={!view.docked} className="mu-like" aria-pressed={like.liked} onClick={like.toggle}><Heart on={like.liked} /></IconButton>
  )
  const speeds = SPEEDS.filter((x) => x <= 1 || x <= engine.maxSpeed)
  const sleeps: [string, string][] = [
    ['off', t('Off')], ...SLEEP_MINUTES.map((n): [string, string] => [String(n), t('{n} minutes', { n })]),
    ['track', song ? t('End of this song') : t('End of this episode')],
    ...(!song && engine.chapters.length > 1 ? [['chapter', t('End of this chapter')] as [string, string]] : []),
  ]
  const asleep = engine.sleep.kind === 'time' ? String(engine.sleep.minutes) : engine.sleep.kind
  const repeatLabel = q?.repeat === 'one' ? t('Repeat: one') : q?.repeat === 'all' ? t('Repeat: all') : t('Repeat: off')
  const timeLyrics = () => {
    if (!itemId) return
    if (document.fullscreenElement) void document.exitFullscreen().catch(() => {})
    engine.pause()
    setDialog('none')
    setTiming({ item: itemId, title: entry?.title ?? '' })
  }
  const lyricsEntry: MenuEntry[] = song && itemId && me.role === 'admin' ? [{ key: 'lyrics-time', label: t('Lyrics'), onSelect: timeLyrics }] : []

  const playElsewhere = () => { if (entry) remote.open({ item: entry.itemId, title: entry.title, kind: 'audio', stop: view.close, now: () => ({ positionSec: engine.media.current?.currentTime ?? 0 }) }) }

  const barMore: MenuEntry[] = [
    ...(hasWords ? [{ key: 'lyrics', label: t('Lyrics'), hint: keyHint('L'), onSelect: () => show('lyrics') }] : []),
    ...(song && karaoke.state ? [{ key: 'karaoke', label: t('Karaoke'), hint: keyHint('K'), onSelect: () => { view.expand(); startKaraoke() } }] : []),
    ...(canVisual ? [{ key: 'visualizer', label: t('Visualizer'), hint: keyHint('V'), onSelect: () => { setVisual(true); view.expand() } }] : []),
    ...(entry && song ? [{ key: 'playlist', label: t('Add to a playlist'), onSelect: () => setDialog('playlist') }] : []),
    ...lyricsEntry,
    ...(entry && remote.allowed ? [{ key: 'devices', label: t('Play on another device'), onSelect: playElsewhere }] : []),
    // A phone's bar is one row: what it has no room for is here.
    ...(oneRow ? [
      { key: 'queue', label: t('Queue'), hint: keyHint('Q'), onSelect: () => show('queue') },
      ...(like.liked !== null ? [{ key: 'like', label: like.liked ? t('Remove the like') : t('Like'), onSelect: like.toggle }] : []),
      ...(q ? [
        { key: 'shuffle', label: t('Shuffle'), checked: q.shuffle, onSelect: () => void engine.changeSettings({ shuffle: !q.shuffle }) },
        { key: 'repeat', label: repeatLabel, onSelect: () => void engine.changeSettings({ repeat: nextRepeat(q.repeat) }) },
      ] : []),
      { key: 'mute', label: engine.muted ? t('Unmute') : t('Mute'), onSelect: engine.toggleMute },
      { key: 'small', label: t('Make the player small'), onSelect: () => collapse(true) },
      { key: 'stop', label: t('Stop and close the player'), onSelect: view.close },
    ] : [
      { kind: 'separator' as const, key: 'c' },
      { key: 'small', label: t('Make the player small'), onSelect: () => collapse(true) },
      { key: 'stop', label: t('Stop and close the player'), onSelect: view.close },
    ]),
  ]
  const fullMore: MenuEntry[] = [
    // A song in several parts, as a SID file with several tunes is: each can be jumped to.
    ...(song && engine.chapters.length > 1 ? [{ kind: 'heading' as const, key: 'parts', label: t('Chapters') },
      ...engine.chapters.map((c, i) => ({ key: 'part-' + i, label: c.title ?? String(i + 1), checked: time.now * 1000 >= c.startMs && time.now * 1000 < c.endMs, onSelect: () => engine.seek(c.startMs / 1000) })),
      { kind: 'separator' as const, key: 'p' }] : []),
    { kind: 'heading', key: 'sleep', label: t('Sleep timer') },
    ...sleeps.map(([v, label]) => ({ key: 'sleep-' + v, label, checked: asleep === v, onSelect: () => engine.setSleep(v) })),
    ...(!song ? [{ kind: 'heading' as const, key: 'speed', label: t('Speed') },
      ...speeds.map((x) => ({ key: 'speed-' + x, label: x === 1 ? t('Normal') : x + '×', checked: engine.speed === x, onSelect: () => engine.setSpeed(x) }))] : []),
    { kind: 'separator', key: 'a' },
    ...(song && karaoke.state ? [
      { kind: 'heading' as const, key: 'voice', label: t('Voice') },
      ...([['off', t('Off'), 0], ['guide', t('Guide'), GUIDE], ['on', t('On'), 1]] as const).map(([id, label, voice]) => ({
        key: 'voice-' + id, label, checked: (inKaraoke ? levels.voice : 1) === voice,
        onSelect: () => { setLevels({ voice }); if (voice < 1 && itemId) setSinging(itemId) },
      })),
      { kind: 'separator' as const, key: 'v' },
    ] : []),
    ...(entry && song ? [{ key: 'playlist', label: t('Add to a playlist'), onSelect: () => over('playlist') }] : []),
    ...(party && entry ? [{ key: 'party', label: t('Listening party'), onSelect: () => openWatchParty(entry.itemId, engine.media.current?.currentTime ?? 0) }] : []),
    ...(entry && remote.allowed ? [{ key: 'devices', label: t('Play on another device'), onSelect: playElsewhere }] : []),
    // A phone's top row has no room for the volume, and its own buttons set it.
    ...(narrow ? [{ key: 'mute', label: engine.muted ? t('Unmute') : t('Mute'), onSelect: engine.toggleMute }] : []),
    { key: 'sound', label: t('Sound settings'), onSelect: () => show('sound') },
    { key: 'look', label: t('Look'), onSelect: () => show('look') },
    ...(song ? [
      { key: 'station', label: t('Start a station from this song'), onSelect: () => void station() },
      { key: 'read', label: t('Booklet and extras'), onSelect: () => show('read') },
    ] : []),
    // The video takes over at the same place, where the two line up.
    ...(links?.tied ?? []).map((l, i) => ({
      key: 'watch-' + l.videoId, label: i === 0 ? t('Watch the video') : t('Watch “{title}”', { title: l.video.title }),
      onSelect: () => {
        const at = placeIn('video', engine.media.current?.currentTime ?? 0, l.syncMs, l.video.runtimeSec)
        engine.pause()
        if (document.fullscreenElement) void document.exitFullscreen().catch(() => {})
        navigate(playPath(l.videoId, at === undefined ? {} : { at }))
      },
    })),
    ...(mayTie(links) ? [{ key: 'ties', label: t('Music videos of this song'), onSelect: () => over('videos') }] : []),
    ...(about?.album ? [{ key: 'album', label: song ? t('Go to the album') : t('Go to the book'), to: '/item/' + encodeURIComponent(about.album) }] : []),
    ...(about?.artist ? [{ key: 'artist', label: t('Go to the artist'), to: '/item/' + encodeURIComponent(about.artist) }] : []),
    ...(q?.items.length ? [{ key: 'save', label: t('Save queue as playlist'), onSelect: () => { setQueued(true); over('playlist') } }] : []),
    ...(panel === 'lyrics' && lyrics?.canEdit ? [{ key: 'fix', label: t('Fix lyrics'), onSelect: () => over('fix') }] : []),
    ...(panel === 'lyrics' && me.role === 'admin' && lyrics && !lyrics.online && !lyrics.lines.length && !lyrics.plain ? [{ key: 'online', label: t('Turn on online lyrics'), to: '/settings/lyrics' }] : []),
    ...lyricsEntry,
    ...(song && me.role === 'admin' ? [{ key: 'canvas', label: t('Add a moving cover'), onSelect: () => over('canvas') }] : []),
    ...(!touch && !tv ? [{ key: 'keys', label: t('Keyboard shortcuts'), hint: '?', onSelect: () => over('keys') }] : []),
    { kind: 'separator', key: 'b' },
    { key: 'stop', label: t('Stop and close the player'), onSelect: view.close },
  ]
  // The cover's colours fill the whole view: with "Blurred cover", and under a canvas video where that is chosen (as it
  // comes), so a song without one is not a flat page.
  const behind = !view.docked && look.backdrop === 'canvas' && !inArt && panel !== 'karaoke' ? canvasHere('mu-behind') : null
  const washed = !view.docked && (big || ((look.backdrop === 'blur' || look.backdrop === 'canvas' || quiet) && !!(entry?.picture || behind)))

  const lyricsHere = panel === 'lyrics' && itemId && (
    <div className="mu-panel mu-lyrics">
      {/* The words take the cover's room on a phone: a small one says what is playing. */}
      {compact && layout.id !== 'side' && <div className="mu-small">{art(96)}<span className="mu-words"><bdi className="mu-title">{title}</bdi>{entry?.subtitle && <bdi className="mu-sub">{entry.subtitle}</bdi>}</span></div>}
      <Suspense fallback={<Spinner />}><LyricsPanel key={itemId + ':' + fixed} http={http} itemId={itemId} video={engine.media} isVideo={false} takeFocus={false} close={closePanel} /></Suspense>
    </div>
  )

  // Shuffle and repeat, in the bar and the full view alike.
  const shuffle = q && <IconButton label={t('Shuffle')} className={'mu-bar-x' + (q.shuffle ? ' mu-on' : '')} aria-pressed={q.shuffle} onClick={() => void engine.changeSettings({ shuffle: !q.shuffle })}><Shuffle /></IconButton>
  const repeat = q && <IconButton label={repeatLabel} className={'mu-bar-x' + (q.repeat === 'off' ? '' : ' mu-on')} aria-pressed={q.repeat !== 'off'} onClick={() => void engine.changeSettings({ repeat: nextRepeat(q.repeat) })}><Repeat one={q.repeat === 'one'} /></IconButton>

  return (
    <div ref={root} className={view.docked ? 'mu mu-bar' + (oneRow ? ' mu-one' : '') : 'mu mu-full mu-back-' + look.backdrop + (washed ? ' mu-washed' : '') + (quiet ? ' mu-viz-waits' : visualizing ? ' mu-viz-on mu-viz-' + vizShows + ' mu-text-' + prefs.vizText : '') + (idle ? ' mu-idle' : '')}
      style={view.docked ? undefined : { '--cover': colour || undefined, '--lay-art': layout.art + 'rem', '--lay-under': layout.under + 'rem', '--lay-title': layout.title + 'rem' } as CSSProperties}
      data-layout={view.docked ? undefined : layout.id} tabIndex={view.docked ? undefined : -1}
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
          <div className="mu-bar-start">
            <button type="button" className="mu-bar-what" onClick={view.expand} aria-label={t('Open Now playing: {title}', { title })}>
              {art(96)}
              <span className="mu-words"><bdi className="mu-title">{title}</bdi>{entry?.subtitle && <bdi className="mu-sub">{entry.subtitle}</bdi>}</span>
            </button>
            {liked}
          </div>
          <span className="mu-bar-line" dir="ltr" aria-hidden="true" style={{ '--done': (time.duration > 0 ? (time.now / time.duration) * 100 : 0) + '%' } as CSSProperties} />
          <div className="mu-bar-mid">
            <div className="mu-row" dir="ltr">
              {shuffle}
              {entry && !song && <IconButton label={t('Back {n} seconds', { n: SKIP_S })} className="mu-bar-x" onClick={() => engine.seekBy(-SKIP_S)}><IconRew /></IconButton>}
              {transport}
              {entry && !song && <IconButton label={t('Forward {n} seconds', { n: SKIP_AHEAD_S })} className="mu-bar-x" onClick={() => engine.seekBy(SKIP_AHEAD_S)}><IconFf /></IconButton>}
              {repeat}
            </div>
            {seekBar}
          </div>
          <div className="mu-bar-end">
            {!!engine.failed && <span className="error" role="alert">{why(engine.failed)}</span>}
            {hasWords && <IconButton label={t('Lyrics')} className="mu-bar-x mu-bar-extra" onClick={() => show('lyrics')}><LyricsIcon /></IconButton>}
            <IconButton label={t('Queue')} className="mu-bar-x" onClick={() => show('queue')}><IconStack /></IconButton>
            {entry && remote.allowed && <IconButton label={t('Play on another device')} className="mu-bar-x mu-bar-extra" onClick={playElsewhere}><IconDevices /></IconButton>}
            {sound}
            {document.fullscreenEnabled && <IconButton label={t('Fill the screen')} className="mu-bar-x mu-bar-extra" onClick={() => { view.expand(); fill() }}><IconFull /></IconButton>}
            {!!barMore.length && <Menu label={t('More')} items={barMore} trigger={(p) => <IconButton {...p} label={t('More')} hideTip className="mu-bar-more"><IconMenu /></IconButton>} />}
            {tv && <IconButton label={t('Stop and close the player')} className="mu-bar-x mu-bar-close" onClick={view.close}><IconClose /></IconButton>}
          </div>
        </div>
      ) : (
        <>
          {washed && <div className="mu-wash" aria-hidden="true">
            {entry?.picture && <img key={entry.picture} src={coverUrl(entry.picture, { w: 24 })} alt="" onError={(e) => { e.currentTarget.hidden = true }} />}
            {behind}
          </div>}
          {look.backdrop === 'cover' && picture && <img key={picture} className="mu-behind" src={picture} alt="" onError={(e) => { e.currentTarget.hidden = true }} />}
          {visualizing && <div className="mu-behind-viz"><VisualizerSlot http={http} engine={engine} person={me.id} off={vizOff} shows={setVizShows} /></div>}
          <header className="mu-top mu-fades">
            <IconButton label={t('Back')} hideTip className="mu-out" onClick={view.dock}><IconDown /></IconButton>
            <h2 className="sr-only">{t('Now playing')}</h2>
            {!narrow && sound}
            <IconButton label={t('Queue')} className="mu-toggle" aria-pressed={panel === 'queue'} onClick={() => show('queue')}><IconStack /></IconButton>
            {liked}
            {document.fullscreenEnabled && <IconButton label={t('Fill the screen')} hideTip onClick={fill}><IconFull /></IconButton>}
            <Menu label={t('More')} items={fullMore} trigger={(p) => <IconButton {...p} label={t('More')} hideTip><IconMenu /></IconButton>} />
          </header>
          <div className="mu-main">
            {!visualizing || quiet ? cover(inArt) : prefs.vizArt !== 'off' && <div className={'mu-over mu-over-' + prefs.vizArt}>{cover(prefs.vizArt === 'canvas')}</div>}
            <div className="mu-under">
              <h1 key={'t' + entry?.entryId}><bdi>{title}</bdi></h1>
              {entry?.subtitle && <p key={'s' + entry.entryId} className="mu-sub"><bdi>{entry.subtitle}</bdi></p>}
              {engine.failed ? <LoadFailed what={title} why={why(engine.failed)} retry={engine.retry} /> : time.waiting && <Spinner />}
              <div className="mu-controls mu-fades">
                {seekBar}
                {/* One row where there is room: what plays, then the quiet choices about it. */}
                <div className="mu-deck">
                  <div className="mu-play-row" dir="ltr">
                    {shuffle}
                    {entry && !song && <IconButton label={t('Back {n} seconds', { n: SKIP_S })} onClick={() => engine.seekBy(-SKIP_S)}><IconBack15 /></IconButton>}
                    {transport}
                    {entry && !song && <IconButton label={t('Forward {n} seconds', { n: SKIP_AHEAD_S })} onClick={() => engine.seekBy(SKIP_AHEAD_S)}><IconForward30 /></IconButton>}
                    {repeat}
                  </div>
                  <div className="mu-row mu-icons">
                    {hasWords && <IconButton label={t('Lyrics')} aria-pressed={panel === 'lyrics'} onClick={() => show('lyrics')}><LyricsIcon /></IconButton>}
                    {song && karaoke.state && <IconButton label={t('Karaoke')} aria-pressed={inKaraoke && panel === 'karaoke'} onClick={startKaraoke}><IconMic /></IconButton>}
                    <IconButton label={t('Look')} aria-pressed={panel === 'look'} onClick={() => show('look')}><IconPalette /></IconButton>
                    {canVisual && <IconButton label={t('Visualizer')} className="mu-viz-key" aria-pressed={visual} onClick={() => setVisual(!visual)}><IconVisualizer /></IconButton>}
                  </div>
                </div>
              </div>
              {engine.sleep.kind === 'time' && <p className="mu-sub" role="status">{t('Playback stops at {time}', { time: new Date(engine.sleep.until).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' }) })}</p>}
              {entry && !song && engine.speed !== 1 && <p className="mu-chip">{engine.speed + '×'}</p>}
              {/* Side by side, the words stand under the controls, in their column. */}
              {layout.id === 'side' && lyricsHere}
            </div>
          </div>
          {panel === 'sound' && <SoundPanel engine={engine} close={closePanel} />}
          {panel === 'queue' && <QueuePanel http={http} engine={engine} tv={tv} close={closePanel} />}
          {panel === 'look' && <LookPanel prefs={prefs} change={change} songId={song ? itemId : null} albumId={song ? albumId ?? null : null} visualizer={canVisual} close={closePanel} cover={picture} smallCover={entry?.picture ? coverUrl(entry.picture, { w: 24 }) : ''} />}
          {panel === 'read' && itemId && <ReadPanel key={itemId} http={http} songId={itemId} close={closePanel} />}
          {layout.id !== 'side' && lyricsHere}
        </>
      )}
      {inKaraoke && <Karaoke key={itemId} http={http} itemId={itemId!} karaoke={karaoke} engine={engine} prefs={prefs} change={change}
        art={art(720)} levels={levels} setLevels={setLevels} colour={colour} canvas={canvasHere('mu-behind')} findWords={lyrics?.canEdit ? () => over('fix') : undefined} fixed={fixed}
        hidden={view.docked || panel !== 'karaoke'} onSounding={sounding} close={() => { setSinging(''); setPanel('none') }} />}
      {dialog === 'keys' && <KeysDialog keys={KEYS} onClose={() => setDialog('none')} />}
      {dialog === 'videos' && itemId && <TieDialog http={http} itemId={itemId} close={() => { setDialog('none'); setRetied((n) => n + 1) }} />}
      {dialog === 'canvas' && itemId && <CanvasManager itemId={itemId} close={() => setDialog('none')} />}
      {dialog === 'playlist' && <AddToPlaylist http={http} items={queued ? (q?.items.map((x) => x.itemId) ?? []) : itemId ? [itemId] : []} close={() => { setDialog('none'); setQueued(false) }} />}
      {dialog === 'fix' && lyrics && <FixLyrics http={http} lyrics={lyrics} time={timeLyrics} saved={() => setFixed((n) => n + 1)} close={() => setDialog('none')} />}
      {timing && <Suspense fallback={null}><LyricTiming http={http} songId={timing.item} title={timing.title} saved={() => setFixed((n) => n + 1)} close={() => setTiming(null)} /></Suspense>}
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
    <div className="mu-seek" dir="ltr">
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

function Heart({ on }: { on: boolean }) {
  return <svg viewBox="0 0 24 24" width="1.2em" height="1.2em" aria-hidden="true" fill={on ? 'currentColor' : 'none'} stroke="currentColor" strokeWidth="2">
    <path d="M12 20.5C4.5 15.5 3 12 3 8.8A4.8 4.8 0 0112 6.5a4.8 4.8 0 019 2.3c0 3.2-1.5 6.7-9 11.7z" />
  </svg>
}

function Repeat({ one }: { one: boolean }) {
  return <svg viewBox="0 0 24 24" width="1.2em" height="1.2em" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
    <path d="M17 2l4 4-4 4M3 11V9a3 3 0 013-3h15M7 22l-4-4 4-4M21 13v2a3 3 0 01-3 3H3" />
    {one && <path d="M11 10.5l1.5-1v5" />}
  </svg>
}

function LyricsIcon() {
  return <svg viewBox="0 0 24 24" width="1.2em" height="1.2em" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
    <path d="M3 6h9M3 12h7M3 18h7M18 17V5l3 2" /><circle cx="15.5" cy="17" r="2.5" />
  </svg>
}

function Volume({ engine, tip }: { engine: Engine; tip?: boolean }) {
  const percent = Math.round((engine.muted ? 0 : engine.volume) * 100)
  return (
    <div className="mu-volume" dir="ltr">
      <IconButton label={engine.muted ? t('Unmute') : t('Mute')} hideTip={!tip} aria-pressed={engine.muted} onClick={engine.toggleMute}>{engine.muted ? <IconMute /> : <IconVolume />}</IconButton>
      <input type="range" min={0} max={100} step={2} value={percent} aria-label={t('Volume')} aria-valuetext={t('{n}%', { n: percent })}
        style={{ '--done': percent + '%' } as CSSProperties} onChange={(e) => engine.setVolume(Number(e.target.value) / 100)} />
    </div>
  )
}
