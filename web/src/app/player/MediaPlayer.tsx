// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The app's player for films, episodes, videos and music: asks the server how to play the title (startPlayback, with
// what this browser plays), plays the answer (the file as it is, or HLS through hls.js where the browser doesn't play
// HLS itself), keeps the person's place (saveProgress) and tells the server when it stops (stopPlayback). The host
// (PlayerHost) draws it full screen on its own page, or as a small bar in the corner elsewhere, as the same element.
// Loaded only when something plays: hls.js only when a stream needs it. It also plays a stream the server gives by
// address (a play action's url, a view's play({stream})): as it is, with no session, place or tracks. And it plays a
// module's video (ModulePlayer), live or recorded, with that play's session: its place told, its addresses renewed,
// previous and next, and for a live one the window it can be moved in, a Live mark and the way back to live.

import { lazy, Suspense, useCallback, useEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent, type ReactNode } from 'react'
import { t } from '../../i18n'
import { IconCheck, IconClose, IconExpand, IconFull, IconMute, IconVolume } from '../../icons'
import { getPlaybackWork, getItem, getLyrics, getModulePlayNow, getOutsideStream, listModuleActions, saveProgress, startPlayback, stopPlayback, type Item, type ModulePlayerControl, type Playback } from '../api/client.generated'
import { Failed, type Http } from '../api/http'
import type { ModuleSession } from '../listen/StreamPlayer'
import { NOW_MS, RETRY_MS } from '../listen/model'
import { atLiveEdge, listWindow, seekableWindow, type ListDetails, type LiveWindow } from './live'
import { useModuleRun } from '../settings/moduleRun'
import { useSession } from '../session'
import { tellTimeOver } from '../timeover'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { thisDevice } from './device'
import { clock, isHls, outsideTicket, playedElsewhere, playPath, screenLines, progressOf, SAVE_EVERY_MS, plainAudio, plainSubtitle, soundOnly, streamPlayback, titleLength, trackName } from './media'
import type { PlayerView } from './PlayerHost'
import { hlsSoon, loadHls, playsHls } from './ready'
import { namedTracks, useStreamTracks, type TrackSource } from './streamTracks'
import { toast } from '../../ui/Toast'
import { asked, deviceChoice, deviceStreaming, deviceSwitch, holds, choiceOf, qualityAsked, rungId, setDeviceChoice, setDeviceStreaming, streamingAsked, type DeviceStreaming, type Where } from './quality'
import type { PartyLink } from './party'
import { ladderOptions, streamingSoon, trackWords } from './streaming'
import { useFrame } from './useFrame'
import ChannelGraphics from './graphics/ChannelGraphics'
import { TimedBookmarks } from './TimedBookmarks'
import { isBackKey } from '../../ui/spatial'
import { listIsOpen } from '../../tv'
import { IconDevices, IconReturn } from '../../icons'
import { useRemote, useSteered } from '../remote/RemoteProvider'
import { inBook } from '../audio/book'
import { requestPlay } from '../music/request'
import { musicSpec, NOW_PLAYING } from '../music/spec'
import { usePlayerHostActions } from './PlayerHost'
import { mediaKind } from '../remote/rules'
import { stateOf, steer } from '../remote/steer'
import { seekTo } from '../remote/rules'
import { useViewPrefs, type Scope, type ViewPrefs } from '../../player/viewPrefs'
import { SUBTITLE_SIZES, SUBTITLE_STYLES } from './subtitles'
import { useScenesPause } from '../../player/useScenesPause'
import { StereoLayer } from '../../player/disc/Layers'
import { pictureRect, useViewKey, type Rect } from './stereo'
import { useMedia } from '../../ui/useMedia'
import { DOUBLE_TAP_MS, isFinger, pictureTap, sideOf, tapRun, type TapRun } from '../../player/gestures'
import { SkipMark, useSkipMark } from '../../player/SkipMark'
import { useTvMode } from '../../tvmode/mode'
import { keepMuted, keepVolume, mutedKept, volumeKept } from '../music/prefs'
import { barKey, stepSpeed, type BarKey } from './bar/keys'
import { TilePicker } from './bar/TilePicker'
import { useBuffered } from './bar/useBuffered'
import { SimpleChrome } from './bar/SimpleChrome'
import { InfoPanel } from './bar/PlayInfo'
import { VideoChrome, type ChromeHandle } from './bar/VideoChrome'
import { hasChapters } from './bar/Timeline'
import { VideoRemote } from './bar/VideoRemote'
import { creditsStart, SkipButton } from './bar/SkipButton'
import { AutoSkip } from './bar/SkipNote'
import { ContentFilterNote } from './features/ContentFilterNote'
import { UpNext, upNextAt } from './bar/UpNext'
import { MiniChrome } from './bar/MiniChrome'
import { methodWords, qualityChip, qualityRows, sizeName } from './bar/words'
import { pressed, StillWatching, useStillWatching } from './features/stillWatching'
import { useSleepTimer } from './features/sleepTimer'
import { useWhatSaid } from './features/whatSaid'
import { CableBox, type CableHandle } from './cable/CableBox'
import { canQuiet, useQuietHours, useQuietSound } from './quietSound'
import './player.css'

// Only for who opens the words.
const LyricsPanel = lazy(() => import('./LyricsPanel').then((m) => ({ default: m.LyricsPanel })))

type Hls = { levels?: unknown[]; currentLevel: number; loadSource: (url: string) => void; attachMedia: (m: HTMLMediaElement) => void; destroy: () => void; startLoad: (at?: number) => void; liveSyncPosition?: number | null; on: (event: string, f: (event: string, data: { details?: ListDetails | string; fatal?: boolean }) => void) => void }
// Whether this platform lets a page set the volume: iOS doesn't (the device's own buttons do), and reads back 1.
let volumeSettable: boolean | undefined
const canSetVolume = () => {
  if (volumeSettable === undefined) { try { const probe = document.createElement('video'); probe.volume = 0.5; volumeSettable = probe.volume === 0.5 } catch { volumeSettable = false } }
  return volumeSettable
}
const VOLUME_STEP = 0.05
type FullDoc = Document & { webkitFullscreenElement?: Element | null; webkitExitFullscreen?: () => void }
type FullEl = HTMLElement & { webkitRequestFullscreen?: () => void }
type FullVideo = HTMLVideoElement & { webkitEnterFullscreen?: () => void; webkitExitFullscreen?: () => void; webkitDisplayingFullscreen?: boolean }
type Chosen = { audioTrack?: number; subtitleTrack?: number; quality?: string }
// What `failed` holds once a title is given up on (it was tried converted as well, or the server says it can't be):
// it can't be played, or it is too slow to.
const UNPLAYABLE = new Error('unplayable')
const SLOW = new Error('slow')
// How long a start or a stall may go without a picture.
const NO_PICTURE_S = 15
// How often the server is asked whether its conversion keeps ahead.
const PACE_MS = 8000

// As the Rust client: back 10 seconds and on 30.
const BACK_S = 10
const FORWARD_S = 30
// How near the end of what a growing list holds a place still counts as outside it (the server is asked for it).
const EDGE_S = 3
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
export type Source = { item: string; atMs: number | undefined; version?: string } | { stream: string; title?: string; muted?: boolean }

export default function MediaPlayer({ http, source, view, party, module, onFlash }: { http: Http; source: Source; view: PlayerView; party?: PartyLink; module?: ModuleSession; onFlash?: (p: Playback) => void }) {
  const itemId = 'item' in source ? source.item : null
  const stream = 'stream' in source ? source : null
  const playing = itemId ?? stream!.stream
  const atMs = 'item' in source ? source.atMs : undefined
  // Which copy of a title with several: the one asked for, then the one the server chose, so that a change of track
  // or quality doesn't change the file under it.
  const wanted = 'item' in source ? source.version : undefined
  const copy = useRef(wanted)
  const video = useRef<HTMLVideoElement | null>(null)
  const quiet = useQuietSound(video)
  const hls = useRef<Hls | null>(null)
  // Whether what plays is all there: a file as it is, or an HLS list that has ended. A growing list is not, and then
  // the element's own length is not the title's (lengthOf).
  const complete = useRef(true)
  // Where the element's own clock starts in the title, in seconds. A growing list is made from the place asked for and
  // counts from 0 there (the server's hls spec, start_sec); a whole list and a file count from the title's start.
  const base = useRef(0)
  // A module's play: the latest of it for the handlers, whether it is live, and then where its window is.
  const session = useRef(module)
  session.current = module
  const live = module?.stream.live === true
  // A channel: the cable box draws the controls and takes the keys (cable/CableBox.tsx).
  const channel = module?.channel
  const cable = useRef<CableHandle | null>(null)
  const listed = useRef<ListDetails | null>(null)
  const [behind, setBehind] = useState(false)
  // A title that broke is asked for once more, converted: every later request for it asks the same. `broken` is the
  // answer already dealt with (hls.js and the element can both report it), `last` where and how to try again.
  const forced = useRef(false)
  // The smaller picture this title was stepped down to, where the server couldn't keep up.
  const stepped = useRef<{ item: string | undefined; quality?: string; told?: boolean }>({ item: undefined })
  const broken = useRef<Playback | null>(null)
  const last = useRef<{ at: number | undefined; chosen: Chosen }>({ at: undefined, chosen: {} })
  const lost = useRef<(cause?: Error) => void>(() => {})
  // Each request for the title, so one that timed out after a later one began says nothing.
  const turns = useRef(0)
  // For choosing another quality once given up: where this device is, and the sizes last offered.
  const where = useRef<Where | null>(null)
  const ladder = useRef<Playback['ladder']>(undefined)
  const [choosing, setChoosing] = useState(false)
  const tries = useRef(0)
  const retry = useRef(0)
  const [onNow, setOnNow] = useState<{ title?: string; subtitle?: string } | null>(null)
  const [item, setItem] = useState<Item | null>(null)
  // An episode's season and show: the player is headed by the show's name, as the episode's page shows it.
  const [above, setAbove] = useState<{ of: string; show?: Item; season?: Item } | null>(null)
  useEffect(() => {
    if (item?.kind !== 'episode' || !item.parentId) return
    let on = true
    void (async () => {
      const up: Item[] = []
      for (let at: string | undefined = item.parentId; at && up.length < 2; at = up[up.length - 1].parentId) up.push(await getItem(http, at))
      if (on) setAbove({ of: item.id, show: up.find((a) => a.kind === 'show'), season: up.find((a) => a.kind === 'season') })
    })().catch(() => {})
    return () => { on = false }
  }, [http, item])
  const [playback, setPlayback] = useState<Playback | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [time, setTime] = useState({ now: 0, duration: 0, paused: true, waiting: true })
  const [shownSub, setShownSub] = useState<number | null>(null)
  const streamed = useStreamTracks()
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
  // The next episode whose Up next card was cancelled.
  const [upNextGone, setUpNextGone] = useState<string | null>(null)
  // The bar of a computer (bar/VideoChrome.tsx): its menus, and the big picker for sound tracks and subtitles.
  const chrome = useRef<ChromeHandle | null>(null)
  const [picker, setPicker] = useState<'audio' | 'subtitle' | null>(null)
  // WittyRemote, the remote on screen (bar/VideoRemote.tsx): its button on the bar, or R.
  // Whether it is up is the view preference `remote` (player/viewPrefs.ts), the one the disc player keeps too.
  const remoteUp = view_.remote
  const setRemoteUp = (on: boolean | ((was: boolean) => boolean)) => changeView({ remote: typeof on === 'function' ? on(view_.remote) : on })
  // This device's own choice of picture size and data rate, for where it is now. Null for a stream, which plays as it is.
  const [quality, setQuality] = useState<{ where: Where; chosen: string } | null>(null)
  // The panel gives the focus back to what opened it when it closes, so a remote and a screen reader stay in place.
  const opener = useRef<HTMLElement | null>(null)
  const openSheet = (tab: Tab) => { opener.current = document.activeElement as HTMLElement | null; setSheet(tab) }
  // On a computer the same choices sit in the bar's panel, which dims nothing: closed by a key, the focus goes back
  // to the button that led there ("…", or Quality for its Advanced).
  const closePanel = (refocus: boolean) => {
    const from = sheet === 'quality' ? 'quality' : 'more'
    setSheet(null)
    if (refocus) requestAnimationFrame(() => (root.current?.querySelector<HTMLElement>(`.pb [data-menu="${from}"]`) ?? root.current?.querySelector<HTMLElement>('.pb [data-menu="more"]') ?? root.current)?.focus({ preventScroll: true }))
  }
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
  // A kid's player keeps to sound and language, subtitles and chapters.
  const kid = role === 'kids'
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

  // A module's stream that broke is asked for again, at its newest address, from where it was (a live one: at live).
  const again = () => {
    // A change of channel has let this one go: what it says now is nothing.
    if (session.current?.channel?.tuning) return
    const wait = RETRY_MS[tries.current]
    const m = video.current
    if (wait === undefined || !m) { setFailed(new Error(t('This couldn’t be played. Open it again from its page.'))); return }
    tries.current++
    const at = session.current?.stream.live === true || m.readyState === 0 ? undefined : Math.round(placeOf(m) * 1000)
    hls.current?.destroy(); hls.current = null
    window.clearTimeout(retry.current)
    retry.current = window.setTimeout(() => void start(at), wait)
  }
  // The window of a live stream now. The element's clock is moved so that the window's start is 0 to the controls.
  const liveWindow = (m: HTMLMediaElement): LiveWindow | null => {
    const w = hls.current ? listed.current && listWindow(listed.current, hls.current.liveSyncPosition) : seekableWindow(m.seekable)
    if (w) base.current = -w.start
    return w
  }

  // Takes the stream off the element.
  const unload = () => {
    hls.current?.destroy()
    hls.current = null
    const m = video.current
    if (m) { m.removeAttribute('src'); m.load() }
  }
  const giveUp = (cause: Error) => {
    const was = current.current
    current.current = null
    if (was?.id) void stopPlayback(http, was.id).catch(() => {})
    window.clearTimeout(retry.current)
    unload()
    setPlayback(null)
    setTime((was) => ({ ...was, paused: true, waiting: false }))
    setFailed(cause)
  }

  // Asks the server for the title at a place, with the tracks chosen, and plays the answer.
  const start = useCallback(async (positionMs: number | undefined, chosen: Chosen = {}, retrying = false) => {
    setFailed(null)
    window.clearTimeout(retry.current)
    const was = current.current
    const turn = ++turns.current
    const stop = new AbortController()
    let limit: number | undefined
    try {
      // Where the choices can't be read, or not soon, it plays as if there were none.
      const mine = itemId ? await streamingSoon(http) : null
      // A step down for a server that couldn't keep up holds for this start only: the saved choice stays.
      const down = chosen.quality ?? (stepped.current.item === itemId ? stepped.current.quality : undefined)
      const own = down ?? (mine ? deviceChoice(mine.away ? 'away' : 'home') : 'auto')
      if (mine) where.current = mine.away ? 'away' : 'home'
      // A request that never answers is a start with no picture too.
      if (itemId) limit = window.setTimeout(() => stop.abort(), NO_PICTURE_S * 1000)
      const p = itemId ? await startPlayback(http, itemId, { ...asked(thisDevice(), mine ? holds(mine, own) : undefined), ...qualityAsked(own), ...streamingAsked(), ...(forced.current ? { forceTranscode: true } : {}), ...(positionMs === undefined ? {} : { positionMs }), ...(copy.current ? { version: copy.current } : {}), screenHeight: screenLines(), ...chosen }, { signal: stop.signal }) : session.current ? modulePlayback(session.current, positionMs) : streamPlayback(stream!.stream, await sentType(http, stream!.stream))
      window.clearTimeout(limit)
      ladder.current = p.ladder ?? ladder.current
      const page = playedElsewhere(p)
      if (page !== undefined && joined.current) { setFailed(new Error(t('A watch party can’t play this kind of title.'))); return }
      if (page !== undefined) {
        // Nothing was started, so there is nothing to stop and no place to keep.
        if (page && !gone.current) view.handOver(page)
        else if (!page) setFailed(new Error(t('This app can’t play this disc yet.')))
        return
      }
      // A Flash movie has a player of its own, which takes this playback over (mediaSpec.tsx).
      if (onFlash && p.mimeType === 'application/x-shockwave-flash') {
        if (!gone.current) onFlash(p)
        else if (p.id) void stopPlayback(http, p.id).catch(() => {})
        return
      }
      if (itemId && !p.hasVideo && !gone.current && !joined.current && toMusic(positionMs)) {
        if (p.id) void stopPlayback(http, p.id).catch(() => {})
        return
      }
      if (was?.id) void stopPlayback(http, was.id).catch(() => {})
      current.current = p
      copy.current = p.version ?? copy.current
      setPlayback(p)
      setShownSub(p.subtitleTrack ?? plainSubtitle(p.subtitleTracks) ?? null)
      const v = video.current
      if (!v) return
      hls.current?.destroy()
      hls.current = null
      listed.current = null
      v.removeAttribute('src')
      if (stream) v.muted = stream.muted === true || mutedKept()
      // hls.js unless the browser's own HLS is a whole player (ownHlsWhole): the other kind breaks at a change of speed.
      // A module's stream held at its best quality needs hls.js too, where it works: the browser's own picks for itself.
      const native = isHls(p) && playsHls(v)
      const Lib = isHls(p) && (!native || (!!session.current && !deviceSwitch('autoQuality'))) ? (await loadHls()).default : null
      streamed.follow(null)
      if (Lib && (!native || Lib.isSupported())) {
        // The first piece asked for is the one at the place to start. Left to itself, hls.js asks for the title's first
        // piece and only then moves, and a server that converts makes that one for nothing before it starts over here. A
        // remux grows from the place and counts from 0 there.
        const from = itemId && p.method !== 'remux' && p.positionMs > 0 ? p.positionMs / 1000 : -1
        const h = new Lib({ startPosition: from }) as unknown as Hls
        const channel = session.current?.stream.live === true
        const address = channel ? namedTracks(p.url) : p.url
        if (session.current) streamed.follow(h as unknown as TrackSource)
        // Levels come lowest first.
        if (!deviceSwitch('autoQuality')) h.on('hlsManifestParsed', () => { const n = h.levels?.length ?? 0; if (n > 1) h.currentLevel = n - 1 })
        let first = true
        complete.current = false; base.current = 0
        h.on('hlsLevelLoaded', (_e, data) => {
          const details = data.details as ListDetails | undefined
          const growing = details?.live !== false
          complete.current = !growing
          listed.current = details ?? null
          if (!first) return
          first = false
          // A module's list counts from its own start; a live one begins at the live point by itself.
          if (session.current) { if (p.positionMs > 0 && session.current.stream.live !== true) v.currentTime = p.positionMs / 1000 }
          else if (growing) { base.current = p.positionMs / 1000; if (from > 0) h.startLoad(0) }
          else if (p.positionMs > 0) v.currentTime = p.positionMs / 1000
        })
        h.on('hlsError', (_e, data) => {
          if (hls.current !== h) return
          // A codec the browser can't take is not always marked fatal, and nothing is drawn after it.
          if (session.current) { if (data.fatal) again() }
          else if (itemId && data.details === 'bufferAddCodecError') lost.current()
          // The server is still making the first piece from here: wait and ask again, which is no failure.
          else if (itemId && data.fatal) void getPlaybackWork(http, p.id).then(({ pace }) => {
            if (hls.current !== h) return
            if (pace.preparing) retry.current = window.setTimeout(() => h.startLoad(v.buffered.length ? -1 : from), 2000)
            else lost.current()
          }, () => { if (hls.current === h) lost.current() })
        })
        h.loadSource(address)
        h.attachMedia(v)
        hls.current = h
      } else {
        complete.current = !isHls(p); base.current = 0
        v.src = p.url
        const at = () => {
          v.removeEventListener('loadedmetadata', at)
          if (current.current !== p) return
          // The browser's own HLS says Infinity for a list that grows: that one already starts at the place.
          if (session.current?.stream.live === true) return
          if (isHls(p) && !Number.isFinite(v.duration) && !session.current) base.current = p.positionMs / 1000
          else v.currentTime = p.positionMs / 1000
        }
        v.addEventListener('loadedmetadata', at)
      }
      // In a party the room says whether it plays.
      // A module's starts only where a press led here (not after the page was loaded again).
      if (!joined.current && session.current?.pressed !== false) void v.play().catch(() => { /* the browser wants a press first: the play button is there */ })
      if (mine) setQuality({ where: mine.away ? 'away' : 'home', chosen: down ?? deviceChoice(mine.away ? 'away' : 'home') })
    } catch (e) {
      window.clearTimeout(limit)
      const late = stop.signal.aborted
      if (late && (turn !== turns.current || gone.current)) return
      if (itemId && !gone.current && (late || retrying || (e instanceof Failed && e.status === 422 && e.code === 'unplayable'))) {
        last.current = { at: positionMs, chosen }
        if (late && !forced.current) { forced.current = true; await start(positionMs, chosen, true) }
        else giveUp(late ? SLOW : UNPLAYABLE)
      } else setFailed(e)
      tellTimeOver(e)
    }
  }, [http, playing]) // eslint-disable-line react-hooks/exhaustive-deps

  // The length of this title in seconds, for everything that counts with it (media.ts, titleLength). A browser's own
  // HLS gives a finite length only for a list that has ended.
  const whole = (m: HTMLMediaElement) => complete.current || (!hls.current && Number.isFinite(m.duration))
  // A live stream's is its window: nothing can be moved past the live point.
  const lengthOf = (m: HTMLMediaElement) => {
    if (live) { const w = liveWindow(m); return w ? w.edge - w.start : 0 }
    return titleLength(m.duration + base.current, current.current?.runtimeMs, whole(m))
  }
  // Where it is in the title, in seconds: the place everything shows, keeps and sends.
  const placeOf = (m: HTMLMediaElement) => m.currentTime + base.current

  // Another channel under the same player: nothing of the last one's is kept.
  useEffect(() => { setOnNow(null); setBehind(false); tries.current = 0; setTime((was) => ({ ...was, waiting: true })) }, [playing])
  // A channel that couldn't be tuned shows no picture of the last one.
  useEffect(() => { if (channel?.failed) { window.clearTimeout(retry.current); unload() } }, [channel?.failed]) // eslint-disable-line react-hooks/exhaustive-deps
  // The title and the first answer; when it goes, the server is told it stopped and where it got to.
  useEffect(() => {
    let on = true
    gone.current = false
    forced.current = false
    broken.current = null
    copy.current = wanted
    // Held here: the ref is already empty when the player is taken down, and the place would be lost.
    const v = video.current
    if (itemId) getItem(http, itemId).then((i) => { if (on) { setItem(i); hlsSoon(i.kind) } }, () => {})
    void start(atMs)
    return () => {
      on = false
      gone.current = true
      window.clearTimeout(retry.current)
      // Nothing loaded yet: the element is at 0 whatever the place, and the place kept would be lost.
      if (v && v.readyState > 0 && itemId && current.current) void saveProgress(http, current.current.version ?? itemId, progressOf(placeOf(v), lengthOf(v))).catch(() => {})
      if (current.current?.id) void stopPlayback(http, current.current.id).catch(() => {})
      current.current = null
      hls.current?.destroy()
      hls.current = null
    }
  }, [http, playing, wanted]) // eslint-disable-line react-hooks/exhaustive-deps

  // Where it is, for the controls, and the person's place kept every so often, on pause and at the end.
  useEffect(() => {
    const v = video.current
    if (!v) return
    const keep = (force: boolean) => {
      if (!itemId || !current.current || v.readyState === 0 || (!force && Date.now() - lastSave.current < SAVE_EVERY_MS)) return
      lastSave.current = Date.now()
      // Paused or not goes with it, for what follows along in the house (the lights).
      void saveProgress(http, current.current.version ?? itemId, { ...progressOf(placeOf(v), lengthOf(v)), paused: v.paused }).catch(() => {})
    }
    // While another place is being fetched the element is empty: the place asked for stays on show.
    const upd = () => {
      const w = live ? liveWindow(v) : null
      if (w) setBehind(v.readyState > 0 && !atLiveEdge(w, v.currentTime, v.paused))
      const duration = lengthOf(v)
      setTime((was) => ({ now: v.readyState > 0 ? (live ? Math.max(0, Math.min(duration, placeOf(v))) : placeOf(v)) : was.now, duration: duration || was.duration, paused: v.paused, waiting: v.readyState < 3 && !v.paused }))
    }
    // A module's play is told where it is as it goes, for when it is closed between two reports.
    const tick = () => { upd(); keep(false); if (v.readyState > 0 && !v.ended) session.current?.at(placeOf(v)) }
    const paused = () => { upd(); keep(true) }
    // The browser couldn't play what it was given: said, with a try again that asks the server afresh.
    const broke = () => {
      // hls.js says its own errors.
      if (!v.error || !current.current) return
      if (session.current) { if (!hls.current) again() }
      else if (itemId) lost.current()
      else setFailed(new Error(t('This browser couldn’t play it.')))
    }
    const events: [string, () => void][] = [['error', broke], ['timeupdate', tick], ['pause', paused], ['ended', paused], ['play', paused], ['playing', upd], ['waiting', upd], ['durationchange', upd], ['seeked', upd]]
    events.forEach(([e, f]) => v.addEventListener(e, f))
    return () => events.forEach(([e, f]) => v.removeEventListener(e, f))
  }, [http, playing]) // eslint-disable-line react-hooks/exhaustive-deps

  // A conversion the server can't keep ahead of the player: a smaller picture where the quality is left to the player,
  // said; where someone chose one, only said. Twice running, so one slow moment changes nothing.
  const startNow = useRef(start)
  startNow.current = start
  useEffect(() => {
    if (!itemId) return
    if (stepped.current.item !== itemId) stepped.current = { item: itemId }
    let slow = 0
    const id = window.setInterval(() => {
      const p = current.current, m = video.current
      if (!p || !m || session.current || p.method === 'direct' || !p.hasVideo || m.paused || m.ended) { slow = 0; return }
      void getPlaybackWork(http, p.id).then(({ pace }) => {
        if (p !== current.current || pace.preparing || pace.speedPercent === 0 || pace.keepingUp || !pace.fastest) { slow = 0; return }
        if (++slow < 2) return
        slow = 0
        const own = where.current ? deviceChoice(where.current) : 'auto'
        const height = (stepped.current.quality ? choiceOf(stepped.current.quality).maxHeight : undefined) ?? p.source?.height ?? Infinity
        const lower = own === 'auto' ? [...(p.ladder ?? [])].filter((r) => r.height <= height * 0.75).sort((a, b) => b.height - a.height)[0] : undefined
        if (lower) {
          stepped.current.quality = rungId(lower)
          toast(t('Your server couldn’t keep up, so the picture is now {quality}.', { quality: sizeName(lower.height) }))
          void startNow.current(Math.round((m.currentTime + base.current) * 1000), { audioTrack: p.audioTrack, subtitleTrack: p.subtitleTrack, quality: stepped.current.quality })
        } else if (!stepped.current.told) {
          stepped.current.told = true
          toast(t('Your server can’t keep up with this picture. A lower quality may play smoothly.'))
        }
      }, () => { /* asked again shortly */ })
    }, PACE_MS)
    return () => window.clearInterval(id)
  }, [http, itemId])

  // A title with a picture that shows none for too long, at its start or in a stall, though it isn't paused.
  useEffect(() => {
    const m = video.current
    if (!m || !itemId) return
    let seen: Playback | null = null, at = 0, still = 0
    const id = window.setInterval(() => {
      const p = current.current
      const moved = m.videoWidth > 0 && m.currentTime !== at
      at = m.currentTime
      if (!p || p !== seen || session.current || !p.hasVideo || moved || m.paused || m.ended || document.visibilityState !== 'visible') { seen = p; still = 0; return }
      if (++still >= NO_PICTURE_S) { still = 0; lost.current(SLOW) }
    }, 1000)
    return () => window.clearInterval(id)
  }, [playing]) // eslint-disable-line react-hooks/exhaustive-deps

  // How far a module's play is: every 10 seconds, when it is paused or goes on, and at its end, which goes on to the
  // next. A live one has no place to keep.
  useEffect(() => {
    const m = video.current
    if (!m || !module) return
    const tell = (watched?: boolean) => session.current?.report(live || m.readyState === 0 ? 0 : placeOf(m), m.paused, watched)
    const moved = () => tell()
    const playingNow = () => { tries.current = 0; tell() }
    const ended = () => { if (!live) { tell(true); session.current?.next?.() } else again() }
    const id = window.setInterval(moved, 10_000)
    m.addEventListener('playing', playingNow); m.addEventListener('pause', moved); m.addEventListener('ended', ended)
    return () => { window.clearInterval(id); m.removeEventListener('playing', playingNow); m.removeEventListener('pause', moved); m.removeEventListener('ended', ended) }
  }, [module?.stream.session]) // eslint-disable-line react-hooks/exhaustive-deps
  // What is on now, where the module says: only what changed comes, and nothing at all when nothing did.
  const nowSession = module?.stream.nowPlaying ? module.stream.session : ''
  useEffect(() => {
    if (!nowSession) return
    let on = true
    const ask = () => {
      if (document.hidden) return
      getModulePlayNow(http, nowSession).then((r) => (r.status === 204 ? null : r.json())).then((n: { title?: string; subtitle?: string } | null) => { if (on && n) setOnNow((was) => ({ ...was, ...n })) }, () => {})
    }
    ask()
    const id = window.setInterval(ask, NOW_MS)
    document.addEventListener('visibilitychange', ask)
    return () => { on = false; window.clearInterval(id); document.removeEventListener('visibilitychange', ask) }
  }, [http, nowSession])

  // With background play off, a video pauses while its tab or app is out of sight and goes on when it is back (a live one
  // at live). Not in a party, which goes on for the others, nor while it is in a picture-in-picture window.
  useEffect(() => {
    let paused = false
    const seen = () => {
      const m = video.current
      if (!m) return
      if (document.hidden) {
        if (deviceSwitch('backgroundPlay') || joined.current || m.paused || !current.current?.hasVideo || document.pictureInPictureElement) return
        paused = true
        m.pause()
      } else if (paused) {
        paused = false
        const w = session.current?.stream.live === true ? liveWindow(m) : null
        if (w) m.currentTime = w.edge
        void m.play().catch(() => { /* the play button is there */ })
      }
    }
    document.addEventListener('visibilitychange', seen)
    return () => document.removeEventListener('visibilitychange', seen)
  }, [playing]) // eslint-disable-line react-hooks/exhaustive-deps

  // Subtitles the browser draws (a sidecar WebVTT): shown or hidden here, with no new request.
  useEffect(() => {
    const v = video.current
    // A module's stream brings its own, chosen through hls.js.
    if (!v || module) return
    for (let i = 0; i < v.textTracks.length; i++) {
      const tt = v.textTracks[i]
      tt.mode = String(shownSub) === tt.id ? 'showing' : 'disabled'
    }
  }, [shownSub, playback])

  const v = () => video.current
  // The place a party's room sent this device to, while the server is still being asked for the title from there.
  const sentTo = useRef<number | null>(null)
  // Kept with the room while this playback plays.
  useEffect(() => {
    const m = video.current
    if (m && playback && joined.current) return joined.current.follow(m, playback, { place: () => sentTo.current ?? placeOf(m), length: () => lengthOf(m), seek: seekHere })
  }, [playback])
  // A press that lets this browser sound, in a party: started within the press, and held again if the room is.
  const join = () => { joined.current?.join(); void video.current?.play().then(() => { if (joined.current?.paused) video.current?.pause() }, () => {}) }
  // The scenes panel's pause. Never in a party: it would stop the film for everyone.
  const scenes = useScenesPause(video, view_.scenesPause, () => !joined.current)
  // Play and pause: here, or for everyone in a party.
  const setPlaying = (on: boolean) => {
    scenes.forget()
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
    const at = Math.max(0, Math.min(lengthOf(m) || (live ? 0 : Infinity), to))
    if (joined.current) { joined.current.send({ type: 'seek', positionSec: at }); return }
    seekHere(at)
  }
  // This device alone to a place of the title: what a party's room asks of it, and what a seek here comes to.
  const seekHere = (at: number) => {
    const m = v()
    if (!m) return
    if (loadedAt(at)) { m.currentTime = at - base.current; return }
    // Beyond what the server has made so far: it is asked for the title from there, as for another track or quality.
    setTime((was) => ({ ...was, now: at, waiting: true }))
    // Until the answer comes the old stream still plays: the room is told the place asked for, so it asks only once.
    sentTo.current = at
    void start(Math.round(at * 1000), { audioTrack: playback?.audioTrack, subtitleTrack: playback?.subtitleTrack }).finally(() => { sentTo.current = null })
  }
  // Whether the element itself can go to a place: always for a whole file or a list that has ended; on a growing list
  // only within what is listed so far.
  const loadedAt = (at: number) => {
    const m = v()
    if (!m || !itemId || !current.current || !isHls(current.current)) return true
    const local = at - base.current
    if (whole(m)) return local >= 0
    // A growing list: only where the element says it can go (a browser's own HLS names nowhere for one, and stays
    // where it is when told to move), and not the last seconds made, where it would be held at the edge. Anywhere
    // else the server is asked for the title from that place.
    for (let i = 0; i < m.seekable.length; i++) if (local >= m.seekable.start(i) && local <= m.seekable.end(i) - EDGE_S) return true
    return false
  }
  const seekBy = (s: number) => { const m = v(); if (m) seekPlace(placeOf(m) + s) }
  const release = () => { if (scrub !== null) { seekPlace(scrub); setScrub(null) } }
  // Seconds the picture is behind the live point, for what is drawn over it by the clock.
  const lag = useRef<() => number>(() => 0)
  lag.current = () => { const m = video.current; const w = m && liveWindow(m); return w ? Math.max(0, w.edge - m.currentTime) : 0 }
  const behindLive = useCallback(() => lag.current(), [])
  const backToLive = () => {
    const m = v()
    const w = m && liveWindow(m)
    if (!m || !w) return
    m.currentTime = w.edge
    void m.play().catch(() => {})
    setBehind(false)
    root.current?.focus({ preventScroll: true })
  }

  // Sound: the volume and mute this device keeps for the music player too. TV mode and a platform that sets no volume
  // from a page (iOS) leave it to the device.
  const tv = useTvMode()
  const [volume, setVolume] = useState(volumeKept)
  const [muted, setMuted] = useState(() => mutedKept() || stream?.muted === true)
  const showVolume = !tv && canSetVolume()
  useEffect(() => {
    const m = video.current
    if (!m) return
    if (canSetVolume()) m.volume = volumeKept()
    m.muted = mutedKept() || stream?.muted === true
    // Another device steering this one changes the element itself: the bar follows.
    const on = () => { setVolume(m.volume); setMuted(m.muted) }
    m.addEventListener('volumechange', on)
    return () => m.removeEventListener('volumechange', on)
  }, [playing]) // eslint-disable-line react-hooks/exhaustive-deps
  const changeVolume = (to: number) => {
    const m = v()
    if (!m || !canSetVolume()) return
    const level = Math.max(0, Math.min(1, Math.round(to * 100) / 100))
    m.volume = level
    keepVolume(level)
    // Turning it up says the sound is wanted.
    if (level > 0 && m.muted) { m.muted = false; keepMuted(false) }
  }
  const toggleMute = () => { const m = v(); if (!m) return; m.muted = !m.muted; keepMuted(m.muted) }

  // Full screen is the player's own element, so the controls and the subtitles stay; where an element can't be (an
  // iPhone), the video's own.
  const [full, setFull] = useState(false)
  const isFull = () => { const d = document as FullDoc; return (d.fullscreenElement ?? d.webkitFullscreenElement ?? null) === root.current && !!root.current || !!(video.current as FullVideo | null)?.webkitDisplayingFullscreen }
  const leaveFull = () => {
    const d = document as FullDoc
    if (d.fullscreenElement) void d.exitFullscreen().catch(() => {})
    else if (d.webkitFullscreenElement) d.webkitExitFullscreen?.()
    else (video.current as FullVideo | null)?.webkitExitFullscreen?.()
  }
  const toggleFull = () => {
    if (isFull()) { leaveFull(); return }
    const el = root.current as FullEl | null
    if (el?.requestFullscreen) void el.requestFullscreen().catch(() => {})
    else if (el?.webkitRequestFullscreen) el.webkitRequestFullscreen()
    else (video.current as FullVideo | null)?.webkitEnterFullscreen?.()
  }
  useEffect(() => {
    const m = video.current
    const on = () => setFull(isFull())
    const events = ['fullscreenchange', 'webkitfullscreenchange']
    events.forEach((e) => document.addEventListener(e, on))
    m?.addEventListener('webkitbeginfullscreen', on); m?.addEventListener('webkitendfullscreen', on)
    return () => { events.forEach((e) => document.removeEventListener(e, on)); m?.removeEventListener('webkitbeginfullscreen', on); m?.removeEventListener('webkitendfullscreen', on) }
  }, []) // eslint-disable-line react-hooks/exhaustive-deps
  // In the corner it is not the whole screen's.
  useEffect(() => { if (view.docked && isFull()) leaveFull() }, [view.docked]) // eslint-disable-line react-hooks/exhaustive-deps
  const fullSupported = typeof document !== 'undefined' && (!!document.documentElement.requestFullscreen || !!(document.documentElement as FullEl).webkitRequestFullscreen || typeof (HTMLVideoElement.prototype as FullVideo).webkitEnterFullscreen === 'function')
  // A mouse's double click on the picture; a finger's double tap skips and never goes full screen.
  const lastPointer = useRef('mouse')
  const here = () => { const m = v(); return m && m.readyState > 0 ? Math.round(placeOf(m) * 1000) : Math.round(time.now * 1000) }
  const chooseAudio = (index: number) => { if (module) streamed.chooseAudio(index); else void start(here(), { audioTrack: index, subtitleTrack: playback?.subtitleTrack }) }
  const chooseSubtitle = (index: number | null) => {
    if (module) { streamed.chooseSubtitle(index); return }
    said.forget()
    const track = playback?.subtitleTracks.find((s) => s.index === index)
    const burned = playback?.subtitleTrack !== undefined
    // Drawn by the browser: only shown. Burned into the picture: asked for again with it, or without it to take it away.
    if (index === null || track?.url) { setShownSub(index); if (burned) void start(here(), { audioTrack: playback?.audioTrack }); return }
    setShownSub(null)
    void start(here(), { audioTrack: playback?.audioTrack, subtitleTrack: index })
  }
  const chooseQuality = (entry: string) => { if (!quality) return; stepped.current.quality = undefined; setDeviceChoice(quality.where, entry); setQuality({ ...quality, chosen: entry }); void start(here(), { audioTrack: playback?.audioTrack, subtitleTrack: playback?.subtitleTrack }) }
  const chooseStreaming = (x: DeviceStreaming) => { setDeviceStreaming(x); setStreaming(x); void start(here(), { audioTrack: playback?.audioTrack, subtitleTrack: playback?.subtitleTrack }) }
  // An ordinary title's stream broke: once more from the same place with the same tracks, converted; then no more.
  lost.current = (cause = UNPLAYABLE) => {
    const p = current.current, m = video.current
    if (!p || !m || gone.current || broken.current === p) return
    broken.current = p
    const at = m.readyState > 0 && m.currentTime > 0 ? Math.round(placeOf(m) * 1000) : p.positionMs
    last.current = { at, chosen: { audioTrack: p.audioTrack, subtitleTrack: p.subtitleTrack } }
    if (forced.current) { giveUp(cause); return }
    forced.current = true
    unload()
    setTime((was) => ({ ...was, now: at / 1000, waiting: true }))
    // Subtitles the browser draws are this device's choice, not in the request: put back over the new answer's.
    const sub = shownSub
    void start(at, last.current.chosen, true).then(() => { if (p.subtitleTrack === undefined && current.current && current.current !== p) setShownSub(sub) })
  }
  const tryAfresh = () => {
    forced.current = false
    broken.current = null
    setTime((was) => ({ ...was, waiting: true }))
    root.current?.focus({ preventScroll: true })
    void start(last.current.at, last.current.chosen)
  }
  const chooseAfresh = (entry: string) => {
    if (!where.current) return
    setDeviceChoice(where.current, entry)
    setQuality({ where: where.current, chosen: entry })
    tryAfresh()
  }
  const chooseSpeed = (x: number) => { if (joined.current) { joined.current.send({ type: 'rate', rate: x }); return } const m = v(); if (m) { m.defaultPlaybackRate = x; m.playbackRate = x } setSpeed(x) }

  // The controls show on a press or a key and go after a while of playing, as the Rust client's do.
  const wake = () => {
    setShown(true)
    if (hide.current) clearTimeout(hide.current)
    const after = view_.hideAfter
    // Never from under a keyboard or a screen reader that is on one of them.
    const inUse = () => !!document.activeElement?.matches('.pb :focus-visible')
    const go = () => { if (inUse()) hide.current = setTimeout(go, after * 1000); else if (!v()?.paused && !chrome.current?.menuOpen()) setShown(false) }
    if (after > 0) hide.current = setTimeout(go, after * 1000)
  }
  useEffect(() => () => { if (hide.current) clearTimeout(hide.current) }, [])
  // Playing on its own, the controls go too: nobody has to touch a channel for its picture to be clear.
  useEffect(() => { if (time.paused) setShown(true); else wake() }, [time.paused]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { if (party?.needsPress) setShown(true) }, [party?.needsPress])

  // Keys, as on a remote: on the picture, OK shows the controls and the arrows seek; on the controls, the arrows move
  // between them (tv.ts); Back or Escape goes back to the page with it playing in the corner.
  const root = useRef<HTMLDivElement | null>(null)
  useEffect(() => { if (!view.docked) root.current?.focus({ preventScroll: true }) }, [view.docked])
  // The corner is above the frame's bar at the bottom (a phone's tabs). The frame says its height on an element the
  // player isn't inside, so it is read from there, at every drawing: the clock draws often enough.
  useEffect(() => {
    const room = view.docked ? document.querySelector<HTMLElement>('.app-framed')?.style.getPropertyValue('--frame-bottom') : ''
    if (room) root.current?.style.setProperty('--tabbar-space', room); else root.current?.style.removeProperty('--tabbar-space')
  })
  // A remote's or a keyboard's media keys work wherever the focus is, docked too.
  const mediaKey = useRef<(key: string) => boolean>(() => false)
  mediaKey.current = (key) => {
    const media = MEDIA_KEYS[key]
    if (!media) return false
    if (media === 'toggle') toggle(); else if (media === 'play') setPlaying(true); else if (media === 'pause') setPlaying(false); else seekBy(media === 'back' ? -BACK_S : FORWARD_S)
    return true
  }
  // In the corner the page has the focus, not the player: R still shows or hides WittyRemote, as its button says.
  const cornerKey = useRef<(e: globalThis.KeyboardEvent) => boolean>(() => false)
  cornerKey.current = (e) => {
    if (!view.docked || tv || sound || (e.key !== 'r' && e.key !== 'R') || e.ctrlKey || e.metaKey || e.altKey || e.repeat) return false
    if (e.target instanceof Element && (typing(e.target) || e.target.closest('.modal-backdrop, [role="dialog"]:not(.dp-remote), [role="menu"], [role="listbox"]'))) return false
    setRemoteUp((on) => !on)
    return true
  }
  useEffect(() => {
    const on = (e: globalThis.KeyboardEvent) => { if (!e.defaultPrevented && (mediaKey.current(e.key) || cornerKey.current(e))) e.preventDefault() }
    window.addEventListener('keydown', on)
    return () => window.removeEventListener('keydown', on)
  }, [])
  const keys = (e: KeyboardEvent) => {
    if (view.docked || sheet || picker || e.defaultPrevented) return
    // The party's panel has its own keys: typing there steers nothing. Nor does a key pressed in a dialog (the list of
    // keys, a module's question), which is drawn elsewhere but whose keys still come up through here.
    if ((e.target as Element).closest?.('.pt-panel, .modal-backdrop')) return
    if (channel && cable.current?.key(e)) return
    wake()
    const onPicture = e.target === root.current
    // Escape leaves full screen first.
    if (e.key === 'Escape' && isFull()) { e.preventDefault(); leaveFull(); return }
    if (isBackKey(e) || e.key === 'Escape') { e.preventDefault(); view.dock(); return }
    // While it asks whether anyone is still watching, no key steers the film behind the question.
    if (still.asking) return
    if (onPicture && e.key === 'Enter') { e.preventDefault(); requestAnimationFrame(() => root.current?.querySelector<HTMLElement>('.ap-play')?.focus({ preventScroll: true })); return }
    if (!onPicture && (e.key === ' ' || e.key === 'Enter')) return
    // The bar's own keys (bar/keys.ts), where the bar of a computer is drawn.
    const asks = detailed && !typing(e.target) ? barKey(e, onPicture) : null
    if (asks && barDoes(asks)) { e.preventDefault(); return }
    if (e.key === ' ' || e.key === 'k') { e.preventDefault(); toggle() }
    else if (onPicture && e.key === 'ArrowLeft') { e.preventDefault(); seekBy(-BACK_S) }
    else if (onPicture && e.key === 'ArrowRight') { e.preventDefault(); seekBy(FORWARD_S) }
    // In TV mode Up and Down move between the controls, and the TV has the volume.
    else if (onPicture && showVolume && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) { e.preventDefault(); changeVolume((v()?.volume ?? volume) + (e.key === 'ArrowUp' ? VOLUME_STEP : -VOLUME_STEP)) }
    else if (e.ctrlKey || e.metaKey || e.altKey || typing(e.target)) return
    else if (e.key === 'm' || e.key === 'M') { e.preventDefault(); toggleMute() }
    else if ((e.key === 'w' || e.key === 'W') && saidHere) { e.preventDefault(); said.ask() }
    else if ((e.key === 'f' || e.key === 'F') && fullSupported) { e.preventDefault(); toggleFull() }
    // R, WittyRemote, where the simple bar is drawn (the bar of a computer has it in bar/keys.ts).
    else if (simple && !tv && !sound && (e.key === 'r' || e.key === 'R')) { e.preventDefault(); setRemoteUp((on) => !on) }
  }

  // A press on the picture, by the one rule every player keeps (player/gestures.ts): a finger's tap shows or hides the
  // controls, a double tap on the left or right third skips back or on (and each more tap again), a mouse's click plays
  // and pauses. The controls go when a run turns out to be a skip.
  const run = useRef<TapRun | null>(null)
  const skips = useSkipMark()
  const guard = useRef(0)
  useEffect(() => () => window.clearTimeout(guard.current), [])
  const press = (e: PointerEvent<HTMLVideoElement>) => {
    if (view.docked || channel || e.button > 0) return
    lastPointer.current = e.pointerType
    const box = e.currentTarget.getBoundingClientRect()
    const hidden = !shown
    if (isFinger(e.pointerType)) {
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
    const did = pictureTap({ pointerType: e.pointerType, hidden, paused: time.paused, menuOpen: !!sheet, onBar: e.clientY > box.bottom - box.height / 5 })
    if (did === 'show') {
      wake()
      // The second tap of a double tap is meant for the picture, not for a button that has just come up under the finger.
      const el = root.current
      if (el && isFinger(e.pointerType)) { el.dataset.guard = ''; window.clearTimeout(guard.current); guard.current = window.setTimeout(() => delete el.dataset.guard, DOUBLE_TAP_MS + 50) }
    }
    else if (did === 'hide') setShown(false)
    else if (did === 'toggle-play') { toggle(); wake() }
  }

  const episode = itemId && item && above?.of === item.id && above.show ? { item, show: above.show, season: above.season } : null
  const title = episode?.show.title || (itemId ? item?.title : onNow?.title || stream?.title) || t('Playing')
  const line = onNow?.subtitle ?? module?.stream.subtitle ?? ''
  const sound = soundOnly(item?.kind)
  const words = trackWords()
  const left = Math.max(0, time.duration - time.now)
  const own = (list: typeof streamed.audio) => list.map((a, n) => ({ id: a.index, label: a.title || trackName({ index: a.index, language: a.language, codec: '', default: false, forced: false, sdh: false, commentary: false }, n, words), on: a.on }))
  const audio = module ? own(streamed.audio) : playback?.audioTracks.map((a, n) => ({ id: a.index, label: trackName(a, n, words), on: a.index === (playback.audioTrack ?? plainAudio(playback.audioTracks)) })) ?? []
  const subtitles = module ? (streamed.subtitles.length ? [{ id: -1, label: t('Off'), on: !streamed.subtitles.some((s) => s.on) }, ...own(streamed.subtitles)] : []) : playback ? [{ id: -1, label: t('Off'), on: shownSub === null && playback.subtitleTrack === undefined },
    ...playback.subtitleTracks.map((s, n) => ({ id: s.index, label: trackName(s, n, words), on: s.index === (shownSub ?? playback.subtitleTrack) }))] : []
  const speedNow = party?.rate ?? speed
  const speeds = [...new Set([...SPEEDS, speedNow])].sort((a, b) => a - b).map((x) => ({ id: x, label: x === 1 ? t('Normal') : `${x}×`, on: x === speedNow }))
  // ---- the bar of a computer: what it shows and what its keys do
  const detailed = !simple && !tv && !sound
  // What stands under the title: the programme's line for a module's, else the year and how it plays.
  // An episode's season, number and own name; a name that only repeats the number is left out.
  const numbered = episode && episode.item.index !== undefined ? t('Episode {number}', { number: episode.item.index }) : ''
  const episodeLine = episode ? [
    episode.season?.index === 0 ? t('Specials') : episode.season?.index !== undefined && numbered ? t('S{season} · E{episode}', { season: episode.season.index, episode: episode.item.index! }) : numbered,
    episode.item.title === numbered || episode.item.title === `Episode ${episode.item.index}` ? (episode.season?.index === 0 ? numbered : '') : episode.item.title,
  ] : []
  const sub = module ? [line].filter(Boolean) : [...episodeLine, item?.year ? String(item.year) : '', methodWords(playback?.method)].filter(Boolean)
  const buffered = useBuffered(video, playback) + base.current
  const marks = (playback?.chapters ?? []).map((c, n) => ({ start: c.startMs / 1000, name: c.title || t('Scene {n}', { n: n + 1 }) }))
  const nextEpisode = itemId && !party && playback?.next && playback.next.kind === 'episode' ? () => view.handOver(playPath(playback.next!.itemId)) : undefined
  const prevChapter = () => { const before = marks.filter((m) => m.start < time.now - 3).pop(); seekPlace(before ? before.start : 0) }
  const nextChapter = () => { const after = marks.find((m) => m.start > time.now + 0.5); if (after) seekPlace(after.start); else nextEpisode?.() }
  const canPip = !tv && typeof document !== 'undefined' && !!document.pictureInPictureEnabled
  const togglePip = () => { const m = v(); if (!m) return; if (document.pictureInPictureElement) void document.exitPictureInPicture().catch(() => {}); else void m.requestPictureInPicture().catch(() => {}) }
  const barDoes = (k: BarKey): boolean => {
    if (k.do === 'seek') seekBy(k.by)
    else if (k.do === 'volume') { if (!showVolume) return false; changeVolume((v()?.volume ?? volume) + k.by) }
    else if (k.do === 'mute') toggleMute()
    else if (k.do === 'speed') { if (!itemId) return false; chooseSpeed(stepSpeed(SPEEDS, speedNow, k.step)) }
    else if (k.do === 'fullscreen') { if (!fullSupported) return false; toggleFull() }
    else if (k.do === 'quality') { if (!quality) return false; chrome.current?.open('quality') }
    else if (k.do === 'help') chrome.current?.open('help')
    else if (k.do === 'remote') setRemoteUp((on) => !on)
    else if (k.do === 'info') { if (!playback) return false; chrome.current?.open('info') }
    else return false
    return true
  }
  // Are you still watching?, the sleep timer and "What did they say?" (features/).
  const still = useStillWatching(http, playing, video)
  const sleep = useSleepTimer(playing, video, !live && time.duration > 0 ? time.duration - time.now : null, item?.kind, () => setUpNextGone(playback?.next?.itemId ?? null))
  const autoNext = nextEpisode && (() => { if (!sleep.atEnd) still.auto(nextEpisode) })
  const sleepable = !!itemId && !party && !sound && !live
  const said = useWhatSaid({ playing, playback, shownSub, setShownSub, now: time.now, here: () => here() / 1000, seek: seekPlace,
    restart: (positionMs, chosen) => void start(positionMs, chosen) })
  const saidHere = !!itemId && !party && !sound && !live && said.available
  const saidButton = saidHere ? <button type="button" className="pb-chip ap-said" title={t('What did they say?')} onClick={said.ask}><IconReturn /><span>{t('What did they say?')}</span></button> : null
  // Steered from another device, and handed over to one.
  const length = () => { const m = v(); return m && m.readyState > 0 ? lengthOf(m) : 0 }
  const tracksNow = () => ({
    ...(audio.length ? { audio: String(audio.find((a) => a.on)?.id ?? '') } : {}),
    ...(subtitles.length > 1 ? { subtitle: subtitles.find((s) => s.on && s.id >= 0) ? String(subtitles.find((s) => s.on)!.id) : 'off' } : {}),
  })
  useSteered(itemId ? {
    kind: sound ? 'audio' : 'video', item: itemId,
    state: () => ({
      ...stateOf(v(), length(), time.waiting), ...(length() > 0 ? { positionSec: time.now } : {}), ...tracksNow(),
      audioTracks: audio.map((a) => ({ id: String(a.id), label: a.label })),
      subtitleTracks: subtitles.filter((s) => s.id >= 0).map((s) => ({ id: String(s.id), label: s.label })),
    }),
    command: (c) => {
      pressed()
      const m = v()
      const pick = (list: { id: number }[], id: string | undefined) => { const one = list.find((x) => x.id >= 0 && String(x.id) === id); if (!one) throw new Error(t('That track isn’t here.')); return one.id }
      const p = joined.current
      // In a party, what moves everyone is only for who may; this device's sound and tracks stay its own.
      if (p && ['resume', 'pause', 'seek', 'rate', 'next', 'previous'].includes(c.type)) {
        if (!p.canControl) throw new Error(t('Only the host controls this watch party.'))
        if (c.type === 'resume' || c.type === 'pause') setPlaying(c.type === 'resume')
        else if (c.type === 'seek') { if (m) seekPlace(seekTo(c, placeOf(m), length())) }
        else if (c.type === 'rate') chooseSpeed(c.rate ?? 1)
        else p.send({ type: c.type })
        return
      }
      if (c.type === 'stop') view.close()
      else if (c.type === 'audio') chooseAudio(pick(audio, c.audio))
      else if (c.type === 'subtitle') chooseSubtitle(c.subtitle === 'off' ? null : pick(subtitles, c.subtitle))
      else if (c.type === 'next') throw new Error(t('Nothing comes next.'))
      else if (m && c.type === 'previous') seekPlace(0)
      else if (m && c.type === 'seek') seekPlace(seekTo(c, placeOf(m), length()))
      else if (m && steer(m, c, length())) { if (c.type === 'rate') chooseSpeed(m.playbackRate) }
    },
  } : null, v, [playback, shownSub, failed, sound])
  const sizes = quality && !sound ? ladderOptions(t('Follow my account'), playback?.ladder, quality.chosen) : []
  // A picture of the moment under the mouse on the seek bar, or held in a party, to the nearest five seconds.
  const [peek, setPeek] = useState<number | null>(null)
  // The timeline's preview shows over the corner: the Up next card and the skip button give way to it.
  const previewing = !view.docked && shown && peek !== null
  const peekAt = view.docked || !shown || !view_.seekBar ? null : scrub ?? peek
  const peekFrame = useFrame(http, playback?.hasVideo ? playback.version ?? itemId : null, peekAt === null ? null : Math.floor(peekAt / 5) * 5, 320)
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
  // What the settings sheet holds; on a computer one tab of it at a time, in the bar's panel.
  const gaveUp = failed === UNPLAYABLE || failed === SLOW
  const choices = gaveUp && where.current ? ladderOptions(t('Follow my account'), ladder.current, deviceChoice(where.current)) : []
  const sheetLists: Record<Exclude<Tab, 'sleep' | 'view' | 'marks' | 'more'>, [Choice[], (id: number) => void]> = { audio: [audio, chooseAudio], subtitles: [subtitles, (id) => chooseSubtitle(id < 0 ? null : id)], speed: [speeds, chooseSpeed], quality: [sizes.map((o, id) => ({ id, label: o.label, on: o.on })), (id) => chooseQuality(sizes[id].value)] }
  const sheetExtras = extras.map((c) => ({ key: c.module + '.' + c.id, label: c.label, run: () => runControl(c) }))
  const sheetMarks = itemId && item && item.libraryKind !== 'audiobooks' && (item.kind === 'movie' || item.kind === 'episode' || item.kind === 'video')
    ? <TimedBookmarks key={itemId} item={itemId} here={() => ({ seconds: Math.floor(here() / 1000) })} go={(p) => { if (detailed) closePanel(true); else closeSheet(); seekPlace(p.seconds) }} /> : undefined
  const panelList = sheet && sheet !== 'view' && sheet !== 'marks' && sheet !== 'more' && sheet !== 'sleep' ? sheetLists[sheet] : undefined
  const panel = sheet && detailed && !view.docked ? (
    <InfoPanel key={sheet} label={sheet === 'view' ? t('Viewing settings') : sheet === 'marks' ? t('Bookmarks') : sheet === 'more' ? t('More') : t(TABS.find(([k]) => k === sheet)![1])} className="pbi-set" onClose={closePanel}>
      <SheetBody tab={sheet} list={panelList?.[0] ?? []} pick={panelList?.[1] ?? (() => {})} view={view_} changeView={changeView} scope={prefs.scope} setScope={itemId ? prefs.setScope : undefined}
        streaming={itemId ? { value: streaming, set: chooseStreaming } : undefined} marks={sheetMarks} extras={sheetExtras} busy={modules.busy} />
    </InfoPanel>
  ) : undefined
  return (
    <>
    <div ref={root} tabIndex={view.docked ? undefined : -1} className={'ap' + (view.docked ? ' ap-docked' : ' ap-full') + (sound ? ' ap-sound' : '') + (shown || view.docked ? ' ap-shown' : '') + (live ? ' ap-live' : '') + (channel && !view.docked ? ' ap-cable' : '')}
      role={view.docked ? undefined : 'dialog'} aria-modal={view.docked ? undefined : true} aria-label={view.docked ? undefined : title}
      data-panel={party?.aside ? '' : undefined}
      onKeyDown={keys} onPointerMove={view.docked ? undefined : (e) => { if (!isFinger(e.pointerType)) wake() }}>
      <video ref={video} style={{ '--sub-scale': view_.subtitleSize, opacity: stereo ? 0 : undefined } as CSSProperties} className={(view_.picture === 'fill' && !view.docked ? 'ap-video ap-fill' : 'ap-video') + ' ap-sub-' + view_.subtitleStyle} playsInline preload="auto" aria-hidden={sound || undefined} crossOrigin="use-credentials"
        onPointerUp={press} onDoubleClick={() => { if (!view.docked && !isFinger(lastPointer.current) && fullSupported) toggleFull() }}>
        {playback?.subtitleTracks.filter((s) => s.url).map((s, n) => (
          <track key={s.index} id={String(s.index)} kind="subtitles" src={s.url} srcLang={s.language} label={trackName(s, n, words)} />
        ))}
      </video>
      {channel && !channel.past && live && !failed && !sound && <ChannelGraphics http={http} module={channel.module} channel={channel.channel}
        video={video} behind={behindLive} captions={shownSub !== null || playback?.subtitleTrack !== undefined} hidden={view.docked || shown || !!sheet} />}
      {stereo && <StereoLayer video={video} rect={stereo} mode={view_.stereo as 'sbs' | 'ou'} out={view_.stereoOut} />}
      {party && !view.docked && <p className="ap-note" role="status">{party.waiting}</p>}
      {party?.needsPress && !view.docked && <div className="ap-over"><button type="button" className="ap-pill ap-accent" onClick={join}>{t('Press to watch along')}</button></div>}
      {!view.docked && <SkipMark mark={skips.mark} />}
      {!view.docked && !tv && !sound && !failed && playback && <SkipButton segments={playback.segments ?? []} now={time.now} duration={time.duration} onSeek={seekPlace} aside={previewing}
        raised={!!nextEpisode && !!playback.next && upNextGone !== playback.next.itemId && time.duration > 0 && time.now >= upNextAt(playback.next, time.duration, creditsStart(playback.segments ?? []))} />}
      {!sound && !failed && !!playback && <ContentFilterNote key={`filters ${playing}`} http={http} filters={playback.filters ?? []} now={time.now} duration={time.duration} live={!time.waiting && scrub === null && time.duration > 0}
        docked={view.docked} maySteer={!party || party.canControl} video={video} seek={seekPlace} />}
      {!sound && !failed && playback && <AutoSkip key={playing} http={http} segments={playback.segments ?? []} now={time.now} duration={time.duration} live={!time.paused && !time.waiting && scrub === null} rate={speed}
        docked={view.docked} party={!party ? 'none' : party.canControl ? 'control' : 'follow'} seek={seekPlace} onNext={autoNext} onCountdown={() => setUpNextGone(playback.next?.itemId ?? null)} />}
      {!view.docked && !tv && !sound && !failed && !still.asking && playback?.next && nextEpisode && <UpNext key={playback.next.itemId} next={playback.next} now={time.now} duration={time.duration} credits={creditsStart(playback.segments ?? [])} paused={time.paused} held={!!sheet || !!picker || !!chrome.current?.menuOpen() || still.asking || sleep.atEnd} aside={previewing}
        gone={upNextGone === playback.next.itemId} onGone={() => setUpNextGone(playback.next!.itemId)} onPlay={nextEpisode} onAuto={autoNext} />}
      {still.asking && <StillWatching onGoOn={() => still.answer(true)} onStop={() => { still.answer(false); setUpNextGone(playback?.next?.itemId ?? null); root.current?.focus({ preventScroll: true }) }} />}
      {live && !failed && (
        <div className="ap-live-box">
          <span className={behind ? 'ap-live-mark ap-behind' : 'ap-live-mark'} role="status">{t('Live')}</span>
          {behind && <button type="button" className="ap-pill ap-accent" onClick={backToLive}>{t('Back to live')}</button>}
        </div>
      )}
      {!channel && !view.docked && !detailed && (module?.previous || module?.next) && shown && (
        <div className="ap-step-box">
          {module.previous && <button type="button" className="ap-pill" onClick={module.previous}>{t('Previous')}</button>}
          {module.next && <button type="button" className="ap-pill" onClick={module.next}>{t('Next')}</button>}
        </div>
      )}
      {quiet.on && !view.docked && !failed && (
        <div className={'ap-quiet' + (shown || quiet.fresh ? '' : ' ap-quiet-away')}>
          <span role="status">{t('Quiet hours: loud parts are softer')}</span>
          <button type="button" className="ap-pill" onClick={() => { quiet.skip(); root.current?.focus({ preventScroll: true }) }}>{t('Turn off for now')}</button>
        </div>
      )}
      {sound && !view.docked && <div className="ap-sound-title" aria-hidden="true">{title}</div>}
      {gaveUp ? <div className="ap-failed"><Unplayable slow={failed === SLOW} docked={view.docked} retry={tryAfresh} back={view.close} quality={choices.length ? () => setChoosing(true) : undefined} /></div>
        : failed && !(channel && !view.docked) ? <div className="ap-failed"><LoadFailed what={title} why={failed instanceof Error && failed.name === 'Error' && !(failed instanceof Failed) ? failed.message : why(failed)} retry={() => void start(here() || undefined)}>
            {/* A conversion that failed or a server too busy for it: a smaller picture asks less of it. */}
            {choices.length > 0 && <button type="button" className="btn" onClick={() => setChoosing(true)}>{t('Try a lower quality')}</button>}
          </LoadFailed></div> : null}
      {!failed && time.waiting && !view.docked && !party?.needsPress && <Waiting sound={sound} />}
      {/* Hidden controls are out of a screen reader's reach: this one brings them back. */}
      {!shown && !view.docked && !channel && <button type="button" className="sr-only" onClick={wake}>{t('Show player controls')}</button>}
      {view.docked ? !tv ? (
        <MiniChrome title={title} now={time.now} duration={time.duration} paused={time.paused} needsPress={party?.needsPress} locked={!!party && !party.canControl}
          onToggle={toggle} onSeekBy={seekBy} onNextEpisode={nextEpisode} remoteOn={remoteUp} onRemote={() => setRemoteUp((on) => !on)} onExpand={view.expand} onClose={view.close} />
      ) : (
        <div className="ap-bar">
          <span className="ap-bar-title">{title}</span>
          <button type="button" className="ap-pill ap-accent" onClick={toggle}>{party?.needsPress ? t('Press to watch along') : time.paused ? t('Play') : t('Pause')}</button>
          <button type="button" className="ap-pill" onClick={view.expand} aria-label={t('Back to the player')}><IconExpand /></button>
          <button type="button" className="ap-pill" onClick={view.close} aria-label={t('Stop')}><IconClose /></button>
        </div>
      ) : channel ? (
        <CableBox ref={cable} http={http} link={channel} title={title} video={video} root={root} tvMode={tv}
          paused={time.paused} waiting={time.waiting} behind={behind} time={time} failed={failed ? why(failed) : ''}
          toggle={toggle} seekBy={seekBy} seek={seekPlace} backToLive={backToLive} close={view.close} dock={view.dock} retry={() => void start(undefined)}
          full={fullSupported ? { on: full, toggle: toggleFull } : undefined} volume={showVolume ? { muted, toggle: toggleMute } : undefined}
          fill={view_.picture === 'fill'} setFill={(on) => changeView({ picture: on ? 'fill' : 'fit' })}
          sound={audio.length > 1 ? audio.find((a) => a.on)?.label ?? '' : ''} captions={subtitles.length > 1 && !streamed.silent} noSubtitles={!!module && streamed.silent}
          onAudio={audio.length > 1 ? () => (detailed ? setPicker('audio') : openSheet('audio')) : undefined}
          onSubtitles={subtitles.length > 1 ? () => (detailed ? setPicker('subtitle') : openSheet('subtitles')) : undefined} />
      ) : gaveUp ? null : (
        detailed ? (
        <VideoChrome ref={chrome} holdFilm={scenes.hold} shown={shown} title={title} sub={sub}
          onBack={view.dock} onMini={view.dock} party={party?.buttons} onNextEpisode={nextEpisode}
          panel={panel}
          topExtra={canSing ? <button ref={lyricsButton} type="button" className="pb-chip" aria-expanded={lyrics} onClick={() => (lyrics ? closeLyrics() : setLyrics(true))}>{lyrics ? t('Hide the lyrics') : t('Lyrics')}</button> : saidButton ?? undefined}
          onPlayOn={itemId && remote.allowed ? () => remote.open({ item: itemId, title, kind: mediaKind(item?.kind), stop: view.close, now: () => ({ positionSec: here() / 1000, ...tracksNow() }) }) : undefined}
          now={time.now} duration={time.duration} buffered={buffered} marks={marks} seekBar={view_.seekBar} chapterMarks={view_.chapterMarks}
          locked={!!party && !party.canControl} lockedNote={t('Only the host controls this watch party.')}
          framePicture={peekFrame.url} onAim={setPeek} onSeek={seekPlace}
          paused={time.paused} onToggle={toggle} onSeekBy={seekBy} muted={muted} volume={volume} onMute={toggleMute} onVolume={changeVolume}
          onPrev={module?.previous ?? (hasChapters(marks) ? prevChapter : undefined)} onNext={module?.next ?? (hasChapters(marks) || nextEpisode ? nextChapter : undefined)}
          onAudio={audio.length > 1 ? () => setPicker('audio') : undefined} onSubtitles={subtitles.length > 1 ? () => setPicker('subtitle') : undefined}
          quality={quality && !kid ? { chip: qualityChip(playback, quality.chosen), rows: qualityRows(playback, quality.chosen), where: quality.where, pick: chooseQuality, advanced: () => openSheet('quality') } : undefined}
          speed={itemId && !kid ? { now: speedNow, all: speeds.map((x) => x.id), pick: chooseSpeed } : undefined}
          fullscreen={full} onFullscreen={toggleFull} remoteOn={remoteUp} onRemote={() => setRemoteUp((on) => !on)}
          playInfo={kid ? undefined : playback} onViewSettings={kid ? undefined : () => openSheet('view')} onPip={canPip && !kid ? togglePip : undefined}
          onBookmarks={!kid && itemId && item && item.libraryKind !== 'audiobooks' && (item.kind === 'movie' || item.kind === 'episode' || item.kind === 'video') ? () => openSheet('marks') : undefined}
          switches={[{ key: 'marks', label: t('Chapter marks'), on: view_.chapterMarks, set: (chapterMarks) => changeView({ chapterMarks }) }]}
          picks={itemId ? [
            ...(sleepable ? [sleep.pick] : []),
            { key: 'streaming', label: t('Streaming on this device'), value: streaming, options: [['auto', t('Follow the server')], ['standard', t('Standard')], ['robust', t('Robust')]], set: (x) => chooseStreaming(x as DeviceStreaming) },
            { key: '3d', label: t('3D video'), value: view_.stereo, options: [['off', t('Off')], ['sbs', t('Side by side')], ['ou', t('Over-under')]], set: (x) => changeView({ stereo: x as ViewPrefs['stereo'] }) },
          ] : []}
          modules={(kid ? [] : extras).map((c) => ({ key: c.module + '.' + c.id, label: c.label, disabled: modules.busy, run: () => runControl(c) }))} />
        ) : simple && !tv && !sound ? (
        <SimpleChrome ref={chrome} holdFilm={scenes.hold} shown={shown} title={title} sub={sub}
          onBack={view.dock} onMini={view.dock} party={party?.buttons} onNextEpisode={nextEpisode}
          topExtra={canSing ? <button ref={lyricsButton} type="button" className="pb-chip" aria-expanded={lyrics} onClick={() => (lyrics ? closeLyrics() : setLyrics(true))}>{lyrics ? t('Hide the lyrics') : t('Lyrics')}</button> : saidButton ?? undefined}
          onPlayOn={itemId && remote.allowed ? () => remote.open({ item: itemId, title, kind: mediaKind(item?.kind), stop: view.close, now: () => ({ positionSec: here() / 1000, ...tracksNow() }) }) : undefined}
          now={time.now} duration={time.duration} buffered={buffered} marks={marks} seekBar={view_.seekBar} chapterMarks={view_.chapterMarks}
          locked={!!party && !party.canControl} lockedNote={t('Only the host controls this watch party.')}
          framePicture={peekFrame.url} onAim={setPeek} onSeek={seekPlace}
          paused={time.paused} onToggle={toggle} onSeekBy={seekBy}
          onAudio={audio.length > 1 ? () => openSheet('audio') : undefined} onSubtitles={subtitles.length > 0 ? () => openSheet('subtitles') : undefined}
          quality={quality && !kid ? { chip: qualityChip(playback, quality.chosen), rows: qualityRows(playback, quality.chosen), where: quality.where, pick: chooseQuality } : undefined} onQuality={() => openSheet('quality')}
          speed={itemId && !kid ? { now: speedNow, all: speeds.map((x) => x.id), pick: chooseSpeed } : undefined} onSpeed={() => openSheet('speed')}
          fullscreen={full} onFullscreen={toggleFull} canFullscreen={fullSupported} remoteOn={remoteUp} onRemote={() => setRemoteUp((on) => !on)}
          playInfo={kid ? undefined : playback} onViewSettings={kid ? undefined : () => openSheet('view')} onPip={canPip && !kid ? togglePip : undefined}
          onBookmarks={!kid && itemId && item && item.libraryKind !== 'audiobooks' && (item.kind === 'movie' || item.kind === 'episode' || item.kind === 'video') ? () => openSheet('marks') : undefined}
          switches={[{ key: 'marks', label: t('Chapter marks'), on: view_.chapterMarks, set: (chapterMarks) => changeView({ chapterMarks }) }]}
          picks={itemId ? [
            ...(sleepable ? [sleep.pick] : []),
            { key: 'streaming', label: t('Streaming on this device'), value: streaming, options: [['auto', t('Follow the server')], ['standard', t('Standard')], ['robust', t('Robust')]], set: (x) => chooseStreaming(x as DeviceStreaming) },
            { key: '3d', label: t('3D video'), value: view_.stereo, options: [['off', t('Off')], ['sbs', t('Side by side')], ['ou', t('Over-under')]], set: (x) => changeView({ stereo: x as ViewPrefs['stereo'] }) },
          ] : []}
          modules={(kid ? [] : extras).map((c) => ({ key: c.module + '.' + c.id, label: c.label, disabled: modules.busy, run: () => runControl(c) }))} />
        ) : (
        <div className="ap-controls" hidden={!shown}>
          <div className="ap-top">
            <button type="button" className="ap-pill" onClick={view.dock}>{t('Back')}</button>
            <h1 className="ap-title">{title}</h1>
            {party?.buttons}
            {saidHere && <button type="button" className="ap-pill ap-said" title={t('What did they say?')} onClick={said.ask}><IconReturn /><span>{t('What did they say?')}</span></button>}
            {canSing && <button ref={lyricsButton} type="button" className="ap-pill" aria-expanded={lyrics} onClick={() => (lyrics ? closeLyrics() : setLyrics(true))}>{lyrics ? t('Hide the lyrics') : t('Lyrics')}</button>}
            {itemId && remote.allowed && <button type="button" className="ap-pill" aria-label={t('Play on another device')}
              onClick={() => remote.open({ item: itemId, title, kind: mediaKind(item?.kind), stop: view.close, now: () => ({ positionSec: here() / 1000, ...tracksNow() }) })}><IconDevices /></button>}
            <button type="button" className="ap-pill" onClick={() => openSheet('audio')} aria-label={t('Audio, subtitles, speed and quality')}>{t('Settings')}</button>
          </div>
          <div className="ap-bottom">
            {view_.seekBar && view_.chapterMarks && hasChapters(marks) && time.duration > 0 && (
              <div className="ap-marks" aria-hidden="true">{marks.filter((m) => m.start > 0.5).map((m) => <span key={m.start} style={{ insetInlineStart: `${Math.min(100, (m.start * 100) / time.duration)}%` }} />)}</div>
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
              onChange={(e) => {
                // Held, in a party or beyond what is loaded: one move when it is let go, not one for every step.
                const to = Number(e.target.value)
                if (party || !loadedAt(to)) { setScrub(to); return }
                setScrub(null); seekPlace(to)
              }}
              onPointerUp={release} onKeyUp={release} onBlur={release}
              onPointerLeave={() => setPeek(null)}
              onPointerMove={(e) => {
                if (isFinger(e.pointerType)) return
                const box = e.currentTarget.getBoundingClientRect()
                const x = (e.clientX - box.left) / Math.max(1, box.width)
                setPeek(Math.max(0, Math.min(1, document.dir === 'rtl' ? 1 - x : x)) * time.duration)
              }} />}
            <div className="ap-row">
              <div className="ap-side">
                <span className="ap-time" title={time.duration > 0 ? t('{time} left', { time: clock(left) }) : undefined}>{clock(scrub ?? time.now)}{time.duration > 0 && <> / {clock(time.duration)}</>}</span>
                {showVolume && <>
                  <button type="button" className="ap-pill ap-icon ap-mute" aria-pressed={muted} aria-label={muted ? t('Unmute') : t('Mute')} onClick={toggleMute}>{muted || volume === 0 ? <IconMute /> : <IconVolume />}</button>
                  <input type="range" className="ap-seek ap-volume" min={0} max={1} step={VOLUME_STEP} value={muted ? 0 : volume} aria-label={t('Volume')}
                    aria-valuetext={`${Math.round((muted ? 0 : volume) * 100)}%`} style={{ '--done': `${(muted ? 0 : volume) * 100}%` } as CSSProperties}
                    onChange={(e) => changeVolume(Number(e.target.value))} />
                </>}
              </div>
              <div className="ap-mid">
                <button type="button" className="ap-pill ap-accent ap-play" onClick={toggle}>{time.paused ? t('Play') : t('Pause')}</button>
                {!simple && <><button type="button" className="ap-pill ap-step" onClick={() => seekBy(-BACK_S)} aria-label={t('Back {n} seconds', { n: BACK_S })}>−{BACK_S} s</button>
                <button type="button" className="ap-pill ap-step" onClick={() => seekBy(FORWARD_S)} aria-label={t('Forward {n} seconds', { n: FORWARD_S })}>+{FORWARD_S} s</button></>}
              </div>
              <div className="ap-side ap-end">
                {fullSupported && <button type="button" className="ap-pill ap-icon" aria-pressed={full} aria-label={full ? t('Leave full screen') : t('Full screen')} onClick={toggleFull}><IconFull /></button>}
              </div>
            </div>
            {party && !party.canControl && <p className="ap-none">{t('Only the host controls this watch party.')}</p>}
          </div>
        </div>
        )
      )}
      {remoteUp && (!view.docked || !tv) && !failed && <VideoRemote docked={view.docked} item={item} paused={time.paused} audio={audio.length} subtitles={subtitles.length} chapters={marks.length} canNext={hasChapters(marks) || !!nextEpisode}
        toggle={toggle} seekBy={seekBy} prevChapter={prevChapter} nextChapter={nextChapter} toChapter={(n) => { const m = marks[n - 1]; if (m) seekPlace(m.start) }}
        setPicker={(which) => (detailed ? setPicker(which) : openSheet(which === 'audio' ? 'audio' : 'subtitles'))} close={view.close} onClose={() => { setRemoteUp(false); root.current?.focus({ preventScroll: true }) }} style={view_.remoteStyle} />}
      {picker && detailed && !view.docked && (picker === 'audio'
        ? <TilePicker heading={t('Audio & language')} tiles={audio.map((a) => ({ id: a.id, title: a.label, active: a.on }))} onPick={chooseAudio} onClose={() => { setPicker(null); root.current?.focus({ preventScroll: true }) }} />
        : <TilePicker heading={t('Subtitles')} tiles={subtitles.map((x) => ({ id: x.id, title: x.label, active: x.on }))} onPick={(id) => chooseSubtitle(id < 0 ? null : id)}
            looks={[
              { label: t('Subtitle size'), value: String(view_.subtitleSize), options: SUBTITLE_SIZES().map(([v, name]) => [String(v), name]), set: (v) => changeView({ subtitleSize: Number(v) }) },
              { label: t('Subtitle style'), value: view_.subtitleStyle, options: SUBTITLE_STYLES(), set: (v) => changeView({ subtitleStyle: v as ViewPrefs['subtitleStyle'] }) },
            ]} onClose={() => { setPicker(null); root.current?.focus({ preventScroll: true }) }} />)}
      {choosing && gaveUp && !view.docked && <TilePicker heading={t('Quality')} tiles={choices.map((o, id) => ({ id, title: o.label, active: o.on }))} onPick={(id) => chooseAfresh(choices[id].value)}
        onClose={() => { setChoosing(false); requestAnimationFrame(() => (root.current?.querySelector<HTMLElement>('[data-quality]') ?? root.current)?.focus({ preventScroll: true })) }} />}
      {party?.aside}
      {lyrics && itemId && !view.docked && <Suspense fallback={null}><LyricsPanel http={http} itemId={itemId} video={video} place={() => { const m = v(); return m ? placeOf(m) : 0 }} seek={seekPlace} isVideo={!sound} close={closeLyrics} /></Suspense>}
      {sheet && !detailed && !view.docked && (
        <Sheet tab={sheet} onTab={setSheet} onClose={closeSheet} view={view_} changeView={changeView} scope={prefs.scope} setScope={itemId ? prefs.setScope : undefined}
          streaming={itemId ? { value: streaming, set: chooseStreaming } : undefined}
          marks={sheetMarks} extras={sheetExtras} busy={modules.busy} lists={sheetLists} sleep={sleepable ? sleep : undefined} />
      )}
    </div>
    {/* Outside the player's element, so its keys don't steer the video. */}
    {modules.dialog}
    </>
  )
}

// The spinner, with words once the wait is long enough to wonder about.
function Waiting({ sound }: { sound: boolean }) {
  const [long, setLong] = useState(0)
  useEffect(() => {
    const first = window.setTimeout(() => setLong(1), 3000), second = window.setTimeout(() => setLong(2), 15000)
    return () => { window.clearTimeout(first); window.clearTimeout(second) }
  }, [])
  return (
    <div className="ap-wait">
      <Spinner />
      <p className="ap-wait-words" role="status">{long === 2 ? t('Still working. This computer may be slow at converting this file.') : long === 1 ? (sound ? t('Getting it ready…') : t('Getting your movie ready…')) : ''}</p>
    </div>
  )
}

// A title that can't be played: said, with the focus on Try again (again when the player comes back from the corner).
function Unplayable({ slow, docked, retry, back, quality }: { slow: boolean; docked: boolean; retry: () => void; back: () => void; quality?: () => void }) {
  const first = useRef<HTMLButtonElement | null>(null)
  useEffect(() => {
    if (docked) return
    // After the player has focused itself.
    const id = requestAnimationFrame(() => first.current?.focus({ preventScroll: true }))
    return () => cancelAnimationFrame(id)
  }, [docked])
  return (
    <div className="empty" role="alert">
      <p>{slow ? t('This is taking too long to start. The server or your connection may be too slow.') : t('This couldn’t be played. Try again or choose a lower quality. If it still fails, the file may be damaged.')}</p>
      <button ref={first} type="button" className="btn" onClick={retry}>{t('Try again')}</button>
      {quality && !docked && <button type="button" className="btn" data-quality onClick={quality}>{t('Choose quality')}</button>}
      <button type="button" className="btn" onClick={back}>{t('Back')}</button>
    </div>
  )
}

// A module's video in the shape the player plays an answer from the server: its newest address, its length, and where
// the person got to. A live one has neither.
function modulePlayback(m: ModuleSession, positionMs: number | undefined): Playback {
  const s = m.stream, live = s.live === true
  return { ...streamPlayback(m.address(), s.contentType), positionMs: live ? 0 : positionMs ?? Math.round((s.at ?? 0) * 1000), ...(!live && s.duration ? { runtimeMs: Math.round(s.duration * 1000) } : {}) }
}

// Whether a key was typed into a box of words, where a letter is a letter.
const typing = (target: EventTarget) => { const el = target as HTMLElement; return el.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName) && (el as HTMLInputElement).type !== 'range' }

type Tab = 'audio' | 'subtitles' | 'speed' | 'sleep' | 'quality' | 'view' | 'marks' | 'more'
type Choice = { id: number; label: string; on: boolean }
const TABS: [Tab, string][] = [['audio', 'Audio'], ['subtitles', 'Subtitles'], ['speed', 'Speed'], ['sleep', 'Sleep timer'], ['quality', 'Quality'], ['view', 'Controls']]

// Audio, subtitles and speed, in a panel down the right with the picture still going behind it (the Rust client's sheet).
function Sheet({ tab, onTab, onClose, lists, view, changeView, scope, setScope, streaming, marks, extras, busy, sleep }: {
  sleep?: Body['sleep']
  tab: Tab; onTab: (t: Tab) => void; onClose: () => void; lists: Record<Exclude<Tab, 'sleep' | 'view' | 'marks' | 'more'>, [Choice[], (id: number) => void]>; view: ViewPrefs; changeView: (p: Partial<ViewPrefs>) => void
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
  useEffect(() => {
    const at = (what: string) => box.current?.querySelector<HTMLElement>(what)
    ;(at('[role="menuitemradio"][aria-checked="true"]') ?? at('[role="menuitemradio"], [role="menuitem"]') ?? at('[aria-selected="true"]'))?.focus({ preventScroll: true })
  }, [tab])
  const times: [Choice[], (id: number) => void] = sleep
    ? [sleep.pick.options.map(([v, label], id) => ({ id, label, on: v === sleep.pick.value })), (id) => sleep.pick.set(sleep.pick.options[id][0])]
    : [[], () => {}]
  const [list, pick] = tab === 'view' || tab === 'marks' || tab === 'more' ? [[], () => {}] as [Choice[], (id: number) => void] : tab === 'sleep' ? times : lists[tab]
  const tabs: [Tab, string][] = [...TABS.filter(([k]) => k !== 'sleep' || sleep).map(([k, label]): [Tab, string] => [k, t(label)]), ...(marks ? [['marks', t('Bookmarks')] as [Tab, string]] : []), ...(extras.length ? [['more', t('More')] as [Tab, string]] : [])]
  const keys = (e: KeyboardEvent) => {
    if (e.key === 'Escape' || isBackKey(e)) { e.preventDefault(); e.stopPropagation(); onClose(); return }
    // Up and Down go through what the tab holds and up to the tabs; Left and Right change the tab, except in a field that uses them.
    const on = e.target as HTMLElement
    if (listIsOpen(on) || (on.matches('input:not([type="checkbox"]), textarea'))) return
    const all = [...(box.current?.querySelectorAll<HTMLElement>('button:not([role="tab"], [disabled]), select, input') ?? [])]
    const isTab = on.getAttribute('role') === 'tab', i = all.indexOf(on)
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      if (e.key === 'ArrowDown') all[isTab ? 0 : i + 1]?.focus()
      else if (i > 0) all[i - 1].focus()
      else if (!isTab) box.current?.querySelector<HTMLElement>('[aria-selected="true"]')?.focus()
    } else if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
      e.preventDefault()
      const step = (e.key === 'ArrowRight') === (getComputedStyle(e.currentTarget).direction !== 'rtl') ? 1 : -1
      const next = tabs[tabs.findIndex(([k]) => k === tab) + step]
      if (next) onTab(next[0])
    }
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
        <SheetBody tab={tab} list={list} pick={pick} view={view} changeView={changeView} scope={scope} setScope={setScope} streaming={streaming} marks={marks} extras={extras} busy={busy} sleep={sleep} />
      </div>
    </>
  )
}

type Body = {
  tab: Tab; list: Choice[]; pick: (id: number) => void; view: ViewPrefs; changeView: (p: Partial<ViewPrefs>) => void
  scope: Scope; setScope?: (s: Scope) => void; streaming?: { value: DeviceStreaming; set: (v: DeviceStreaming) => void }
  marks?: ReactNode; extras: { key: string; label: string; run: () => void }[]; busy: boolean
  sleep?: ReturnType<typeof useSleepTimer>
}
// What one tab holds: in the sheet (phone, TV), or alone in the bar's panel on a computer.
function SheetBody({ tab, list, pick, view, changeView, scope, setScope, streaming, marks, extras, busy, sleep }: Body) {
  return (
    <>
        {tab === 'view' ? <ViewChoices view={view} change={changeView} scope={scope} setScope={setScope} /> : tab === 'marks' ? marks : tab === 'more' ? <div className="ap-list" role="menu" aria-label={t('More')}>
          {extras.map((x) => <button key={x.key} type="button" role="menuitem" className="ap-choice" disabled={busy} onClick={x.run}><span><bdi>{x.label}</bdi></span></button>)}
        </div> : <div className="ap-list" role="menu" aria-label={t(TABS.find(([k]) => k === tab)![1])}>
          {list.length ? list.map((c) => (
            <button key={c.id} type="button" role="menuitemradio" aria-checked={c.on} className={'ap-choice' + (c.on ? ' on' : '')} onClick={() => pick(c.id)}>
              <span>{c.label}</span>{c.on && <IconCheck />}
            </button>
          )) : <p className="ap-none">{t('Nothing here to choose from.')}</p>}
        </div>}
        {tab === 'subtitles' && <div className="ap-list">
          <label className="ap-set"><span>{t('Subtitle size')}</span>
            <select className="input" value={String(view.subtitleSize)} onChange={(e) => changeView({ subtitleSize: Number(e.target.value) })}>{SUBTITLE_SIZES().map(([v, name]) => <option key={v} value={String(v)}>{name}</option>)}</select></label>
          <label className="ap-set"><span>{t('Subtitle style')}</span>
            <select className="input" value={view.subtitleStyle} onChange={(e) => changeView({ subtitleStyle: e.target.value as ViewPrefs['subtitleStyle'] })}>{SUBTITLE_STYLES().map(([v, name]) => <option key={v} value={v}>{name}</option>)}</select></label>
        </div>}
        {tab === 'sleep' && sleep?.status && <p className="ap-none">{sleep.status}</p>}
        {tab === 'quality' && streaming && (
          <label className="ap-set"><span>{t('Streaming on this device')}</span>
            <select className="input" value={streaming.value} onChange={(e) => streaming.set(e.target.value as DeviceStreaming)}>
              <option value="auto">{t('Follow the server')}</option><option value="standard">{t('Standard')}</option><option value="robust">{t('Robust')}</option>
            </select></label>
        )}
    </>
  )
}

// Quiet hours, the same choice as in Settings: for every video on this device.
function QuietChoices() {
  const [hours, change] = useQuietHours()
  return (
    <>
      <label className="ap-set"><span>{t('Quiet hours')}</span><input type="checkbox" checked={hours.on} onChange={(e) => change({ on: e.target.checked })} /></label>
      {hours.on && <>
        <label className="ap-set"><span>{t('From')}</span><input type="time" className="input" value={hours.from} onChange={(e) => { if (e.target.value) change({ from: e.target.value }) }} /></label>
        <label className="ap-set"><span>{t('Until')}</span><input type="time" className="input" value={hours.to} onChange={(e) => { if (e.target.value) change({ to: e.target.value }) }} /></label>
      </>}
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
      {pick(t('Subtitle size'), String(view.subtitleSize), SUBTITLE_SIZES().map(([v, name]) => [String(v), name]), (v) => change({ subtitleSize: Number(v) }))}
      {pick(t('Subtitle style'), view.subtitleStyle, SUBTITLE_STYLES(), (v) => change({ subtitleStyle: v as ViewPrefs['subtitleStyle'] }))}
      {canQuiet() && <QuietChoices />}
      {setScope && <>
        {pick(t('Apply to'), scope, [['global', t('All videos')], ['item', t('This video')]], (v) => setScope(v as Scope))}
        {pick(t('3D video'), view.stereo, [['off', t('Off')], ['sbs', t('Side by side')], ['ou', t('Over-under')]], (v) => change({ stereo: v as ViewPrefs['stereo'] }))}
        {view.stereo !== 'off' && pick(t('Show 3D as'), view.stereoOut, [['2d', t('2D (one eye)')], ['anaglyph', t('Red/cyan glasses')]], (v) => change({ stereoOut: v as ViewPrefs['stereoOut'] }))}
        <p className="ap-none">{t('3D settings never apply to other videos. Use them only for a 3D picture: on a 2D one they show half of it, stretched.')}</p>
      </>}
    </div>
  )
}
