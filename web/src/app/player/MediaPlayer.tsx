// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The app's player for films, episodes, videos and music: asks the server how to play the title (startPlayback, with
// what this browser plays), plays the answer (the file as it is, or HLS through hls.js where the browser doesn't play
// HLS itself), keeps the person's place (saveProgress) and tells the server when it stops (stopPlayback). The host
// (PlayerHost) draws it full screen on its own page, or as a small bar in the corner elsewhere, as the same element.
// Loaded only when something plays: hls.js only when a stream needs it. It also plays a stream the server gives by
// address (a play action's url, a view's play({stream})): as it is, with no session, place or tracks.

import { lazy, Suspense, useCallback, useEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent, type ReactNode } from 'react'
import { t } from '../../i18n'
import { IconCheck, IconClose, IconExpand } from '../../icons'
import { getItem, getLyrics, getOutsideStream, listModuleActions, saveProgress, startPlayback, stopPlayback, type Item, type ModulePlayerControl, type Playback } from '../api/client.generated'
import type { Http } from '../api/http'
import { useModuleRun } from '../settings/moduleRun'
import { useSession } from '../session'
import { tellTimeOver } from '../timeover'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { thisDevice } from './device'
import { clock, isHls, outsideTicket, playedElsewhere, progressOf, SAVE_EVERY_MS, plainAudio, plainSubtitle, soundOnly, streamPlayback, trackName } from './media'
import type { PlayerView } from './PlayerHost'
import { asked, deviceChoice, deviceStreaming, holds, qualityAsked, setDeviceChoice, setDeviceStreaming, streamingAsked, type DeviceStreaming, type Where } from './quality'
import type { PartyLink } from './party'
import { ladderOptions, streamingSoon, trackWords } from './streaming'
import { useFrame } from './useFrame'
import { TimedBookmarks } from './TimedBookmarks'
import { isBackKey } from '../../ui/spatial'
import { IconDevices } from '../../icons'
import { useRemote, useSteered } from '../remote/RemoteProvider'
import { inBook } from '../audio/book'
import { requestPlay } from '../music/request'
import { musicSpec, NOW_PLAYING } from '../music/spec'
import { usePlayerHostActions } from './PlayerHost'
import { mediaKind } from '../remote/rules'
import { stateOf, steer } from '../remote/steer'
import { seekTo } from '../remote/rules'
import { useViewPrefs, type Scope, type ViewPrefs } from '../../player/viewPrefs'
import { StereoLayer } from '../../player/disc/Layers'
import { pictureRect, useViewKey, type Rect } from './stereo'
import { useMedia } from '../../ui/useMedia'
import { isFinger, pictureTap, sideOf, SKIP_SECONDS, tapRun, type TapRun } from '../../player/gestures'
import './player.css'

// Only for who opens the words.
const LyricsPanel = lazy(() => import('./LyricsPanel').then((m) => ({ default: m.LyricsPanel })))

type Hls = { loadSource: (url: string) => void; attachMedia: (m: HTMLMediaElement) => void; destroy: () => void }
type Chosen = { audioTrack?: number; subtitleTrack?: number }

// As the Rust client: back 10 seconds and on 30.
const BACK_S = 10
const FORWARD_S = 30
const SPEEDS = [0.5, 0.75, 1, 1.25, 1.5, 2]

// The media keys of a remote or a keyboard.
const MEDIA_KEYS: Record<string, 'toggle' | 'play' | 'pause' | 'back' | 'on'> = {
  MediaPlayPause: 'toggle', MediaPlay: 'play', MediaPause: 'pause', MediaRewind: 'back', MediaFastForward: 'on',
}

// What a stream from outside is, read from its answer's headers; the rest of the answer is left unread.
async function sentType(http: Http, url: string): Promise<string> {
  const ticket = outsideTicket(url)
  if (!ticket) return ''
  const stop = new AbortController()
  try { return (await getOutsideStream(http, ticket, { signal: stop.signal })).headers.get('Content-Type') ?? '' }
  finally { stop.abort() }
}

/**
 * What plays: an item, from `atMs` (undefined for where the person got to, 0 for the start), or a stream of this server
 * by its address, with a title to show and muted when asked.
 */
export type Source = { item: string; atMs: number | undefined } | { stream: string; title?: string; muted?: boolean }

export default function MediaPlayer({ http, source, view, party }: { http: Http; source: Source; view: PlayerView; party?: PartyLink }) {
  const itemId = 'item' in source ? source.item : null
  const stream = 'stream' in source ? source : null
  const playing = itemId ?? stream!.stream
  const atMs = 'item' in source ? source.atMs : undefined
  const video = useRef<HTMLVideoElement | null>(null)
  const hls = useRef<Hls | null>(null)
  const [item, setItem] = useState<Item | null>(null)
  const [playback, setPlayback] = useState<Playback | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [time, setTime] = useState({ now: 0, duration: 0, paused: true, waiting: true })
  const [shownSub, setShownSub] = useState<number | null>(null)
  const [speed, setSpeed] = useState(1)
  const [shown, setShown] = useState(true)
  // This device's choices for the picture and the controls over it: for every video, or for this one, which then wins.
  // 3D is only ever this one's.
  const prefs = useViewPrefs(useViewKey(playing))
  const view_ = prefs.prefs
  const changeView = (patch: Partial<ViewPrefs>) => prefs.update(patch, prefs.scope)
  const [streaming, setStreaming] = useState<DeviceStreaming>(deviceStreaming)
  // In a party: the latest of what it says, for the handlers that outlive a render.
  const joined = useRef(party)
  joined.current = party
  // The seek bar's place while it is held, in a party: everyone is moved once, when it is let go.
  const [scrub, setScrub] = useState<number | null>(null)
  const wide = useMedia('(min-width: 901px) and (pointer: fine)')
  const simple = view_.controls === 'simple' || (view_.controls === 'auto' && !wide)
  const [sheet, setSheet] = useState<Tab | null>(null)
  // This device's own choice of picture size and data rate, for where it is now. Null for a stream, which plays as it is.
  const [quality, setQuality] = useState<{ where: Where; chosen: string } | null>(null)
  // The panel gives the focus back to what opened it when it closes, so a remote and a screen reader stay in place.
  const opener = useRef<HTMLElement | null>(null)
  const openSheet = (tab: Tab) => { opener.current = document.activeElement as HTMLElement | null; setSheet(tab) }
  const closeSheet = () => {
    setSheet(null)
    requestAnimationFrame(() => { const to = opener.current?.isConnected ? opener.current : root.current; to?.focus({ preventScroll: true }) })
  }
  // Whether this title can have words: a song, or a music video. The server says, and looks nothing up online for it.
  const [canSing, setCanSing] = useState(false)
  const [lyrics, setLyrics] = useState(false)
  const lyricsButton = useRef<HTMLButtonElement | null>(null)
  const kind = item?.kind
  useEffect(() => {
    setCanSing(false); setLyrics(false)
    if (!itemId || (kind !== 'track' && kind !== 'video')) return
    let on = true
    getLyrics(http, itemId).then(() => { if (on) setCanSing(true) }, () => {})
    return () => { on = false }
  }, [http, itemId, kind])
  const closeLyrics = () => {
    setLyrics(false); setShown(true)
    requestAnimationFrame(() => (lyricsButton.current ?? root.current)?.focus({ preventScroll: true }))
  }
  // The controls modules add to the player: those for this kind of title, and an administrator's only for one.
  const [controls, setControls] = useState<ModulePlayerControl[]>([])
  useEffect(() => {
    if (!itemId) { setControls([]); return }
    let on = true
    listModuleActions(http).then((l) => { if (on) setControls(l.playerControls) }, () => {})
    return () => { on = false }
  }, [http, itemId])
  const role = useSession().me?.role
  const modules = useModuleRun(t('A module'))
  // An empty list of kinds is for any title; a title whose kind isn't known yet is none of the named ones.
  const extras = itemId && item ? controls.filter((c) => (role === 'admin' || c.admin === false)
    && (!c.mediaKinds.length || c.mediaKinds.includes(item.kind) || (!!item.moduleKind && c.mediaKinds.includes(item.moduleKind)))) : []
  const runControl = (c: ModulePlayerControl) => {
    closeSheet()
    // After the focus is back where it was, so a question or a password box returns it there too.
    requestAnimationFrame(() => void modules.run(c, { item: itemId! }))
  }
  const hide = useRef<ReturnType<typeof setTimeout> | null>(null)
  const current = useRef<Playback | null>(null)
  const lastSave = useRef(0)
  const gone = useRef(false)

  // Sound alone is the music player's: it is asked for the title, and takes this player's place. An audiobook's own
  // page (/listen) keeps this one, which it steers.
  const host = usePlayerHostActions()
  // The answer may come after the player went to the corner: how it is drawn now is what counts.
  const drawn = useRef(view)
  drawn.current = view
  const toMusic = (atMs: number | undefined) => {
    if (!itemId || inBook(itemId) || window.location.pathname.startsWith('/listen/')) return false
    // A queue another device sent here goes along.
    requestPlay({ item: itemId, atMs, queue: remote.device?.queueOf(itemId) })
    if (drawn.current.docked) host.register(musicSpec(http))
    else drawn.current.handOver(NOW_PLAYING)
    return true
  }
  const remote = useRemote()

  // Asks the server for the title at a place, with the tracks chosen, and plays the answer.
  const start = useCallback(async (positionMs: number | undefined, chosen: Chosen = {}) => {
    setFailed(null)
    const was = current.current
    try {
      // Where the choices can't be read, or not soon, it plays as if there were none.
      const mine = itemId ? await streamingSoon(http) : null
      const own = mine ? deviceChoice(mine.away ? 'away' : 'home') : 'auto'
      const p = itemId ? await startPlayback(http, itemId, { ...asked(thisDevice(), mine ? holds(mine, own) : undefined), ...qualityAsked(own), ...streamingAsked(), ...(positionMs === undefined ? {} : { positionMs }), ...chosen }) : streamPlayback(stream!.stream, await sentType(http, stream!.stream))
      const page = playedElsewhere(p)
      if (page !== undefined && joined.current) { setFailed(new Error(t('A watch party can’t play this kind of title.'))); return }
      if (page !== undefined) {
        // Nothing was started, so there is nothing to stop and no place to keep.
        if (page && !gone.current) view.handOver(page)
        else if (!page) setFailed(new Error(t('This app can’t play this disc yet.')))
        return
      }
      if (itemId && !p.hasVideo && !gone.current && !joined.current && toMusic(positionMs)) {
        if (p.id) void stopPlayback(http, p.id).catch(() => {})
        return
      }
      if (was?.id) void stopPlayback(http, was.id).catch(() => {})
      current.current = p
      setPlayback(p)
      setShownSub(p.subtitleTrack ?? plainSubtitle(p.subtitleTracks) ?? null)
      const v = video.current
      if (!v) return
      hls.current?.destroy()
      hls.current = null
      v.removeAttribute('src')
      if (stream) v.muted = stream.muted === true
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
      // In a party the room says whether it plays.
      if (!joined.current) void v.play().catch(() => { /* the browser wants a press first: the play button is there */ })
      if (mine) setQuality({ where: mine.away ? 'away' : 'home', chosen: deviceChoice(mine.away ? 'away' : 'home') })
    } catch (e) { setFailed(e); tellTimeOver(e) }
  }, [http, playing]) // eslint-disable-line react-hooks/exhaustive-deps

  // The title and the first answer; when it goes, the server is told it stopped and where it got to.
  useEffect(() => {
    let on = true
    gone.current = false
    // Held here: the ref is already empty when the player is taken down, and the place would be lost.
    const v = video.current
    if (itemId) getItem(http, itemId).then((i) => { if (on) setItem(i) }, () => {})
    void start(atMs)
    return () => {
      on = false
      gone.current = true
      if (v && itemId && current.current) void saveProgress(http, itemId, progressOf(v.currentTime, v.duration)).catch(() => {})
      if (current.current?.id) void stopPlayback(http, current.current.id).catch(() => {})
      current.current = null
      hls.current?.destroy()
      hls.current = null
    }
  }, [http, playing]) // eslint-disable-line react-hooks/exhaustive-deps

  // Where it is, for the controls, and the person's place kept every so often, on pause and at the end.
  useEffect(() => {
    const v = video.current
    if (!v) return
    const keep = (force: boolean) => {
      if (!itemId || !current.current || (!force && Date.now() - lastSave.current < SAVE_EVERY_MS)) return
      lastSave.current = Date.now()
      void saveProgress(http, itemId, progressOf(v.currentTime, v.duration)).catch(() => {})
    }
    const upd = () => setTime({ now: v.currentTime, duration: v.duration || (current.current?.runtimeMs ?? 0) / 1000, paused: v.paused, waiting: v.readyState < 3 && !v.paused })
    const tick = () => { upd(); keep(false) }
    const paused = () => { upd(); keep(true) }
    // The browser couldn't play what it was given: said, with a try again that asks the server afresh.
    const broke = () => { if (v.error && current.current) setFailed(new Error(t('This browser couldn’t play it.'))) }
    const events: [string, () => void][] = [['error', broke], ['timeupdate', tick], ['pause', paused], ['ended', paused], ['play', upd], ['playing', upd], ['waiting', upd], ['durationchange', upd], ['seeked', upd]]
    events.forEach(([e, f]) => v.addEventListener(e, f))
    return () => events.forEach(([e, f]) => v.removeEventListener(e, f))
  }, [http, playing]) // eslint-disable-line react-hooks/exhaustive-deps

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
  // Kept with the room while this playback plays.
  useEffect(() => {
    const m = video.current
    if (m && playback && joined.current) return joined.current.follow(m, playback)
  }, [playback])
  // A press that lets this browser sound, in a party: started within the press, and held again if the room is.
  const join = () => { joined.current?.join(); void video.current?.play().then(() => { if (joined.current?.paused) video.current?.pause() }, () => {}) }
  // Play and pause: here, or for everyone in a party.
  const setPlaying = (on: boolean) => {
    const p = joined.current
    if (p) { if (p.needsPress) join(); else if (on === p.paused) p.send({ type: on ? 'play' : 'pause' }); return }
    const m = v()
    if (!m) return
    if (on) void m.play().catch(() => {}); else m.pause()
  }
  const toggle = () => setPlaying(joined.current ? joined.current.paused : !!v()?.paused)
  const seekPlace = (to: number) => {
    const m = v()
    if (!m) return
    const at = Math.max(0, Math.min(m.duration || Infinity, to))
    if (joined.current) joined.current.send({ type: 'seek', positionSec: at }); else m.currentTime = at
  }
  const seekBy = (s: number) => { const m = v(); if (m) seekPlace(m.currentTime + s) }
  const release = () => { if (scrub !== null) { seekPlace(scrub); setScrub(null) } }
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
  const chooseQuality = (entry: string) => { if (!quality) return; setDeviceChoice(quality.where, entry); setQuality({ ...quality, chosen: entry }); void start(here(), { audioTrack: playback?.audioTrack, subtitleTrack: playback?.subtitleTrack }) }
  const chooseStreaming = (x: DeviceStreaming) => { setDeviceStreaming(x); setStreaming(x); void start(here(), { audioTrack: playback?.audioTrack, subtitleTrack: playback?.subtitleTrack }) }
  const chooseSpeed = (x: number) => { if (joined.current) { joined.current.send({ type: 'rate', rate: x }); return } const m = v(); if (m) { m.defaultPlaybackRate = x; m.playbackRate = x } setSpeed(x) }

  // The controls show on a press or a key and go after a while of playing, as the Rust client's do.
  const wake = () => {
    setShown(true)
    if (hide.current) clearTimeout(hide.current)
    const after = view_.hideAfter
    if (after > 0) hide.current = setTimeout(() => { if (!v()?.paused) setShown(false) }, after * 1000)
  }
  useEffect(() => () => { if (hide.current) clearTimeout(hide.current) }, [])
  useEffect(() => { if (time.paused) setShown(true) }, [time.paused])
  useEffect(() => { if (party?.needsPress) setShown(true) }, [party?.needsPress])

  // Keys, as on a remote: on the picture, OK shows the controls and the arrows seek; on the controls, the arrows move
  // between them (tv.ts); Back or Escape goes back to the page with it playing in the corner.
  const root = useRef<HTMLDivElement | null>(null)
  useEffect(() => { if (!view.docked) root.current?.focus({ preventScroll: true }) }, [view.docked])
  // A remote's or a keyboard's media keys work wherever the focus is, docked too.
  const mediaKey = useRef<(key: string) => boolean>(() => false)
  mediaKey.current = (key) => {
    const media = MEDIA_KEYS[key]
    if (!media) return false
    if (media === 'toggle') toggle(); else if (media === 'play') setPlaying(true); else if (media === 'pause') setPlaying(false); else seekBy(media === 'back' ? -BACK_S : FORWARD_S)
    return true
  }
  useEffect(() => {
    const on = (e: globalThis.KeyboardEvent) => { if (!e.defaultPrevented && mediaKey.current(e.key)) e.preventDefault() }
    window.addEventListener('keydown', on)
    return () => window.removeEventListener('keydown', on)
  }, [])
  const keys = (e: KeyboardEvent) => {
    if (view.docked || sheet || e.defaultPrevented) return
    // The party's panel has its own keys: typing there steers nothing.
    if ((e.target as Element).closest?.('.pt-panel')) return
    wake()
    const onPicture = e.target === root.current
    if (isBackKey(e) || e.key === 'Escape') { e.preventDefault(); view.dock(); return }
    if (onPicture && e.key === 'Enter') { e.preventDefault(); requestAnimationFrame(() => root.current?.querySelector<HTMLElement>('.ap-play')?.focus({ preventScroll: true })); return }
    if (!onPicture && (e.key === ' ' || e.key === 'Enter')) return
    if (e.key === ' ' || e.key === 'k') { e.preventDefault(); toggle() }
    else if (onPicture && e.key === 'ArrowLeft') { e.preventDefault(); seekBy(-BACK_S) }
    else if (onPicture && e.key === 'ArrowRight') { e.preventDefault(); seekBy(FORWARD_S) }
  }

  // A press on the picture, by the one rule every player keeps (player/gestures.ts): a finger's tap shows or hides the
  // controls, a double tap on the left or right third skips back or on (and each more tap again), a mouse's click plays
  // and pauses. The controls are put back as they were when a run turns out to be a skip.
  const run = useRef<TapRun | null>(null)
  const [skipped, setSkipped] = useState<{ side: 'left' | 'right'; total: number; n: number } | null>(null)
  useEffect(() => { if (!skipped) return; const id = window.setTimeout(() => setSkipped(null), 700); return () => window.clearTimeout(id) }, [skipped])
  const press = (e: PointerEvent<HTMLVideoElement>) => {
    if (view.docked || e.button > 0) return
    const box = e.currentTarget.getBoundingClientRect()
    const hidden = !shown
    if (isFinger(e.pointerType)) {
      const x = (e.clientX - box.left) / Math.max(1, box.width)
      const step = tapRun(run.current, { at: e.timeStamp, side: sideOf(document.dir === 'rtl' ? 1 - x : x), hidden })
      run.current = step.run
      if (step.skip) {
        seekBy(step.skip * SKIP_SECONDS)
        if (step.restoreHidden !== null) { if (step.restoreHidden) setShown(false); else wake() }
        setSkipped((was) => ({ side: step.skip < 0 ? 'left' : 'right', total: step.total, n: (was?.n ?? 0) + 1 }))
        return
      }
    }
    const did = pictureTap({ pointerType: e.pointerType, hidden, paused: time.paused, menuOpen: !!sheet, onBar: e.clientY > box.bottom - box.height / 5 })
    if (did === 'show') wake()
    else if (did === 'hide') setShown(false)
    else if (did === 'toggle-play') { toggle(); wake() }
  }

  const title = (itemId ? item?.title : stream?.title) || t('Playing')
  const sound = soundOnly(item?.kind)
  const words = trackWords()
  const left = Math.max(0, time.duration - time.now)
  const audio = playback?.audioTracks.map((a, n) => ({ id: a.index, label: trackName(a, n, words), on: a.index === (playback.audioTrack ?? plainAudio(playback.audioTracks)) })) ?? []
  const subtitles = playback ? [{ id: -1, label: t('Off'), on: shownSub === null && playback.subtitleTrack === undefined },
    ...playback.subtitleTracks.map((s, n) => ({ id: s.index, label: trackName(s, n, words), on: s.index === (shownSub ?? playback.subtitleTrack) }))] : []
  const speedNow = party?.rate ?? speed
  const speeds = [...new Set([...SPEEDS, speedNow])].sort((a, b) => a - b).map((x) => ({ id: x, label: x === 1 ? t('Normal') : `${x}×`, on: x === speedNow }))
  // Steered from another device, and handed over to one.
  const length = () => { const m = v(); return m && m.readyState > 0 ? m.duration || (playback?.runtimeMs ?? 0) / 1000 : 0 }
  const tracksNow = () => ({
    ...(audio.length ? { audio: String(audio.find((a) => a.on)?.id ?? '') } : {}),
    ...(subtitles.length > 1 ? { subtitle: subtitles.find((s) => s.on && s.id >= 0) ? String(subtitles.find((s) => s.on)!.id) : 'off' } : {}),
  })
  useSteered(itemId ? {
    kind: sound ? 'audio' : 'video', item: itemId,
    state: () => ({
      ...stateOf(v(), length(), time.waiting), ...tracksNow(),
      audioTracks: audio.map((a) => ({ id: String(a.id), label: a.label })),
      subtitleTracks: subtitles.filter((s) => s.id >= 0).map((s) => ({ id: String(s.id), label: s.label })),
    }),
    command: (c) => {
      const m = v()
      const pick = (list: { id: number }[], id: string | undefined) => { const one = list.find((x) => x.id >= 0 && String(x.id) === id); if (!one) throw new Error(t('That track isn’t here.')); return one.id }
      const p = joined.current
      // In a party, what moves everyone is only for who may; this device's sound and tracks stay its own.
      if (p && ['resume', 'pause', 'seek', 'rate', 'next', 'previous'].includes(c.type)) {
        if (!p.canControl) throw new Error(t('Only the host controls this watch party.'))
        if (c.type === 'resume' || c.type === 'pause') setPlaying(c.type === 'resume')
        else if (c.type === 'seek') { if (m) seekPlace(seekTo(c, m.currentTime, length())) }
        else if (c.type === 'rate') chooseSpeed(c.rate ?? 1)
        else p.send({ type: c.type })
        return
      }
      if (c.type === 'stop') view.close()
      else if (c.type === 'audio') chooseAudio(pick(audio, c.audio))
      else if (c.type === 'subtitle') chooseSubtitle(c.subtitle === 'off' ? null : pick(subtitles, c.subtitle))
      else if (c.type === 'next') throw new Error(t('Nothing comes next.'))
      else if (m && c.type === 'previous') m.currentTime = 0
      else if (m && steer(m, c, length())) { if (c.type === 'rate') chooseSpeed(m.playbackRate) }
    },
  } : null, v, [playback, shownSub, failed, sound])
  const sizes = quality && !sound ? ladderOptions(t('Follow my account'), playback?.ladder, quality.chosen) : []
  // A picture of the moment under the mouse on the seek bar, or held in a party, to the nearest five seconds.
  const [peek, setPeek] = useState<number | null>(null)
  const peekAt = view.docked || !shown || !view_.seekBar ? null : scrub ?? peek
  const peekFrame = useFrame(http, playback?.hasVideo ? itemId : null, peekAt === null ? null : Math.floor(peekAt / 5) * 5, 320)
  // Where the picture is drawn, for 3D: the canvas lies over it in the element's place.
  const [stereo, setStereo] = useState<Rect | null>(null)
  const wants3d = view_.stereo !== 'off' && !view.docked && !sound
  useEffect(() => {
    const m = video.current
    if (!wants3d || !m) { setStereo(null); return }
    const measure = () => setStereo(pictureRect(m))
    measure()
    m.addEventListener('loadedmetadata', measure)
    const watch = typeof ResizeObserver === 'function' ? new ResizeObserver(measure) : null
    watch?.observe(m)
    return () => { m.removeEventListener('loadedmetadata', measure); watch?.disconnect() }
  }, [wants3d, playback])
  return (
    <>
    <div ref={root} tabIndex={view.docked ? undefined : -1} className={'ap' + (view.docked ? ' ap-docked' : ' ap-full') + (sound ? ' ap-sound' : '') + (shown || view.docked ? ' ap-shown' : '')}
      role={view.docked ? undefined : 'dialog'} aria-modal={view.docked ? undefined : true} aria-label={view.docked ? undefined : title}
      data-panel={party?.aside ? '' : undefined}
      onKeyDown={keys} onPointerMove={view.docked ? undefined : (e) => { if (!isFinger(e.pointerType)) wake() }}>
      <video ref={video} style={stereo ? { opacity: 0 } : undefined} className={view_.picture === 'fill' && !view.docked ? 'ap-video ap-fill' : 'ap-video'} playsInline preload="auto" aria-hidden={sound || undefined} crossOrigin="use-credentials"
        onPointerUp={press}>
        {playback?.subtitleTracks.filter((s) => s.url).map((s, n) => (
          <track key={s.index} id={String(s.index)} kind="subtitles" src={s.url} srcLang={s.language} label={trackName(s, n, words)} />
        ))}
      </video>
      {stereo && <StereoLayer video={video} rect={stereo} mode={view_.stereo as 'sbs' | 'ou'} out={view_.stereoOut} />}
      {party && !view.docked && <p className="ap-note" role="status">{party.waiting}</p>}
      {party?.needsPress && !view.docked && <div className="ap-over"><button type="button" className="ap-pill ap-accent" onClick={join}>{t('Press to watch along')}</button></div>}
      {skipped && !view.docked && <div key={skipped.n} className={'ap-skip ap-skip-' + skipped.side} role="status">
        {skipped.side === 'left' ? t('Back {n} seconds', { n: skipped.total }) : t('Forward {n} seconds', { n: skipped.total })}</div>}
      {sound && !view.docked && <div className="ap-sound-title" aria-hidden="true">{title}</div>}
      {failed ? <div className="ap-failed"><LoadFailed what={title} why={why(failed)} retry={() => void start(here() || undefined)} /></div> : null}
      {!failed && time.waiting && !view.docked && !party?.needsPress && <div className="ap-wait"><Spinner /></div>}
      {view.docked ? (
        <div className="ap-bar">
          <span className="ap-bar-title">{title}</span>
          <button type="button" className="ap-pill ap-accent" onClick={toggle}>{party?.needsPress ? t('Press to watch along') : time.paused ? t('Play') : t('Pause')}</button>
          <button type="button" className="ap-pill" onClick={view.expand} aria-label={t('Back to the player')}><IconExpand /></button>
          <button type="button" className="ap-pill" onClick={view.close} aria-label={t('Stop')}><IconClose /></button>
        </div>
      ) : (
        <div className="ap-controls" hidden={!shown}>
          <div className="ap-top">
            <button type="button" className="ap-pill" onClick={view.dock}>{t('Back')}</button>
            <h1 className="ap-title">{title}</h1>
            {party?.buttons}
            {canSing && <button ref={lyricsButton} type="button" className="ap-pill" aria-expanded={lyrics} onClick={() => (lyrics ? closeLyrics() : setLyrics(true))}>{lyrics ? t('Hide the lyrics') : t('Lyrics')}</button>}
            {itemId && remote.allowed && <button type="button" className="ap-pill" aria-label={t('Play on another device')}
              onClick={() => remote.open({ item: itemId, title, kind: mediaKind(item?.kind), stop: view.close, now: () => ({ positionSec: v()?.currentTime ?? 0, ...tracksNow() }) })}><IconDevices /></button>}
            <button type="button" className="ap-pill" onClick={() => openSheet('audio')} aria-label={t('Audio, subtitles, speed and quality')}>{t('Settings')}</button>
          </div>
          <div className="ap-bottom">
            <div className="ap-times">
              <span>{clock(scrub ?? time.now)}</span>
              {time.duration > 0 && <span aria-label={t('{time} left', { time: clock(left) })}>−{clock(left)}</span>}
            </div>
            {view_.seekBar && view_.chapterMarks && (playback?.chapters.length ?? 0) > 1 && time.duration > 0 && (
              <div className="ap-marks" aria-hidden="true">{playback!.chapters.slice(1).map((c) => <span key={c.startMs} style={{ insetInlineStart: `${Math.min(100, c.startMs / 10 / time.duration)}%` }} />)}</div>
            )}
            {peekAt !== null && peekFrame.url && time.duration > 0 && (
              <div aria-hidden="true" style={{ position: 'relative', blockSize: 0 }}>
                <figure style={{ position: 'absolute', insetBlockEnd: 0, insetInlineStart: `clamp(0px, calc(${(peekAt / time.duration) * 100}% - 5rem), calc(100% - 10rem))`, inlineSize: '10rem', margin: 0, pointerEvents: 'none', textAlign: 'center', background: 'var(--scrim)', color: 'var(--on-image)', borderRadius: 'var(--r-sm)' }}>
                  <img src={peekFrame.url} alt="" style={{ display: 'block', inlineSize: '100%', borderRadius: 'var(--r-sm)' }} />
                  <figcaption>{clock(peekAt)}</figcaption>
                </figure>
              </div>
            )}
            {view_.seekBar && <input type="range" className="ap-seek" min={0} max={Math.max(1, Math.round(time.duration))} step={1} value={Math.round(scrub ?? time.now)} disabled={party && !party.canControl}
              aria-label={party ? t('Seek for everyone') : t('Seek')} aria-valuetext={t('{now} of {total}', { now: clock(time.now), total: clock(time.duration) })}
              style={{ '--done': `${time.duration > 0 ? (time.now / time.duration) * 100 : 0}%` } as CSSProperties}
              onChange={(e) => { if (party) { setScrub(Number(e.target.value)); return } const m = v(); if (m) m.currentTime = Number(e.target.value) }}
              onPointerUp={release} onKeyUp={release} onBlur={release}
              onPointerLeave={() => setPeek(null)}
              onPointerMove={(e) => {
                if (isFinger(e.pointerType)) return
                const box = e.currentTarget.getBoundingClientRect()
                const x = (e.clientX - box.left) / Math.max(1, box.width)
                setPeek(Math.max(0, Math.min(1, document.dir === 'rtl' ? 1 - x : x)) * time.duration)
              }} />}
            <div className="ap-row">
              <button type="button" className="ap-pill ap-accent ap-play" onClick={toggle}>{time.paused ? t('Play') : t('Pause')}</button>
              {!simple && <><button type="button" className="ap-pill ap-step" onClick={() => seekBy(-BACK_S)} aria-label={t('Back {n} seconds', { n: BACK_S })}>−{BACK_S} s</button>
              <button type="button" className="ap-pill ap-step" onClick={() => seekBy(FORWARD_S)} aria-label={t('Forward {n} seconds', { n: FORWARD_S })}>+{FORWARD_S} s</button></>}
            </div>
            {party && !party.canControl && <p className="ap-none">{t('Only the host controls this watch party.')}</p>}
          </div>
        </div>
      )}
      {party?.aside}
      {lyrics && itemId && !view.docked && <Suspense fallback={null}><LyricsPanel http={http} itemId={itemId} video={video} isVideo={!sound} close={closeLyrics} /></Suspense>}
      {sheet && !view.docked && (
        <Sheet tab={sheet} onTab={setSheet} onClose={closeSheet} view={view_} changeView={changeView} scope={prefs.scope} setScope={itemId ? prefs.setScope : undefined}
          streaming={itemId ? { value: streaming, set: chooseStreaming } : undefined}
          marks={itemId && item && item.libraryKind !== 'audiobooks' && (item.kind === 'movie' || item.kind === 'episode' || item.kind === 'video')
            ? <TimedBookmarks key={itemId} item={itemId} here={() => ({ seconds: Math.floor(v()?.currentTime ?? 0) })} go={(p) => { closeSheet(); seekPlace(p.seconds) }} /> : undefined}
          extras={extras.map((c) => ({ key: c.module + '.' + c.id, label: c.label, run: () => runControl(c) }))} busy={modules.busy}
          lists={{ audio: [audio, chooseAudio], subtitles: [subtitles, (id) => chooseSubtitle(id < 0 ? null : id)], speed: [speeds, chooseSpeed], quality: [sizes.map((o, id) => ({ id, label: o.label, on: o.on })), (id) => chooseQuality(sizes[id].value)] }} />
      )}
    </div>
    {/* Outside the player's element, so its keys don't steer the video. */}
    {modules.dialog}
    </>
  )
}

type Tab = 'audio' | 'subtitles' | 'speed' | 'quality' | 'view' | 'marks' | 'more'
type Choice = { id: number; label: string; on: boolean }
const TABS: [Tab, string][] = [['audio', 'Audio'], ['subtitles', 'Subtitles'], ['speed', 'Speed'], ['quality', 'Quality'], ['view', 'Controls']]

// Audio, subtitles and speed, in a panel down the right with the picture still going behind it (the Rust client's sheet).
function Sheet({ tab, onTab, onClose, lists, view, changeView, scope, setScope, streaming, marks, extras, busy }: {
  tab: Tab; onTab: (t: Tab) => void; onClose: () => void; lists: Record<Exclude<Tab, 'view' | 'marks' | 'more'>, [Choice[], (id: number) => void]>; view: ViewPrefs; changeView: (p: Partial<ViewPrefs>) => void
  scope: Scope; setScope?: (s: Scope) => void
  /** How videos travel to this browser; none for a stream, which plays as it is. */
  streaming?: { value: DeviceStreaming; set: (v: DeviceStreaming) => void }
  /** This title's bookmarks; a title that takes none has no tab for them. */
  marks?: ReactNode
  /** What modules add for this title; with none there is no tab for them. */
  extras: { key: string; label: string; run: () => void }[]
  busy: boolean
}) {
  const box = useRef<HTMLDivElement | null>(null)
  useEffect(() => { box.current?.querySelector<HTMLElement>('[aria-checked="true"], [role="menuitemradio"], [role="menuitem"]')?.focus({ preventScroll: true }) }, [tab])
  const [list, pick] = tab === 'view' || tab === 'marks' || tab === 'more' ? [[], () => {}] as [Choice[], (id: number) => void] : lists[tab]
  const tabs: [Tab, string][] = [...TABS.map(([k, label]): [Tab, string] => [k, t(label)]), ...(marks ? [['marks', t('Bookmarks')] as [Tab, string]] : []), ...(extras.length ? [['more', t('More')] as [Tab, string]] : [])]
  const keys = (e: KeyboardEvent) => {
    if (e.key === 'Escape' || isBackKey(e)) { e.preventDefault(); e.stopPropagation(); onClose(); return }
    const all = [...(box.current?.querySelectorAll<HTMLElement>('[role="menuitemradio"], [role="menuitem"]') ?? [])]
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
            <button key={k} type="button" role="tab" aria-selected={k === tab} className={'ap-tab' + (k === tab ? ' on' : '')} onClick={() => onTab(k)}>{label}</button>
          ))}
        </div>
        {tab === 'view' ? <ViewChoices view={view} change={changeView} scope={scope} setScope={setScope} /> : tab === 'marks' ? marks : tab === 'more' ? <div className="ap-list" role="menu" aria-label={t('More')}>
          {extras.map((x) => <button key={x.key} type="button" role="menuitem" className="ap-choice" disabled={busy} onClick={x.run}><span><bdi>{x.label}</bdi></span></button>)}
        </div> : <div className="ap-list" role="menu" aria-label={t(TABS.find(([k]) => k === tab)![1])}>
          {list.length ? list.map((c) => (
            <button key={c.id} type="button" role="menuitemradio" aria-checked={c.on} className={'ap-choice' + (c.on ? ' on' : '')} onClick={() => pick(c.id)}>
              <span>{c.label}</span>{c.on && <IconCheck />}
            </button>
          )) : <p className="ap-none">{t('Nothing here to choose from.')}</p>}
        </div>}
        {tab === 'quality' && streaming && (
          <label className="ap-set"><span>{t('Streaming on this device')}</span>
            <select className="input" value={streaming.value} onChange={(e) => streaming.set(e.target.value as DeviceStreaming)}>
              <option value="auto">{t('Follow the server')}</option><option value="standard">{t('Standard')}</option><option value="robust">{t('Robust')}</option>
            </select></label>
        )}
      </div>
    </>
  )
}

// How a video looks while it plays, kept on this device.
function ViewChoices({ view, change, scope, setScope }: { view: ViewPrefs; change: (p: Partial<ViewPrefs>) => void; scope: Scope; setScope?: (s: Scope) => void }) {
  const pick = (label: string, value: string, options: [string, string][], set: (v: string) => void) => (
    <label className="ap-set"><span>{label}</span>
      <select className="input" value={value} onChange={(e) => set(e.target.value)}>{options.map(([v, name]) => <option key={v} value={v}>{name}</option>)}</select></label>
  )
  const tick = (label: string, checked: boolean, set: (v: boolean) => void) => (
    <label className="ap-set"><span>{label}</span><input type="checkbox" checked={checked} onChange={(e) => set(e.target.checked)} /></label>
  )
  return (
    <div className="ap-list">
      {pick(t('Control bar'), view.controls, [['auto', t('Automatic')], ['detailed', t('Detailed')], ['simple', t('Simple')]], (v) => change({ controls: v as ViewPrefs['controls'] }))}
      {tick(t('Seek bar'), view.seekBar, (seekBar) => change({ seekBar }))}
      {tick(t('Chapter marks'), view.chapterMarks, (chapterMarks) => change({ chapterMarks }))}
      {pick(t('Hide the controls'), String(view.hideAfter), [['2', t('After {n} seconds', { n: 2 })], ['3.5', t('After {n} seconds', { n: 3.5 })], ['6', t('After {n} seconds', { n: 6 })], ['0', t('Never')]], (v) => change({ hideAfter: Number(v) }))}
      {pick(t('Picture'), view.picture, [['fit', t('Fit')], ['fill', t('Fill the screen')]], (v) => change({ picture: v as ViewPrefs['picture'] }))}
      {setScope && <>
        {pick(t('Apply to'), scope, [['global', t('All videos')], ['item', t('This video')]], (v) => setScope(v as Scope))}
        {pick(t('3D video'), view.stereo, [['off', t('Off')], ['sbs', t('Side by side')], ['ou', t('Over-under')]], (v) => change({ stereo: v as ViewPrefs['stereo'] }))}
        {view.stereo !== 'off' && pick(t('Show 3D as'), view.stereoOut, [['2d', t('2D (one eye)')], ['anaglyph', t('Red/cyan glasses')]], (v) => change({ stereoOut: v as ViewPrefs['stereoOut'] }))}
        <p className="ap-none">{t('3D settings never apply to other videos. Use them only for a 3D picture: on a 2D one they show half of it, stretched.')}</p>
      </>}
    </div>
  )
}
