// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The sound itself: two audio elements, one playing and one that has the next title ready, so one follows the other
// with next to no gap. Starting, moving through the queue, keeping the person's place and telling the server when a
// playback ends are here; nothing is drawn.
import { useCallback, useEffect, useMemo, useRef, useState, type RefObject } from 'react'
import { useNavigate } from 'react-router-dom'
import { t } from '../../i18n'
import { toast } from '../../ui/Toast'
import {
  advanceQueue, changeQueue, getAppChoices, getItem, getSongLoudness, listItems, recordView, saveProgress, setPlaybackRate, setQueueCurrent, startPlayback, startQueue,
  stopPlayback, type Item, type Playback, type PlaybackRequest, type QueueDirection, type QueueEntry, type RepeatMode,
} from '../api/client.generated'
import type { Http } from '../api/http'
import { useChanges } from '../events'
import { thisDevice } from '../player/device'
import { isHls, playPath, progressOf, SAVE_EVERY_MS } from '../player/media'
import { asked, deviceChoice, holds } from '../player/quality'
import { streamingSoon } from '../player/streaming'
import { useRemote } from '../remote/RemoteProvider'
import { tellTimeOver } from '../timeover'
import { why } from '../words'
import { currentEntry, isSong, nextEntry } from './model'
import { keepMuted, keepSpeed, keepVolume, mutedKept, speedKept, volumeKept } from './prefs'
import { onRequest, QUEUED, takeRequest, waitingRequest, type Asked } from './request'
import { useQueue } from './useQueue'
import { openGraph, type Graph } from './graph'
import { fadeLevels, gainShare, isAppleMobile, loadSound, saveSound, trimOf, type Sound } from './sound'

const PRELOAD_S = 20
export const SPEEDS = [0.75, 1, 1.25, 1.5, 1.75, 2, 2.5, 3]

type Hls = { loadSource: (url: string) => void; attachMedia: (m: HTMLMediaElement) => void; destroy: () => void }
/** What one of the two elements holds. */
type Slot = { entry: QueueEntry; playback: Playback; drop: () => void }

export type Time = { now: number; duration: number; paused: boolean; waiting: boolean }
export type Sleep = { kind: 'off' } | { kind: 'track' } | { kind: 'time'; minutes: number; until: number } | { kind: 'chapter'; until: number }

/** Whether this page has been pressed at all. Without a press nothing sounds by itself. */
export const pressed = () => (navigator as { userActivation?: { hasBeenActive: boolean } }).userActivation?.hasBeenActive ?? ((window.history.state?.idx ?? 0) > 0)

async function attach(el: HTMLAudioElement, p: Playback, atSec: number): Promise<() => void> {
  if (isHls(p) && !el.canPlayType('application/vnd.apple.mpegurl')) {
    const { default: Hls } = await import('hls.js')
    const h = new Hls({ startPosition: atSec }) as unknown as Hls
    h.loadSource(p.url)
    h.attachMedia(el)
    return () => h.destroy()
  }
  const at = () => { el.currentTime = atSec }
  el.addEventListener('loadedmetadata', at, { once: true })
  el.src = p.url
  return () => { el.removeEventListener('loadedmetadata', at); el.removeAttribute('src'); el.load() }
}

/** Every song of an album: the list gives at most 200 at a time. */
async function songsOf(http: Http, album: string): Promise<Item[]> {
  const all: Item[] = []
  let cursor: string | undefined
  do {
    const got = await listItems(http, { parent: album, kind: 'track', limit: 200, ...(cursor ? { cursor } : {}) })
    all.push(...got.items)
    cursor = got.nextCursor
  } while (cursor && all.length < 2000)
  return all
}

export type Engine = ReturnType<typeof useEngine>

export function useEngine(http: Http, silenced: boolean) {
  const store = useQueue(http)
  const navigate = useNavigate()
  const { device } = useRemote()
  const first = useRef<HTMLAudioElement | null>(null)
  const second = useRef<HTMLAudioElement | null>(null)
  const active = useRef<0 | 1>(0)
  const media = useRef<HTMLAudioElement | null>(null)
  const slots = useRef<[Slot | null, Slot | null]>([null, null])
  const elements = () => [first.current, second.current] as const
  const element = () => elements()[active.current]

  const [entry, setEntry] = useState<QueueEntry | null>(null)
  const [time, setTime] = useState<Time>({ now: 0, duration: 0, paused: true, waiting: false })
  const [failed, setFailed] = useState<unknown>(null)
  const [volume, setVolumeState] = useState(volumeKept)
  const [muted, setMuted] = useState(mutedKept)
  const [, setPaced] = useState(0)
  const [maxSpeed, setMaxSpeed] = useState(1)
  const [chapters, setChapters] = useState<Playback['chapters']>([])
  const maxRef = useRef(1)
  maxRef.current = maxSpeed
  const paceOf = useCallback((e: QueueEntry) => (isSong(e) ? 1 : Math.min(speedKept(e.kind), maxRef.current)), [])
  const [sound, setSoundState] = useState(loadSound)
  const soundRef = useRef(sound)
  soundRef.current = sound
  const graph = useRef<Graph | null>(null)
  const opening = useRef<Promise<void> | null>(null)
  // What each element plays at, as a share of the person's volume: a crossfade's ramp and the title's own correction.
  const fade = useRef<[number, number]>([1, 1])
  const trim = useRef<[number, number]>([1, 1])
  const fading = useRef<{ timer: number; old: 0 | 1 } | null>(null)
  const parents = useRef(new Map<string, string>())
  const loud = useRef({ volume, muted, silenced })
  loud.current = { volume, muted, silenced }
  const [sleep, setSleepState] = useState<Sleep>({ kind: 'off' })
  const sleepRef = useRef(sleep)
  sleepRef.current = sleep
  // What the player's info panel says about the sound: how it is sent, and the file it is from.
  const [info, setInfo] = useState<{ method: Playback['method']; source: Playback['source'] } | null>(null)
  const tellInfo = useCallback((p: Playback) => setInfo({ method: p.method, source: p.source }), [])
  const loading = useRef(0)
  // The entry last asked for. It has no slot until the server answers, and must not be loaded again meanwhile.
  const coming = useRef('')
  const busy = useRef(0)
  const preparing = useRef('')
  const lastSave = useRef(0)
  const retried = useRef('')
  const counted = useRef('')

  const save = useCallback((force: boolean) => {
    const slot = slots.current[active.current], m = element()
    if (!slot || !m || m.readyState === 0) return
    if (!force && Date.now() - lastSave.current < SAVE_EVERY_MS) return
    lastSave.current = Date.now()
    void saveProgress(http, slot.entry.itemId, { ...progressOf(m.currentTime, m.duration), paused: m.paused }).catch(() => {})
  }, [http])

  const release = useCallback((n: 0 | 1) => {
    const slot = slots.current[n]
    if (!slot) return
    slots.current[n] = null
    slot.drop()
    if (slot.playback.id) void stopPlayback(http, slot.playback.id).catch(() => {})
  }, [http])
  const dropStandby = useCallback(() => { if (fading.current) return; preparing.current = ''; release(active.current ? 0 : 1) }, [release])

  const level = useCallback(() => {
    const { volume: v, muted: m, silenced: s } = loud.current
    graph.current?.loudness(m || s ? 0 : v)
    elements().forEach((el, n) => {
      if (!el) return
      const routed = !!graph.current?.has(el)
      el.volume = (routed ? 1 : v) * fade.current[n] * trim.current[n]
      el.muted = !routed && (m || s)
    })
  }, [])
  const endFade = useCallback(() => {
    const f = fading.current
    if (!f) return
    window.clearInterval(f.timer)
    fading.current = null
    fade.current = [1, 1]
    level()
    release(f.old)
  }, [level, release])

  /** A song's own correction, and its measured loudness where that is wanted. */
  const trimFor = useCallback((n: 0 | 1) => {
    const slot = slots.current[n]
    if (!slot) return
    const own = trimOf(slot.playback.volumeMilliDb)
    trim.current[n] = own
    level()
    const mode = soundRef.current.replayGain
    if (mode === 'off' || !isSong(slot.entry)) return
    void getSongLoudness(http, slot.entry.itemId).then((l) => {
      if (slots.current[n] !== slot || soundRef.current.replayGain !== mode) return
      trim.current[n] = own * gainShare(mode, l)
      level()
    }, () => {})
  }, [http, level])
  useEffect(() => { trimFor(0); trimFor(1) }, [sound.replayGain, trimFor])

  /** Puts the sound graph in the way, once it is wanted and a press has allowed it. */
  const wire = useCallback((force = false) => {
    const all = () => { elements().forEach((el) => { if (el) graph.current?.route(el) }); level() }
    if (graph.current) { all(); graph.current.set(soundRef.current); return }
    if ((!force && !soundRef.current.eqOn) || opening.current) return
    opening.current = openGraph().then((g) => {
      opening.current = null
      if (!g) return
      if (!first.current?.isConnected) { g.close(); return }
      graph.current = g
      all()
      g.set(soundRef.current)
    })
  }, [level])
  /** The graph for karaoke and the cover's pulse, asked for after a press. Null where it can't be had. */
  const ensureGraph = useCallback(async () => {
    wire(true)
    await opening.current
    return graph.current
  }, [wire])
  const setSound = useCallback((change: Partial<Sound>) => {
    const to = { ...soundRef.current, ...change }
    soundRef.current = to
    setSoundState(to)
    saveSound(to)
    wire()
  }, [wire])

  const request = useCallback(async (): Promise<Pick<PlaybackRequest, 'device' | 'maxBitrateKbps'>> => {
    const mine = await streamingSoon(http)
    return asked(thisDevice(), mine ? holds(mine, deviceChoice(mine.away ? 'away' : 'home')) : undefined)
  }, [http])

  const applySound = useCallback((el: HTMLAudioElement, e: QueueEntry) => {
    const rate = paceOf(e)
    el.defaultPlaybackRate = rate
    el.playbackRate = rate
    const slot = slots.current.find((s) => s?.entry.entryId === e.entryId)
    if (slot?.playback.id && slot.playback.method !== 'direct') void setPlaybackRate(http, slot.playback.id, { ratePercent: Math.round(rate * 100) }).catch(() => {})
  }, [http, paceOf])

  // A title with a picture is the video player's: it takes the whole player over.
  const toVideo = useCallback((e: QueueEntry) => { navigate(playPath(e.itemId)) }, [navigate])

  /** Puts an answer of the server on the playing element. */
  const put = useCallback(async (e: QueueEntry, p: Playback, atSec: number, play: boolean, token: number) => {
    const n = active.current, el = element()
    if (!el || token !== loading.current) { if (p.id) void stopPlayback(http, p.id).catch(() => {}); return }
    release(n)
    const drop = await attach(el, p, atSec)
    if (token !== loading.current) { drop(); if (p.id) void stopPlayback(http, p.id).catch(() => {}); return }
    slots.current[n] = { entry: e, playback: p, drop }
    trimFor(n)
    applySound(el, e)
    setChapters(p.chapters)
    tellInfo(p)
    setTime({ now: atSec, duration: (p.runtimeMs ?? e.runtimeMs) / 1000, paused: true, waiting: play })
    if (play) void el.play().catch(() => setTime((was) => ({ ...was, paused: true, waiting: false })))
  }, [http, release, applySound, trimFor, tellInfo])

  /** Loads an entry: from the place asked, else a song from its start and anything spoken from where it was left. */
  const load = useCallback(async (e: QueueEntry, o: { play: boolean; atMs?: number }) => {
    const token = ++loading.current
    coming.current = e.entryId
    endFade()
    save(true)
    element()?.pause()
    dropStandby()
    release(active.current)
    setEntry(e); setFailed(null)
    setTime({ now: 0, duration: e.runtimeMs / 1000, paused: true, waiting: o.play })
    if (e.hasVideo) { if (o.play) toVideo(e); return }
    try {
      const p = await startPlayback(http, e.itemId, { ...await request(), ...(o.atMs === undefined ? {} : { positionMs: o.atMs }) })
      await put(e, p, p.positionMs / 1000, o.play, token)
    } catch (x) { if (token === loading.current) { setFailed(x); setTime((was) => ({ ...was, waiting: false })); tellTimeOver(x) } }
  }, [http, save, dropStandby, release, request, put, toVideo, endFade])

  const stop = useCallback(() => {
    loading.current++
    coming.current = ''
    endFade()
    save(true)
    element()?.pause()
    dropStandby()
    release(active.current)
    setEntry(null)
    setTime({ now: 0, duration: 0, paused: true, waiting: false })
  }, [save, dropStandby, release, endFade])

  /** Brings what plays in line with the queue after it changed by someone else's hand, or by a removal. */
  const settle = useCallback((play?: boolean) => {
    if (busy.current) return
    const want = currentEntry(store.now())
    const have = slots.current[active.current]?.entry.entryId ?? coming.current
    const m = element()
    if (!want) { if (have) stop(); return }
    const standby = slots.current[active.current ? 0 : 1]
    if (standby && standby.entry.entryId !== nextEntry(store.now())?.entryId) dropStandby()
    if (want.entryId === have) return
    void load(want, { play: play ?? (!!m && !m.paused) })
  }, [store, stop, load, dropStandby])

  const trouble = useCallback((e: unknown) => { toast(why(e), { tone: 'danger' }); tellTimeOver(e) }, [])

  const jump = useCallback(async (e: QueueEntry) => {
    busy.current++
    const loaded = load(e, { play: true, ...(isSong(e) ? { atMs: 0 } : {}) })
    try { await store.change(async (version) => store.take(await setQueueCurrent(http, { entryId: e.entryId }, { version }))) } catch (x) { trouble(x) } finally { busy.current-- }
    await loaded
  }, [http, store, load, trouble])

  const advance = useCallback(async (direction: QueueDirection, play: boolean) => {
    const from = slots.current[active.current]?.entry.entryId ?? store.now()?.current
    if (!from) return
    const token = ++loading.current
    busy.current++
    endFade()
    save(true)
    dropStandby()
    try {
      const got = await store.change(async (version) => advanceQueue(http, { direction, from, ...await request() }, { version }))
      store.take(got.queue)
      const to = currentEntry(got.queue)
      const p = got.playback
      if (token !== loading.current) { if (p?.id) void stopPlayback(http, p.id).catch(() => {}); return }
      if (got.ended) { element()?.pause(); return }
      if (!p || !to) { busy.current--; try { settle(play) } finally { busy.current++ } return }
      setEntry(to); setFailed(null)
      if (to.hasVideo || p.hasVideo) { if (p.id) void stopPlayback(http, p.id).catch(() => {}); release(active.current); toVideo(to); return }
      await put(to, p, isSong(to) ? 0 : p.positionMs / 1000, play, token)
    } catch (x) { trouble(x) } finally { busy.current-- }
  }, [http, store, save, dropStandby, request, settle, release, toVideo, put, trouble, endFade])

  const toggle = useCallback(() => {
    const m = element()
    if (!m) return
    endFade()
    wire()
    // A press is also when a phone's browser allows the second element to sound later.
    const other = elements()[active.current ? 0 : 1]
    if (other && !other.src) other.load()
    if (!slots.current[active.current]) { const e = currentEntry(store.now()); if (e) void load(e, { play: true }); return }
    if (m.paused) void m.play().catch(() => {}); else m.pause()
  }, [store, load, endFade, wire])
  const play = useCallback(() => { if (element()?.paused !== false) toggle() }, [toggle])
  const pause = useCallback(() => { endFade(); element()?.pause() }, [endFade])
  const seek = useCallback((to: number) => {
    const m = element()
    if (m && m.readyState > 0) m.currentTime = Math.max(0, Math.min(Number.isFinite(m.duration) ? m.duration : to, to))
  }, [])
  const seekBy = useCallback((by: number) => { const m = element(); if (m) seek(m.currentTime + by) }, [seek])
  // As players do: a step back a few seconds in goes to the start of what plays first.
  const previous = useCallback(() => { const m = element(); if (m && m.currentTime > 5) seek(0); else void advance('previous', true) }, [seek, advance])
  const next = useCallback(() => void advance('next', true), [advance])

  const setVolume = useCallback((v: number) => { const to = Math.max(0, Math.min(1, v)); setVolumeState(to); keepVolume(to); if (to > 0) { setMuted(false); keepMuted(false) } }, [])
  const toggleMute = useCallback(() => setMuted((m) => { keepMuted(!m); return !m }), [])
  useEffect(() => { level() }, [volume, muted, silenced, level])
  const setSpeed = useCallback((v: number) => {
    const e = slots.current[active.current]?.entry ?? currentEntry(store.now())
    if (!e || isSong(e)) return
    keepSpeed(e.kind, v); setPaced((n) => n + 1)
    const m = element()
    if (m) applySound(m, e)
  }, [store, applySound])
  useEffect(() => { getAppChoices(http).then((c) => setMaxSpeed(Math.max(1, c.maxSpeedPercent / 100)), () => {}) }, [http])
  useEffect(() => { const m = element(), e = slots.current[active.current]?.entry; if (m && e) applySound(m, e) }, [maxSpeed, applySound])
  const setSleep = useCallback((choice: string) => {
    const minutes = Number(choice)
    if (choice === 'chapter') {
      const at = (element()?.currentTime ?? 0) * 1000
      const here = slots.current[active.current]?.playback.chapters.find((c) => c.startMs <= at && at < c.endMs)
      setSleepState(here ? { kind: 'chapter', until: here.endMs / 1000 } : { kind: 'off' })
      return
    }
    setSleepState(choice === 'track' ? { kind: 'track' } : minutes > 0 ? { kind: 'time', minutes, until: Date.now() + minutes * 60_000 } : { kind: 'off' })
  }, [])
  useEffect(() => {
    if (sleep.kind !== 'time') return
    const id = window.setTimeout(() => { endFade(); element()?.pause(); setSleepState({ kind: 'off' }) }, Math.max(0, sleep.until - Date.now()))
    return () => window.clearTimeout(id)
  }, [sleep, endFade])

  const changeSettings = useCallback(async (change: { shuffle?: boolean; repeat?: RepeatMode }) => {
    try {
      await store.change(async (version) => store.take(await changeQueue(http, change, { version })))
      // What was made ready may not be what comes next any more.
      dropStandby()
    } catch (x) { trouble(x) }
  }, [http, store, dropStandby, trouble])

  const prepare = useCallback(async () => {
    const q = store.now(), here = slots.current[active.current]?.entry
    const to = nextEntry(q)
    const n = active.current ? 0 : 1
    const s = soundRef.current
    if (!s.gapless && !s.crossfade) return
    if (!q || !here || !to || to.hasVideo || to.entryId === here.entryId || slots.current[n] || preparing.current === to.entryId) return
    preparing.current = to.entryId
    try {
      const p = await startPlayback(http, to.itemId, { ...await request(), ...(isSong(to) ? { positionMs: 0 } : {}) })
      const el = elements()[n]
      const still = () => preparing.current === to.entryId && active.current !== n
      if (!el || !p.url || p.hasVideo || !still()) { if (p.id) void stopPlayback(http, p.id).catch(() => {}); return }
      const drop = await attach(el, p, p.positionMs / 1000)
      if (!still()) { drop(); if (p.id) void stopPlayback(http, p.id).catch(() => {}); return }
      slots.current[n] = { entry: to, playback: p, drop }
      trimFor(n)
      // Which album each is of, so that an album's songs aren't crossed into each other unasked.
      if (s.crossfade && !s.crossfadeAlbums) for (const id of [here.itemId, to.itemId]) if (!parents.current.has(id)) void getItem(http, id).then((i) => parents.current.set(id, i.parentId ?? ''), () => {})
    } catch { /* it is asked for again the ordinary way when it is its turn */ }
  }, [http, store, request, trimFor])

  /** The entry made ready, when it is the one that follows by itself. */
  const readied = useCallback(() => {
    const here = slots.current[active.current]?.entry
    const q = store.now()
    if (!here || !q || q.repeat === 'one' || sleepRef.current.kind === 'track') return undefined
    // A queue another device sent here is stepped by this browser as a remote's target (remote/device.ts).
    const sent = device?.queueOf(here.itemId)
    if (sent && sent.queueIndex + 1 < sent.queue.length) return undefined
    const to = nextEntry(q), ready = slots.current[active.current ? 0 : 1]
    return to && ready && ready.entry.entryId === to.entryId ? { here, to, ready } : undefined
  }, [store, device])

  const fadeFor = useCallback((here: QueueEntry, to: QueueEntry) => {
    const s = soundRef.current
    if (!s.crossfade || !isSong(here) || !isSong(to) || isAppleMobile()) return 0
    const album = parents.current.get(here.itemId)
    // Not known which albums they are of: not crossed, rather than crossing what is meant to run together.
    if (!s.crossfadeAlbums && (album === undefined || !parents.current.has(to.itemId) || (album && album === parents.current.get(to.itemId)))) return 0
    return s.crossfade
  }, [])

  /** The other element takes over, at once or across `seconds`. */
  const handOff = useCallback(async (to: QueueEntry, ready: Slot, seconds: number) => {
    const n = active.current, other = n ? 0 : 1
    const incoming = elements()[other]!
    active.current = other
    media.current = incoming
    preparing.current = ''
    loading.current++
    fade.current[other] = seconds > 0 ? 0 : 1
    level()
    applySound(incoming, to)
    setEntry(to); setFailed(null)
    setChapters(ready.playback.chapters)
    tellInfo(ready.playback)
    setTime({ now: 0, duration: (ready.playback.runtimeMs ?? to.runtimeMs) / 1000, paused: false, waiting: false })
    void incoming.play().catch(() => setTime((was) => ({ ...was, paused: true })))
    if (seconds > 0) {
      const began = performance.now()
      fading.current = {
        old: n,
        timer: window.setInterval(() => {
          const p = Math.min(1, (performance.now() - began) / (seconds * 1000))
          const l = fadeLevels(p)
          fade.current[other] = l.in; fade.current[n] = l.out
          level()
          if (p >= 1) endFade()
        }, 100),
      }
    } else release(n)
    busy.current++
    try { await store.change(async (version) => store.take(await setQueueCurrent(http, { entryId: to.entryId }, { version }))) } catch (x) { trouble(x) } finally { busy.current-- }
  }, [http, store, release, applySound, level, endFade, trouble, tellInfo])

  const ended = useCallback(async () => {
    const n = active.current, el = element(), here = slots.current[n]?.entry
    if (!el || !here) return
    save(true)
    if (sleepRef.current.kind === 'track' || sleepRef.current.kind === 'chapter') { setSleepState({ kind: 'off' }); return }
    const q = store.now()
    if (q?.repeat === 'one') { counted.current = ''; el.currentTime = 0; void el.play().catch(() => {}); return }
    const sent = device?.queueOf(here.itemId)
    if (sent && sent.queueIndex + 1 < sent.queue.length) return
    const next = readied()
    if (next) { await handOff(next.to, next.ready, 0); return }
    const to = nextEntry(q)
    if (!to) return
    if (to.hasVideo) {
      try { await store.change(async (version) => store.take(await setQueueCurrent(http, { entryId: to.entryId }, { version }))) } catch (x) { trouble(x); return }
      toVideo(to)
      return
    }
    await advance('next', true)
  }, [http, store, device, save, readied, handOff, advance, toVideo, trouble])

  /** What the elements say. Only the one playing is listened to. */
  const heard = useCallback((el: HTMLAudioElement, what: string) => {
    if (el !== element()) return
    const slot = slots.current[active.current]
    if (!slot) return
    const duration = Number.isFinite(el.duration) && el.duration > 0 ? el.duration : (slot.playback.runtimeMs ?? slot.entry.runtimeMs) / 1000
    setTime({ now: el.currentTime, duration, paused: el.paused, waiting: el.readyState < 3 && !el.paused })
    if (what === 'timeupdate') {
      save(false)
      const s = sleepRef.current
      if (s.kind === 'chapter' && el.currentTime >= s.until) { sleepRef.current = { kind: 'off' }; setSleepState({ kind: 'off' }); el.pause() }
      // A song is one play once five seconds of it have been heard.
      if (!el.paused && el.currentTime >= 5 && isSong(slot.entry) && counted.current !== slot.entry.entryId) {
        counted.current = slot.entry.entryId
        void recordView(http, slot.entry.itemId, { seconds: 5 }).catch(() => {})
      }
      const left = duration - el.currentTime
      if (!el.paused && duration > 0 && left < PRELOAD_S && sleepRef.current.kind !== 'track') void prepare()
      if (!el.paused && !fading.current && left > 0 && duration > soundRef.current.crossfade * 2) {
        const next = readied()
        const other = elements()[active.current ? 0 : 1]
        const seconds = next ? fadeFor(next.here, next.to) : 0
        if (next && seconds > 0 && left <= seconds && other && other.readyState >= 3) { save(true); void handOff(next.to, next.ready, seconds) }
      }
    } else if ((what === 'pause' && !el.ended) || what === 'play') save(true)
    else if (what === 'ended') void ended()
    else if (what === 'error' && el.error) {
      // An address ends when nothing has used it for a while: asked for once more, then said.
      const at = Math.round(el.currentTime * 1000)
      if (retried.current !== slot.entry.entryId) { retried.current = slot.entry.entryId; void load(slot.entry, { play: false, atMs: at }) }
      else setFailed(new Error(t('This browser couldn’t play it.')))
    } else if (what === 'playing') { retried.current = ''; wire() }
  }, [http, save, prepare, ended, load, readied, fadeFor, handOff, wire])

  /** A title someone asked to hear: the queue's entry for it, else a new queue from it. */
  const open = useCallback(async (want: Asked) => {
    const autoplay = pressed()
    busy.current++
    try {
      let q = store.now() ?? await store.reload()
      let target = currentEntry(q)?.itemId === want.item ? currentEntry(q) : q.items.find((x) => x.itemId === want.item)
      if (want.queue) {
        const sent = want.queue
        q = await store.change(async (version) => store.take(await startQueue(http, { items: sent.queue, start: sent.queueIndex }, { version })))
        target = currentEntry(q)
      } else if (!target) {
        const item = await getItem(http, want.item)
        let items = [item.id], start = 0
        // A song of an album plays the album from there.
        if (item.kind === 'track' && item.parentId) {
          const around = await songsOf(http, item.parentId).catch(() => [])
          const ids = around.sort((a, b) => (a.index ?? 0) - (b.index ?? 0)).map((x) => x.id)
          if (ids.includes(item.id)) { items = ids; start = ids.indexOf(item.id) }
        }
        q = await store.change(async (version) => store.take(await startQueue(http, { items, start }, { version })))
        target = currentEntry(q) ?? q.items[0]
      }
      if (!target) return
      if (q.current !== target.entryId) {
        const id = target.entryId
        q = await store.change(async (version) => store.take(await setQueueCurrent(http, { entryId: id }, { version })))
      }
      const here = slots.current[active.current]
      const atMs = want.atMs ?? (isSong(target) && want.item !== here?.entry.itemId ? 0 : undefined)
      if (here?.entry.entryId === target.entryId) { if (want.atMs !== undefined) seek(want.atMs / 1000); if (autoplay) void element()?.play().catch(() => {}) }
      else void load(target, { play: autoplay, ...(atMs === undefined ? {} : { atMs }) })
    } catch (x) { setFailed(x); trouble(x) } finally { busy.current-- }
  }, [http, store, seek, load, trouble])

  /** The queue the server has now, which someone just made: played from where it is at. */
  const openQueued = useCallback(async () => {
    const autoplay = pressed()
    busy.current++
    try {
      const target = currentEntry(await store.reload())
      if (!target) return
      // The change may have been heard already, and its first title be here, paused.
      if (slots.current[active.current]?.entry.entryId === target.entryId) { if (autoplay) void element()?.play().catch(() => {}) }
      else void load(target, { play: autoplay, ...(isSong(target) ? { atMs: 0 } : {}) })
    } catch (x) { setFailed(x); trouble(x) } finally { busy.current-- }
  }, [store, load, trouble])

  useEffect(() => {
    media.current = element()
    const go = () => { const want = takeRequest(); if (want === QUEUED) void openQueued(); else if (want) void open(want) }
    const off = onRequest(go)
    // Nothing asked: the queue as it was left, paused.
    if (waitingRequest()) go()
    else void store.reload().then(() => settle(false), (e) => setFailed(e))
    return off
  }, []) // eslint-disable-line react-hooks/exhaustive-deps

  useChanges(['queue'], () => void store.reload().then(() => settle(), () => {}))

  useEffect(() => {
    const els = elements()
    return () => {
      loading.current++
      const slot = slots.current[active.current], el = els[active.current]
      if (slot && el && el.readyState > 0) void saveProgress(http, slot.entry.itemId, progressOf(el.currentTime, el.duration)).catch(() => {})
      preparing.current = ''
      if (fading.current) { window.clearInterval(fading.current.timer); fading.current = null }
      release(0); release(1)
      // Closed only once the elements have really gone: a routed element can't be taken twice.
      window.setTimeout(() => { if (els[0] && !els[0].isConnected) { graph.current?.close(); graph.current = null } })
    }
  }, [http, release])

  // A tab closed or put away keeps the place it was at.
  useEffect(() => {
    const away = () => { if (document.hidden) save(true) }
    const leave = () => save(true)
    document.addEventListener('visibilitychange', away)
    window.addEventListener('pagehide', leave)
    return () => { document.removeEventListener('visibilitychange', away); window.removeEventListener('pagehide', leave) }
  }, [save])

  const retry = useCallback(() => { const e = currentEntry(store.now()); if (e) void load(e, { play: true }) }, [store, load])

  return useMemo(() => ({
    store, info, entry, time, failed, volume, muted, speed: entry ? paceOf(entry) : 1, maxSpeed, sleep, sound, setSound, graph, ensureGraph, chapters,
    first, second, media: media as RefObject<HTMLAudioElement | null>, heard,
    toggle, play, pause, seek, seekBy, previous, next, jump, settle, retry,
    setVolume, toggleMute, setSpeed, setSleep, changeSettings,
  }), [store, info, entry, time, failed, volume, muted, maxSpeed, paceOf, sleep, sound, setSound, ensureGraph, chapters, heard, toggle, play, pause, seek, seekBy, previous, next, jump, settle, retry, setVolume, toggleMute, setSpeed, setSleep, changeSettings])
}
