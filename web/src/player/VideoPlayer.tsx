// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { lazy, Suspense, useCallback, useEffect, useRef, useState } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import { api, ApiError, episodeLabel, fitWidth, getToken, langName, leaveStream, mediaUrl, posterUrl, serverBase, sized, type Item, type PlaybackAnswer, type Show, type StreamWork } from '../api'
import { holdPicture, partReady } from './handover'
import { IconBack, IconClose, IconDevices, IconExpand, IconMini, IconNext, IconPause, IconPlay, IconRefresh, IconRemote, IconUsers } from '../icons'
import { browserCapabilities } from './capabilities'
import PlayInfoPanel from './PlayInfoPanel'
import { toast } from '../state'
import { usePlayerChrome } from './chrome'
import PickIntroBar from './PickIntroBar'
import { skipAt, type Markers } from './markers'
import AutoSkip from './AutoSkip'
import ContentFilters from './ContentFilters'
import { editorAllowed } from '../wittyinfo/desktopOnly'
import { useApp } from '../state'
import { Controls, useCompactBar, useVideoState } from './Controls'
import { useMedia } from '../shell/useNav'
import { haveHls, toggleFullscreen, useIdle, useSource, type NetNote } from './hooks'
import { SKIP_SECONDS, cueLift } from './gestures'
import { usePictureTaps } from './pictureTaps'
import SkipMark from './SkipMark'
import { useBackLayer } from './useBackLayer'
import { useMediaSession } from './mediaSession'
import { deviceStreaming, mayBeRobust, measureSpeed, rememberSpeed, setDeviceStreaming, type DeviceStreaming } from './streaming'
import Hls from 'hls.js'
import Remote, { RemoteBar, RemoteSheet, useSheetLayout, type RemoteKey } from './Remote'
import { barAllowed, keyWorks, remoteLabel, remoteNote, videoForm } from './remoteKeys'
import TrackPicker from './TrackPicker'
import ViewSettings from './ViewSettings'
import { useViewPrefs } from './viewPrefs'
import { getTvMode } from '../tvmode/mode'
import { registerPlayer, reportSoon, type RemoteCommand, type RemoteState } from '../remote/device'
import { currentParty, usePartySync } from '../remote/party'
import PartyNote from '../remote/PartyNote'
import { useRemoteAllowed } from '../remote/allowed'
import { setSpeed, setSpeedCap } from './speed'
import { lowerHeight, sustainableRate, times, tooSlow, type Pace } from './pace'
import { classifyPlayError } from './errors'
import QualityMenu, { StreamInfo } from './QualityMenu'
import { describe, deviceChoice, here, noteAway, setDeviceDefault, setShowStreamInfo, showStreamInfo, sizeName, streamLines } from './quality'
import { announce } from '../a11y'
import { t, tk, tn, tx, bidi } from '../i18n'
import { trackLang } from './trackLang'
import { ownPageTitle } from '../theme'

// Opened from the player's top bar, and not before.
const PlayOn = lazy(() => import('../remote/PlayOn'))
const InfoPanel = lazy(() => import('../wittyinfo/PlayerPanel'))
// The watch party's panel is part of the player, so that it shows in full screen too.
const PartyPanel = lazy(() => import('../remote/PartyPanel'))

haveHls(Hls)

const MODE_WORDS: Record<string, string> = { direct: tk('Direct play'), remux: tk('Rewrapped'), transcode: tk('Transcoding') }

// A track's own name, unless it only repeats its language ("English" under "English").
// The title is checked against the language's English name and its name in the app's language.
const ownName = (tr: { language: string; title?: string }) => {
  const own = tr.title?.trim().toLowerCase()
  return own && own !== langName(tr.language).toLowerCase() && own !== trackLang(tr.language).toLowerCase() ? tr.title : undefined
}
// Sound as people say it, not a number of channels.
const channelWords = (n?: number) => (!n ? '' : n === 1 ? t('Mono') : n === 2 ? t('Stereo') : n === 6 ? '5.1' : n === 8 ? '7.1' : tn('{count} channel', '{count} channels', n))
// What kind of subtitles, in words rather than a format's code name (SUBRIP, HDMV_PGS_SUBTITLE).
const subKind = (codec?: string) => {
  const c = (codec || '').toLowerCase()
  if (c === 'ass' || c === 'ssa') return t('Styled text')
  if (/pgs|dvd_?sub|dvb_?sub|vobsub|xsub/.test(c)) return t('Pictures')
  return c ? t('Text') : undefined
}

export default function VideoPlayer({ item, startAt }: { item: Item; startAt: number | null }) {
  const nav = useNavigate()
  const chrome = usePlayerChrome()
  // A list being played through carries on with its next item.
  const search = new URLSearchParams(useLocation().search)
  const listId = search.get('collection')
  // Choosing where the intro ends, from the edit dialog.
  const pickIntro = search.get('pickIntro')
  // Scenes and skips (a .wittyinfo), edited beside the picture: from the player's menu, or
  // from the editor's Preview (?wittyinfo=1). Administrators only, as the editor is.
  const { user } = useApp()
  // Not in TV mode: editing is on desktop only (wittyinfo/desktopOnly.ts).
  const [editInfo, setEditInfo] = useState(search.get('wittyinfo') === '1' && editorAllowed())
  const nextHref = `/play/${item.nextId}${listId ? `?collection=${encodeURIComponent(listId)}` : ''}`
  const mini = chrome.mini
  const view = useViewPrefs(item.id)
  const prefs = view.prefs
  // A phone or tablet: the picture first, the rest in the Options sheet (Controls' compact bar).
  const compact = useCompactBar(prefs.controls)
  // A phone, a tablet or a TV: the scenes panel covers the picture there, so the film waits while it's open.
  const touchOrTv = useMedia('(pointer: coarse)') || getTvMode()
  const [settingsOpen, setSettingsOpen] = useState(false)
  const [picker, setPicker] = useState<'audio' | 'subtitle' | null>(null)
  const closePicker = useCallback(() => setPicker(null), [])
  // The window is named after what plays (a show's episode with its show), not the server, while the player is full size.
  const windowTitle = mini ? '' : item.showTitle ? `${item.showTitle} · ${item.title}` : item.title
  useEffect(() => { ownPageTitle(windowTitle); return () => ownPageTitle('') }, [windowTitle])
  const video = useRef<HTMLVideoElement | null>(null)
  const root = useIdle(prefs.hideAfter * 1000, [mini], { tapShows: true })
  const [info, setInfo] = useState<PlaybackAnswer | null>(null)
  const [infoOpen, setInfoOpen] = useState(false)
  const [qualityOpen, setQualityOpen] = useState(false)
  const [statsOn, setStatsOn] = useState(showStreamInfo)
  // What has been asked of the server. Each change is a new request. A subtitle the
  // player draws itself changes with none: that's sub, which starts as the server's
  // choice. restartAt: a rewrapped stream only exists from where it started, so going
  // past what's been made asks for a new one, starting there.
  // reopen counts fresh requests for the same thing at the same place: a robust stream
  // that couldn't go on (the connection was gone, or the server forgot the stream).
  // Another device that started this here may have named a sound track and subtitles.
  // quality: the viewer's choice in the quality menu (player/quality.ts); left out, this device's default.
  const [want, setWant] = useState<{ audio?: number; burn?: { index: number; styled: boolean } | null; video?: number; flat3d?: boolean; restartAt?: number; convert?: boolean; reopen?: number; quality?: string }>(() => {
    const a = search.get('audio')
    return a != null && Number.isInteger(Number(a)) ? { audio: Number(a) } : {}
  })
  // What a robust stream's player did: shown for a moment, and listed in the information panel.
  const [note, setNote] = useState<NetNote | null>(null)
  const [netLog, setNetLog] = useState<string[]>([])
  const [streamPref, setStreamPref] = useState<DeviceStreaming>(deviceStreaming)
  const [sub, setSub] = useState<number | null>(() => {
    const t = search.get('subtitle')
    return t == null ? null : t === 'off' ? -1 : Number.isInteger(Number(t)) ? Number(t) : null
  })
  const [sendTo, setSendTo] = useState<'device' | 'party' | null>(null)
  const may = useRemoteAllowed() // either can be turned off for a profile
  // Open at once for whoever has just started a party here: its code is what they need next.
  const [partyOpen, setPartyOpen] = useState(() => { const r = currentParty(); return !!r && r.members.length === 1 && r.state.itemId === item.id })
  const audio = want.audio ?? info?.audioIndex ?? 0
  const burn = want.burn
  const flat3d = !!want.flat3d
  const [err, setErr] = useState('')
  const errCode = useRef<number | undefined>(undefined)
  const [needClick, setNeedClick] = useState(false)
  const pendingSeek = useRef<number | null>(startAt ?? item.progress?.resumeSec ?? 0)
  const st = useVideoState(video)
  const offset = info?.timeOffsetSec || 0
  const now = st.time + offset
  // A copy of a disc's film gets that disc's remote. On a phone, and in the mini player, the
  // remote is a sheet, opened each time it's wanted rather than remembered.
  const form = videoForm(item)
  const copy = form !== 'video'
  const sheetLayout = useSheetLayout()
  const [sheetOpen, setSheetOpen] = useState(false)
  useEffect(() => setSheetOpen(false), [mini])
  const remoteOn = sheetLayout || mini ? sheetOpen : prefs.remote
  const setRemoteOn = (on: boolean) => { if (sheetLayout || mini) setSheetOpen(on); else view.update({ remote: on }, view.scope) }
  const [upNext, setUpNext] = useState<number | null>(null)
  const [next, setNext] = useState<{ item: Item; show?: Show | null; recommended: boolean } | null>(null)
  const [nextDismissed, setNextDismissed] = useState(false)
  const [ended, setEnded] = useState(false)
  const inParty = useRef(false)

  // "Watch next": the next episode of this show, or (end of a show / a
  // movie) a recommendation, loaded once the credits are near.
  const nearEnd = (info?.durationSec || item.runtimeSec || 0) > 0 && now >= (info?.durationSec || item.runtimeSec) - Math.min(30, (info?.durationSec || item.runtimeSec) * 0.15)
  useEffect(() => {
    if ((!nearEnd && !ended) || next) return
    if (item.nextId) api.get<Item>(`/items/${item.nextId}`).then((it) => setNext({ item: it, recommended: false })).catch(() => {})
    else api.get<{ item: Item | null; show: Show | null }>(`/items/${item.id}/recommend`).then((r) => { if (r.item) setNext({ item: r.item, show: r.show, recommended: true }) }).catch(() => {})
  }, [nearEnd, ended, next, item.id, item.nextId])

  // Episodes: count down into the next one when this one ends.
  useEffect(() => {
    const v = video.current
    if (!v) return
    // In a watch party the room decides what comes next, for everyone at once.
    const onEnded = () => { setEnded(true); if (item.nextId && !inParty.current) setUpNext(8) }
    v.addEventListener('ended', onEnded)
    return () => v.removeEventListener('ended', onEnded)
  }, [item.nextId])
  useEffect(() => {
    if (upNext == null || nextDismissed || mini) return
    if (upNext <= 0) { nav(nextHref, { replace: true }); return }
    const t = setTimeout(() => setUpNext(upNext - 1), 1000)
    return () => clearTimeout(t)
  }, [upNext, item.nextId, nav, nextDismissed, mini])

  // What can be skipped, from every source the server knows (set by hand, a file beside the
  // video, chapter names, found by comparing episodes, the show's own intro). Until that
  // answers, and if it doesn't, the item's own intro.
  const [markers, setMarkers] = useState<Markers | null>(null)
  // markersAgain: asked again after the editor saved. draftMarkers: the editor's parts as they
  // are now, saved or not, tried in their place while it is open.
  const [markersAgain, setMarkersAgain] = useState(0)
  const [draftMarkers, setDraftMarkers] = useState<Markers | null>(null)
  useEffect(() => {
    if (!markersAgain) setMarkers(null)
    const stop = new AbortController()
    api.get<Markers>(`/media/${item.id}/markers`, stop.signal).then(setMarkers).catch(() => {})
    return () => stop.abort()
  }, [item.id, markersAgain])
  const ownIntro: Markers | null = item.introEnd != null ? { intro: { startSec: item.introStart || 0, endSec: item.introEnd } } : null
  const inForce = (editInfo && draftMarkers) || markers || ownIntro
  const skip = skipAt(inForce, now, item.runtimeSec || 0)

  // What the server is asked for: the request's body for what is wanted (w), from start seconds.
  const playbackBody = (start: number, w: typeof want): Record<string, unknown> => {
    const body: Record<string, unknown> = { profile: 'web', capabilities: browserCapabilities(), startSec: start, flatten3d: !!w.flat3d }
    if (w.audio != null) body.audio = w.audio
    if (w.burn) { body.subtitle = w.burn.index; body.burnSubtitle = w.burn.styled } else if (sub != null) body.subtitle = sub
    if (w.video != null) body.video = w.video
    if (w.convert) body.forceTranscode = true
    body.quality = (w.quality ?? deviceChoice()) || 'auto'
    // A stream made for this speed from its start (a player at 2× uses what was made ahead twice as fast).
    const rate = video.current?.playbackRate
    if (rate && rate !== 1) body.rate = rate
    const device = deviceStreaming()
    if (device !== 'auto') body.streaming = device
    return body
  }
  // A stream already asked for and made ready (handOver): put in place as it is, with no new request.
  const prepared = useRef<PlaybackAnswer | null>(null)

  useEffect(() => {
    if (prepared.current) {
      const a = prepared.current
      prepared.current = null
      setInfo(a)
      return
    }
    setInfo(null)
    let current = true
    let retry = 0
    const start = want.restartAt ?? pendingSeek.current
    const body = playbackBody(start ?? 0, want)
    // A robust stream starts at a rate chosen from what this connection carries.
    const ask = async (wait: number): Promise<void> => {
      if (await mayBeRobust()) body.measuredKbps = await measureSpeed()
      try {
        const a = await api.post<PlaybackAnswer>(`/items/${item.id}/playback`, body)
        if (!current) return
        setInfo(a)
        noteAway(a.quality?.away)
        if (want.reopen) setNote((n) => (n?.kind === 'lost' ? { kind: 'back', text: t('Reconnected, at the same place.') } : n))
        setSub((s) => (s == null ? a.subtitleIndex : s))
        // A stream starts where it was asked to; a file or a full stream seeks once open.
        pendingSeek.current = a.seek === 'restart' ? null : (a.startAtSec || null)
      } catch (e) {
        if (!current) return
        // Picking up after a dropped connection: keep asking, waiting longer each time, rather
        // than stop with an error the moment the connection is still away.
        if (want.reopen && !(e instanceof ApiError && e.status >= 400 && e.status < 500)) {
          setNote({ kind: 'lost', text: t('Connection lost. Trying again…') })
          retry = window.setTimeout(() => { ask(Math.min(wait * 2, 8000)) }, wait)
          return
        }
        setErr((e as Error).message)
      }
    }
    ask(1000)
    return () => { current = false; clearTimeout(retry) }
  }, [item.id, want]) // eslint-disable-line react-hooks/exhaustive-deps

  // Subtitles the player draws: the chosen track, with its cues in the player's time.
  const burned = info?.subtitleDelivery === 'burn'
  const shownSub = info && sub != null && sub >= 0 && !burned ? info.subtitles.find((s) => s.index === sub) : undefined
  const subUrl = shownSub?.url || ''
  useEffect(() => {
    const v = video.current
    if (!v || !subUrl) return
    // Fetched and handed over as a local file: a <track> can't send a sign-in, and an app
    // whose page isn't on the server's own address couldn't load one directly at all.
    let stopped = false
    let track: HTMLTrackElement | null = null
    let local = ''
    let watch: MutationObserver | null = null
    let unwatch = () => {}
    fetch(mediaUrl(subUrl)).then((r) => { if (!r.ok) throw new Error(String(r.status)); return r.text() }).then((vtt) => {
      if (stopped) return
      local = URL.createObjectURL(new Blob([vtt], { type: 'text/vtt' }))
      track = document.createElement('track')
      track.kind = 'subtitles'
      track.src = local
      track.srclang = shownSub?.language?.slice(0, 2) || 'und'
      track.label = shownSub?.title || (shownSub?.language ? trackLang(shownSub.language) : '') || shownSub?.languageName || t('Subtitles')
      track.default = true
      v.appendChild(track)
      track.track.mode = 'showing'
      // Clear of the controls, which sit over the bottom of the picture: three lines up, and higher while a phone's
      // taller bar shows (gestures.ts, cueLift). Only cues that left their place to the player are moved.
      const tr = track
      const ours = new Set<VTTCue>()
      const place = () => {
        const el = root.current
        const bar = el?.querySelector<HTMLElement>('.bottom')
        const linePx = Math.min(36, Math.max(16, window.innerHeight * 0.032)) * 1.3
        const lift = cueLift(!!el && !el.classList.contains('controls-hidden') && !mini, bar?.offsetHeight || 0, linePx, v.clientHeight)
        for (const cue of ours) if (cue.line !== -lift) cue.line = -lift
      }
      tr.addEventListener('load', () => { for (const c of Array.from(tr.track.cues || [])) { const cue = c as VTTCue; if (cue.line === 'auto') ours.add(cue) } place() })
      watch = new MutationObserver(place)
      if (root.current) watch.observe(root.current, { attributes: true, attributeFilter: ['class'] })
      window.addEventListener('resize', place)
      unwatch = () => { watch?.disconnect(); window.removeEventListener('resize', place) }
    }).catch(() => toast(t('These subtitles couldn’t be loaded.')))
    return () => {
      stopped = true
      unwatch()
      if (track) { track.track.mode = 'disabled'; track.remove() }
      if (local) URL.revokeObjectURL(local)
    }
  }, [subUrl]) // eslint-disable-line react-hooks/exhaustive-deps

  // Done with a stream (left the player, another audio or subtitle track):
  // the server can stop converting it now rather than after a while.
  const streamId = info?.streamId || ''
  useEffect(() => {
    if (!streamId) return
    // Closing the tab or the window unmounts nothing: the server hears of it as the page goes, so its
    // conversion stops at once rather than running on for minutes on a small machine.
    const gone = () => leaveStream(streamId)
    window.addEventListener('pagehide', gone)
    return () => { window.removeEventListener('pagehide', gone); api.del(`/hls/${streamId}`).catch(() => {}) }
  }, [streamId])

  // A conversion slower than the speed this plays at stalls every few seconds. The server first
  // goes on with a faster setting by itself; if that isn't enough, the player asks for a smaller
  // picture, at the same place, and says why. A quality the viewer chose themself is kept, and
  // the player says what would play smoothly instead (pace.ts).
  const autoQuality = useRef<string | null>(null)
  // A speed cap belongs to the film it was found for: a new one starts without it.
  useEffect(() => { const v = video.current; if (v) setSpeedCap(v, null) }, [item.id]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (!streamId || info?.decision !== 'transcode') return
    let behind = 0
    let told = false
    let busy = false
    const say = (n: NetNote) => { setNote(n); setNetLog((l) => [...l.slice(-7), n.text]) }
    const look = async () => {
      const v = video.current
      if (busy || !v || v.paused) return
      busy = true
      try {
        const p = (await api.get<StreamWork & { pace?: Pace }>(`/hls/${streamId}/work`)).pace || null
        behind = p && !p.keepingUp && p.speed ? behind + 1 : 0
        const height = info.output?.height || 0
        const chosen = want.quality != null && want.quality !== 'auto' && want.quality !== autoQuality.current
        const what = tooSlow(p, behind, height, chosen)
        if (what === 'lower' && p) {
          const to = lowerHeight(height)
          autoQuality.current = 'h' + to
          say({ kind: 'down', text: t('This server converts this video at {speed}, slower than the {rate} it plays at, so it goes on at {height}p.', { speed: times(p.speed), rate: times(p.rate), height: to }) })
          void handOver({ quality: autoQuality.current })
        } else if (what === 'slower' && p && v) {
          // Even the smaller picture can't keep up at this speed: the fastest speed it can, and no faster in the menu.
          const to = sustainableRate(p.speed, p.rate)
          setSpeedCap(v, to)
          setSpeed(v, to)
          behind = 0
          say({ kind: 'down', text: t('This server can’t keep up at {rate} for this video, so it plays at {to}.', { rate: times(p.rate), to: times(to) }) })
        } else if (what === 'tell' && p && !told) {
          told = true
          say({ kind: 'stall', text: t('This server converts this video at {speed}, slower than the {rate} it plays at, so it will stop now and then to catch up. A lower speed or quality plays smoothly.', { speed: times(p.speed), rate: times(p.rate) }) })
        }
      } catch { /* the next look */ }
      busy = false
    }
    const id = window.setInterval(look, 5000)
    return () => clearInterval(id)
  }, [streamId, info]) // eslint-disable-line react-hooks/exhaustive-deps

  // A file, or a full stream with its whole length listed ahead, seeks anywhere. A
  // rewrapped stream seeks within what has been made so far, and otherwise starts anew.
  const rawSeek = useCallback((t: number) => {
    const v = video.current
    if (!v) return
    const to = Math.max(0, Math.min(t, (info?.durationSec || v.duration || t)))
    if (info?.seek !== 'restart') { v.currentTime = to; return }
    const local = to - offset
    let made = 0
    try { if (v.seekable.length) made = v.seekable.end(v.seekable.length - 1) } catch { /* not open yet */ }
    if (local >= 0 && local <= made - 1) { v.currentTime = local; return }
    setWant((w) => ({ ...w, restartAt: to }))
  }, [info, offset])

  // A watch party playing this: the room says where the picture is, and a seek here is a
  // seek for everyone (docs/SYNCPLAY.md). Otherwise seeking is this player's own business.
  const party = usePartySync(video, item.id, { seek: rawSeek, offset: () => offset, loaded: () => !!info, blocked: () => setNeedClick(true), cheapSeek: () => info?.seek !== 'restart', duration: () => info?.durationSec || item.runtimeSec || 0 })
  inParty.current = party.active
  // What comes next: the party's queue while in one (for everyone at once), else the next episode.
  const hasNext = party.active ? party.hasNext : !!item.nextId
  const goNext = (replace = false) => { if (party.active) party.next(); else nav(nextHref, replace ? { replace: true } : undefined) }
  const seek = useCallback((t: number) => { if (party.active) party.seek(t); else rawSeek(t) }, [party.active, rawSeek]) // eslint-disable-line react-hooks/exhaustive-deps

  // Robust streams: the player says what it did, and a stream that can't go on is asked
  // for again at the same place. A file that stalled is asked for as a steadier stream.
  const robust = info?.streaming?.mode === 'robust' ? info.streaming.player : null
  const lastNote = useRef<NetNote['kind'] | null>(null)
  const onNote = useCallback((n: NetNote) => {
    lastNote.current = n.kind
    setNote(n)
    if (n.kind !== 'lost') setNetLog((l) => [...l.slice(-7), n.text])
  }, [])
  useEffect(() => {
    if (!note || note.kind === 'lost') return
    const t = setTimeout(() => setNote(null), 6000)
    return () => clearTimeout(t)
  }, [note])
  const hlsRef = useSource(video, info?.url || null, {
    startAt: () => pendingSeek.current,
    growing: info?.seek === 'restart',
    robust, measuredKbps: info?.streaming?.measuredKbps, startHeight: info?.streaming?.ladder?.[0]?.height, onNote,
    onReopen: (at) => {
      const est = hlsRef.current?.bandwidthEstimate
      if (est) rememberSpeed(est / 1000) // what the connection was doing, for the new stream's start
      pendingSeek.current = at + offset
      const steadier = lastNote.current === 'stall' && info?.decision !== 'transcode'
      setWant((w) => ({ ...w, restartAt: undefined, reopen: (w.reopen || 0) + 1, convert: w.convert || steadier }))
    },
    onReady: () => {
      const v = video.current
      if (!v) return
      if (pendingSeek.current && pendingSeek.current > 0 && Math.abs(v.currentTime - pendingSeek.current) > 1) { v.currentTime = pendingSeek.current }
      pendingSeek.current = null
      // In a watch party the room says when to start; see usePartySync.
      if (!inParty.current) v.play().catch(() => setNeedClick(true))
    },
    onError: (m) => { if (!convertInstead()) setErr(m) },
  })

  // Browsers sometimes say they can play what they then can't, or find a file's codecs
  // aren't what its first bytes suggested. Rather than an error, it's converted, once.
  const convertInstead = () => {
    if (want.convert || !info || info.decision === 'transcode') return false
    const v = video.current
    pendingSeek.current = v ? v.currentTime + offset : 0
    setErr('')
    setWant((w) => ({ ...w, restartAt: undefined, convert: true }))
    return true
  }
  useEffect(() => {
    const v = video.current
    if (!v) return
    const onFail = () => {
      if (robust && v.error?.code === MediaError.MEDIA_ERR_NETWORK) return // asked for again at the same place (useSource)
      if (v.error && !convertInstead()) { errCode.current = v.error.code; setErr(v.error.message || t('This file can’t be played here.')) }
    }
    v.addEventListener('error', onFail)
    return () => v.removeEventListener('error', onFail)
  })

  // Play was refused (no press yet), then the picture started anyway (a press on the bar, a new stream): the big
  // Play button goes, rather than sit over a film that is playing.
  useEffect(() => {
    const v = video.current
    if (!v || !needClick) return
    const gone = () => setNeedClick(false)
    v.addEventListener('playing', gone)
    return () => v.removeEventListener('playing', gone)
  }, [needClick])

  // Progress reporting.
  useEffect(() => {
    const send = () => {
      const v = video.current
      if (!v || !info || v.currentTime + (info.timeOffsetSec || 0) < 5) return
      api.post(`/items/${item.id}/progress`, { positionSec: v.currentTime + (info.timeOffsetSec || 0), durationSec: info.durationSec || v.duration }).catch(() => {})
    }
    const t = setInterval(send, 10000)
    window.addEventListener('beforeunload', send)
    return () => { clearInterval(t); window.removeEventListener('beforeunload', send); send() }
  }, [item.id, info])

  // The picture has the arrow keys until the viewer goes to the controls.
  useEffect(() => { if (!mini) root.current?.focus({ preventScroll: true }) }, [mini, root])

  // Down from the picture on a TV: the timeline (or, with none, the first control of the bar) takes the focus.
  const intoBar = () => {
    const bar = root.current?.querySelector('.bottom')
    const to = bar?.querySelector<HTMLElement>('.seek[tabindex]') || bar?.querySelector<HTMLElement>('button:not([disabled])')
    to?.focus({ preventScroll: true })
  }
  // Keyboard and TV remotes (not while minimized: the app owns the keys then).
  useEffect(() => {
    if (mini) return
    const onKey = (e: KeyboardEvent) => {
      const v = video.current
      if (!v || picker || settingsOpen || infoOpen || qualityOpen) return
      if (document.querySelector('.modal-backdrop, .scene-panel, .party-panel, .player .popover, .psheet-backdrop, .wi-player-panel')) return // a window over the player has the keys
      const tag = (e.target as HTMLElement)?.tagName
      if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return
      // Space and Enter on a focused button press that button (Subtitles, Next…), as anywhere else; on the picture they play or pause.
      if ((e.key === ' ' || e.key === 'Enter') && (e.target as HTMLElement)?.closest?.('button, a, [role="button"]')) return
      if (e.key.startsWith('Arrow') && (e.target as HTMLElement)?.closest?.('.bottom, .top, .remote, .watch-next')) return
      switch (e.key) {
        case ' ': case 'k': case 'MediaPlayPause': e.preventDefault(); v.paused ? v.play() : v.pause(); break
        case 'ArrowRight': case 'l': seek(v.currentTime + offset + 10); break
        case 'ArrowLeft': case 'j': seek(v.currentTime + offset - 10); break
        // A TV has a volume of its own on its remote: there Up only brings the controls back (any key does) and Down
        // goes down into them, at the timeline, as a TV app does. A computer keeps Up and Down for volume.
        case 'ArrowUp': if (getTvMode()) { e.preventDefault(); break } v.volume = Math.min(1, v.volume + 0.1); break
        case 'ArrowDown': if (getTvMode()) { e.preventDefault(); intoBar(); break } v.volume = Math.max(0, v.volume - 0.1); break
        case 'f': toggleFullscreen(root.current); break
        case 'm': v.muted = !v.muted; break
        case 'r': setRemoteOn(!remoteOn); break
        case 'i': setInfoOpen((o) => !o); break
        case 'q': if (info?.quality) setQualityOpen((o) => !o); break
        case 'n': case 'MediaTrackNext': if (copy) onRemote('next'); break
        case 'p': case 'MediaTrackPrevious': if (copy) onRemote('prev'); break
        // Back leaves the player. In TV mode that stops it, as a TV app does; otherwise it carries on in the corner.
        case 'Escape': case 'GoBack': case 'BrowserBack': if (!document.fullscreenElement) { e.preventDefault(); if (getTvMode()) chrome.close(); else chrome.minimize() } break
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  })

  // A new request that keeps the place: a change of track shouldn't lose it.
  const ask = (change: Partial<typeof want>) => {
    const v = video.current
    pendingSeek.current = v ? v.currentTime + offset : 0
    setWant((w) => ({ ...w, restartAt: undefined, ...change }))
  }
  // A step down to a smaller picture with no black screen (player/handover.ts): the smaller stream is
  // asked for from a moment ahead, which stops this one's conversion on the server at once (one at a
  // time for a viewer); this one plays on from what it holds, and the player moves once the new one's
  // first part is made, with the last picture held over the change. Anything amiss: a plain change.
  const handing = useRef(false)
  const handOver = async (change: Partial<typeof want>) => {
    const v = video.current
    if (!v || !info || info.decision !== 'transcode' || info.seek === 'restart' || handing.current) { ask(change); return }
    handing.current = true
    const w = { ...want, restartAt: undefined, ...change }
    const from = v.currentTime + offset + 2
    try {
      hlsRef.current?.stopLoad()
      const a = await api.post<PlaybackAnswer>(`/items/${item.id}/playback`, playbackBody(from, w))
      const tok = getToken()
      await partReady(a.url.startsWith('http') ? a.url : serverBase() + a.url, from, tok ? { Authorization: 'Bearer ' + tok } : {})
      // What this stream still holds plays on, up to where the new one starts.
      for (let i = 0; i < 40 && v.currentTime + offset < from - 0.3 && v.readyState >= 3 && !v.paused; i++) await new Promise((d) => setTimeout(d, 250))
      holdPicture(v)
      pendingSeek.current = Math.max(v.currentTime + offset, from)
      prepared.current = a
      setWant(w)
    } catch (e) {
      console.warn('step down: moving without the handover', e)
      hlsRef.current?.startLoad()
      ask(change)
    } finally {
      handing.current = false
    }
  }
  // Styled copies of a subtitle sit in the list as its number plus this.
  const STYLED = 10000
  const switchTrack = (kind: 'audio' | 'sub', id: number) => {
    if (kind === 'audio') { ask({ audio: id }); return }
    if (id >= STYLED) { setSub(id - STYLED); ask({ burn: { index: id - STYLED, styled: true } }); return }
    const delivery = info?.subtitles.find((s) => s.index === id)?.delivery
    setSub(id)
    if (id >= 0 && (delivery === 'burn' || !delivery)) { ask({ burn: { index: id, styled: false } }); return }
    // Text the player draws. A stream that had one drawn in goes back to none.
    if (burned) ask({ burn: null })
  }
  const duration = info?.durationSec || item.runtimeSec || 0
  const chapters = info?.chapters?.map((c) => c.start) || []
  // A picture of each scene, a few seconds in (a scene's first frame is often black), from the file itself.
  const sceneThumb = chapters.length > 1 && item.kind === 'video' ? (i: number) => {
    const from = chapters[i], to = chapters[i + 1] ?? duration
    // A quarter of the way in, between 2 and 20 seconds: past a fade from black or a studio's logo, still this scene.
    return mediaUrl(`/api/items/${item.id}/scene/${Math.floor(from + Math.min(20, Math.max(2, (to - from) / 4)))}`)
  } : undefined
  // A copy of a disc steps through its chapters, as the disc would. At the last one, next goes
  // on to the next episode, if there is one.
  const chapterStep = copy && chapters.length > 1
  const stepChapter = (dir: 1 | -1) => {
    const v = video.current
    if (!v) return
    const t = v.currentTime + offset
    const cur = Math.max(0, chapters.filter((c) => c <= t + 1).length - 1)
    if (dir === -1) { seek(t - chapters[cur] > 3 || cur === 0 ? chapters[cur] : chapters[cur - 1]); return }
    if (cur < chapters.length - 1) seek(chapters[cur + 1])
    else if (hasNext) goNext()
  }
  // The same remote as for discs. What a key does without a disc's program is in remoteKeys.ts.
  const onRemote = (k: RemoteKey) => {
    const v = video.current
    switch (k) {
      case 'eject': chrome.close(); break
      case 'audio': if ((info?.audio.length || 0) > 1) setPicker('audio'); break
      case 'subtitle': if (info?.subtitles.length) setPicker('subtitle'); break
      case 'prev': if (chapterStep) stepChapter(-1); else if (v) seek(v.currentTime + offset - 60); break
      case 'rew': if (v) seek(v.currentTime + offset - 10); break
      case 'ff': if (v) seek(v.currentTime + offset + 30); break
      case 'next': if (chapterStep) stepChapter(1); else if (hasNext) goNext(); else if (v) seek(v.currentTime + offset + 60); break
      case 'play': v?.play().catch(() => {}); break
      case 'pause': v?.pause(); break
      case 'stop': if (v) { v.pause(); seek(0) } break
      default:
        if (k.startsWith('digit') && keyWorks(form, k, remoteState)) seek(chapters[Number(k.slice(5)) - 1])
    }
  }
  const remoteState = { audio: info?.audio.length, subtitles: info?.subtitles.length, chapters: chapters.length }
  const remoteEnabled = (k: RemoteKey) => keyWorks(form, k, remoteState)
  const keysNote = remoteNote(form, remoteState)
  const label = remoteLabel(form)
  const subtitle = [item.showTitle, episodeLabel(item)].filter(Boolean).map(bidi).join(' · ')
  // The chip on the bar: the picture's size as a person says it (4K, 1080p), from the stream being played.
  const vid = info?.videos?.find((x) => x.index === info.videoIndex) || info?.videos?.[0]
  // What plays now, as the player sees it (a converted stream is smaller than the file), else the file's.
  const picH = video.current?.videoHeight || vid?.height || 0
  const picW = video.current?.videoHeight ? video.current.videoWidth : vid?.width || 0
  const quality = sizeName(picH, picW)
  const stepPrev = () => { if (chapters.length > 1) stepChapter(-1); else seek(0) }
  // A new size or rate: asked for at the same place, and remembered on this device for where it is.
  const chooseQuality = (choice: string) => {
    setQualityOpen(false)
    setDeviceDefault(here(), choice)
    announce(t('Quality: {quality}', { quality: describe(choice, info?.quality?.presets || []) }))
    if (info?.quality?.asked !== choice) ask({ quality: choice, convert: false })
  }
  // Stream information: what the player sees now, with what the server said it sends.
  // While it shows, what converts the stream (GPU or CPU) is asked again, as a stream steps
  // down to the processor if the graphics chip fails it.
  const [, tick] = useState(0)
  const [work, setWork] = useState<StreamWork | null>(null)
  useEffect(() => {
    setWork(null)
    if (!statsOn) return
    const sid = info?.decision === 'transcode' ? info.streamId : ''
    const ask = () => { if (sid) api.get<StreamWork>(`/hls/${sid}/work`).then(setWork).catch(() => {}) }
    ask()
    const timer = setInterval(() => { tick((n) => n + 1); ask() }, 2000)
    return () => clearInterval(timer)
  }, [statsOn, info?.streamId, info?.decision])
  const statLines = statsOn && info ? streamLines(info.decision, info.output && { ...info.output, work: work || info.output.work }, {
    width: video.current?.videoWidth || 0, height: video.current?.videoHeight || 0,
    // A robust stream's rung, which the player picks as it goes; otherwise what the server said.
    kbps: (() => { const h = hlsRef.current; const l = info.streaming?.ladder && h && h.currentLevel >= 0 ? h.levels[h.currentLevel] : null; return l?.bitrate ? Math.round(l.bitrate / 1000) : 0 })(),
  }) : []
  const trackLabel = (tr: { language: string; title?: string }) => [trackLang(tr.language), tr.title].filter(Boolean).map(bidi).join(' · ')
  const togglePlay = () => { const v = video.current; if (v && !needClick) v.paused ? v.play().catch(() => {}) : v.pause() }
  // What a press on the picture does is one rule for every player (gestures.ts): a finger's tap shows the controls, or
  // hides them if they're up, and never pauses; a mouse click plays and pauses. A finger's double tap on the left or
  // right third skips back or on and leaves a mark; a mouse's double click is full screen.
  const taps = usePictureTaps(root, video, { togglePlay, bar: !mini, onSkip: mini ? undefined : (dir) => { const v = video.current; if (v) seek(v.currentTime + offset + dir * SKIP_SECONDS) } })
  const onPictureTwice = (e: React.MouseEvent) => {
    if (mini) { chrome.expand(); return }
    taps.twice(() => toggleFullscreen(root.current))(e)
  }
  // Back closes what is open over the picture before it leaves the player (backLayers.ts).
  useBackLayer(!mini && (qualityOpen || !!picker || settingsOpen || infoOpen), () => {
    if (picker) setPicker(null); else if (qualityOpen) setQualityOpen(false); else if (infoOpen) setInfoOpen(false); else setSettingsOpen(false)
  })
  // The lock screen and a headset's buttons: the title and its picture, play and pause, the skips, the next episode.
  useMediaSession(video, {
    title: item.title, line: subtitle || (item.year ? String(item.year) : ''),
    artwork: item.poster ? [256, 512].map((w) => ({ src: sized(posterUrl(item), w), size: w })) : [],
    position: () => (video.current?.currentTime || 0) + offset, duration, seekTo: seek,
    seekBy: (sec) => { const v = video.current; if (v) seek(v.currentTime + offset + sec) },
    next: hasNext && (!party.active || party.room?.canControl) ? () => goNext(true) : null,
  })

  // Another device controlling this one (docs/REMOTE-PROTOCOL.md): what it may ask of this
  // player, and what this player says it is doing. Track ids are the playback answer's own.
  const remote = useRef<{ command: (c: RemoteCommand) => void; state: () => RemoteState } | null>(null)
  remote.current = {
    command: (c) => {
      const v = video.current
      if (!v) throw new Error(t('The player isn’t ready yet.'))
      switch (c.type) {
        case 'pause': v.pause(); break
        case 'resume': v.play().catch(() => {}); break
        case 'stop': chrome.close(); break
        case 'seek': seek(c.positionSec != null ? c.positionSec : v.currentTime + offset + (c.bySec || 0)); break
        case 'volume': v.volume = Math.max(0, Math.min(1, c.level ?? v.volume)); break
        case 'mute': v.muted = !!c.muted; break
        case 'rate': setSpeed(v, c.rate || 1); break
        // In a queue from another device, what follows is the queue's next entry (remote/videoQueue.ts).
        case 'next': if (!hasNext) throw new Error(t('Nothing comes after this.')); goNext(true); break
        case 'previous': seek(0); break
        case 'audio': {
          const id = Number(c.audio)
          if (!info?.audio.some((a) => a.index === id)) throw new Error(t('That sound track isn’t on this title.'))
          switchTrack('audio', id)
          break
        }
        case 'subtitle': {
          const id = c.subtitle === 'off' ? -1 : Number(c.subtitle)
          if (id >= 0 && !info?.subtitles.some((x) => x.index === id)) throw new Error(t('Those subtitles aren’t on this title.'))
          switchTrack('sub', id)
          break
        }
        default: throw new Error(t('This device can’t do that.'))
      }
    },
    state: () => {
      const v = video.current
      return {
        status: !v || !info ? 'buffering' : v.paused ? 'paused' : st.waiting ? 'buffering' : 'playing',
        itemId: item.id, positionSec: v ? v.currentTime + offset : 0, durationSec: duration, rate: v?.playbackRate || 1, volume: v?.volume, muted: v?.muted,
        audio: String(audio), subtitle: sub == null || sub < 0 ? 'off' : String(sub),
        audioTracks: info?.audio.map((a) => ({ id: String(a.index), label: trackLabel(a), lang: a.language })),
        subtitleTracks: info?.subtitles.map((x) => ({ id: String(x.index), label: trackLabel(x), lang: x.language })),
        screen: 'player',
      }
    },
  }
  useEffect(() => {
    const v = video.current
    const done = registerPlayer({ kind: 'video', itemId: item.id, command: (c) => remote.current!.command(c), state: () => remote.current!.state() })
    const changes = ['play', 'pause', 'seeked', 'ratechange', 'volumechange', 'ended', 'waiting', 'playing']
    changes.forEach((e) => v?.addEventListener(e, reportSoon))
    return () => { changes.forEach((e) => v?.removeEventListener(e, reportSoon)); done() }
  }, [item.id])
  useEffect(() => { reportSoon() }, [info, audio, sub])
  const openOver = (what: 'device' | 'party') => { if (document.fullscreenElement) document.exitFullscreen().catch(() => {}); setSendTo(what) }
  return (
    <>
    <div className={'player' + (mini ? ' mini' : '')} ref={root} tabIndex={-1} {...taps.root}
      onDoubleClick={onPictureTwice}>
      <div className="stage">
        <video ref={video} playsInline preload="auto" style={{ objectFit: prefs.picture === 'fill' ? 'cover' : 'contain' }} />
      </div>
      {st.waiting && !needClick && <div className="center-spinner"><div className="spinner" /></div>}
      <SkipMark mark={taps.mark} />
      {note && !mini && <div className={'net-note' + (note.kind === 'lost' ? ' lost' : '')} role="status" aria-live="polite">{tx(note.text)}</div>}
      {needClick && <div className="big-play"><button aria-label={t('Play')} onClick={(e) => { e.stopPropagation(); setNeedClick(false); video.current?.play() }}><IconPlay /></button></div>}
      <PartyNote itemId={item.id} video={video} close={chrome.close} quiet={mini} />
      {partyOpen && !mini && <Suspense fallback={null}><PartyPanel onClose={() => setPartyOpen(false)} item={{ id: item.id, title: item.title, kind: item.kind, showId: item.showId, positionSec: () => (video.current?.currentTime || 0) + offset }} /></Suspense>}
      {err && (() => {
        const pe = classifyPlayError(err, errCode.current)
        return (
          <div className={'overlay-msg kind-' + pe.kind} role="alert">
            <div className="box play-error" onClick={(e) => e.stopPropagation()}>
              <h2>{tx(pe.title)}</h2>
              <p>{tx(pe.text)}</p>
              {err !== pe.text && <details><summary>{t('What the player said')}</summary><p>{err}</p></details>}
              <div className="play-error-actions">
                {pe.again && <button className="btn primary" onClick={() => { setErr(''); errCode.current = undefined; ask(pe.convert && info?.decision !== 'transcode' ? { convert: true } : { reopen: (want.reopen || 0) + 1 }) }}>{pe.convert ? t('Play it converted') : t('Try again')}</button>}
                {!pe.again && <button className="btn primary" onClick={() => { setErr(''); setPicker('subtitle') }}>{t('Choose subtitles')}</button>}
                {info && <button className="btn" onClick={() => setInfoOpen(true)}>{t('How this is playing')}</button>}
                <button className="btn ghost" onClick={chrome.close}>{t('Back')}</button>
              </div>
            </div>
          </div>
        )
      })()}
      <ContentFilters video={video} filters={info?.info?.filters} now={now} live={!!info && st.playing && !st.waiting && !editInfo} seek={seek} />
      <AutoSkip itemId={item.id} video={video} markers={inForce} now={now} duration={item.runtimeSec || 0} live={!!info && st.playing && !st.waiting && !pickIntro && !editInfo} mini={mini}
        party={party.active ? (party.room?.canControl ? 'control' : 'follow') : 'none'} seek={seek} nextHref={item.nextId ? nextHref : null} />
      {mini ? (
        <div className="mini-bar" onClick={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()}>
          {duration > 0 && <div className="mini-progress" role="progressbar" aria-label={t('Position')} aria-valuemin={0} aria-valuemax={Math.round(duration)} aria-valuenow={Math.round(now)}><i style={{ width: Math.min(100, (now / duration) * 100) + '%' }} /></div>}
          <div className="mini-info" onClick={chrome.expand}>
            <div className="mini-title">{item.showTitle || item.title}</div>
            <div className="mini-sub">{item.showTitle ? [episodeLabel(item), item.title].filter(Boolean).map(bidi).join(' · ') : item.year}</div>
          </div>
          <div className="mini-btns">
            <button className="ibtn mini-step" onClick={() => onRemote('rew')} title={t('Back 10 seconds')} aria-label={t('Back 10 seconds')}><span aria-hidden="true">−10</span></button>
            <button className="ibtn big" onClick={togglePlay} title={st.playing ? t('Pause') : t('Play')} aria-label={st.playing ? t('Pause') : t('Play')}>{st.playing ? <IconPause /> : <IconPlay />}</button>
            {hasNext && (!party.active || party.room?.canControl) ? <button className="ibtn" onClick={() => goNext()} title={party.active ? t('Next for everyone in the party') : t('Next episode')} aria-label={party.active ? t('Next for everyone in the party') : t('Next episode')}><IconNext /></button> : <span />}
            <button className={'ibtn keep' + (remoteOn ? ' on' : '')} onClick={() => setRemoteOn(!remoteOn)} title={t('Remote')} aria-label={t('Remote')} aria-pressed={remoteOn}><IconRemote /></button>
            <button className="ibtn" onClick={chrome.expand} title={t('Full player')} aria-label={t('Full player')}><IconExpand /></button>
            <button className="ibtn" onClick={chrome.close} title={t('Stop')} aria-label={t('Stop')}><IconClose /></button>
          </div>
          {remoteOn && <RemoteSheet docked onKey={onRemote} enabled={remoteEnabled} onClose={() => setRemoteOn(false)} label={label} note={keysNote} />}
        </div>
      ) : (
        <>
          <div className="top" onClick={(e) => e.stopPropagation()}>
            <button className="ibtn" onClick={chrome.minimize} title={t('Back (keeps playing in the mini player)')}><IconBack /></button>
            <div className="grow"><h1>{item.title}</h1><div className="sub">{[subtitle || item.year, info && tx(MODE_WORDS[info.decision])].filter(Boolean).map(bidi).join(' · ')}</div></div>
            {!compact && (may.party || party.room) && <button className={'cbtn' + (party.active ? ' on' : '')} onClick={() => setPartyOpen((o) => !o)} title={t('Watch party')} aria-expanded={partyOpen} aria-haspopup="dialog" aria-label={party.room ? tn('Watch party, {count} watching', 'Watch party, {count} watching', party.room.members.length) : t('Watch party')}><IconUsers /><span className="lbl">{t('Party')}</span></button>}
            {/* In a party, Sync puts this player straight back where the room is, for anyone who has drifted or stalled. */}
            {party.active && <button className="cbtn" onClick={party.sync} title={t('Back in step with the party')} aria-label={t('Sync with the watch party')}><IconRefresh /><span className="lbl">{t('Sync')}</span></button>}
            {may.playOn && <button className="cbtn" onClick={() => openOver('device')} title={t('Play on another device')} aria-label={t('Play on another device')}><IconDevices /><span className="lbl">{t('Play on…')}</span></button>}
            {hasNext && (!party.active || party.room?.canControl) && <button className="cbtn" onClick={() => goNext(true)} title={party.active ? t('Next for everyone in the party') : t('Next episode')}><IconNext /><span className="lbl">{item.showId != null ? t('Next episode') : t('Next')}</span></button>}
            {!compact && <button className="cbtn" onClick={chrome.minimize} title={t('Mini player')} aria-label={t('Mini player')}><IconMini /><span className="lbl">{t('Mini')}</span></button>}
          </div>
          {remoteOn && (sheetLayout
            ? <RemoteSheet onKey={onRemote} enabled={remoteEnabled} onClose={() => setRemoteOn(false)} label={label} note={keysNote} />
            : barAllowed() && (prefs.remoteStyle === 'bar' || prefs.remoteStyle === 'barBelow')
              ? <RemoteBar below={prefs.remoteStyle === 'barBelow'} onKey={onRemote} enabled={remoteEnabled} disc={copy} note={keysNote} form={form} />
              : <Remote onKey={onRemote} enabled={remoteEnabled} onClose={() => setRemoteOn(false)} label={label} note={keysNote} />)}
          {skip && <button className="btn skip-intro" onClick={(e) => { e.stopPropagation(); seek(skip.to) }}>{skip.name ? t('Skip {name}', { name: skip.name }) : tx(skip.label)} ›</button>}
          {pickIntro && <PickIntroBar item={item} time={now} mode={pickIntro} />}
          {editInfo && user?.isAdmin && (
            <Suspense fallback={null}>
              <InfoPanel itemId={item.id} title={item.showTitle ? `${item.showTitle} · ${item.title}` : item.title} now={now}
                player={{ now: () => (video.current ? video.current.currentTime + offset : 0), seek, playing: () => !!video.current && !video.current.paused, play: () => { void video.current?.play().catch(() => {}) }, pause: () => video.current?.pause() }}
                onDraft={setDraftMarkers} onSaved={() => setMarkersAgain((n) => n + 1)} onClose={() => { setEditInfo(false); setDraftMarkers(null) }} />
            </Suspense>
          )}
          {next && (nearEnd || ended) && !nextDismissed && !party.active && (
            <div className="watch-next" role="region" aria-label={upNext != null ? t('Up next') : t('Watch next')} onClick={(e) => e.stopPropagation()}>
              <div className="wn-head">{next.recommended
                ? (next.show ? t('Because you watched {title}', { title: item.showTitle || item.title }) : t('You might also like'))
                : next.item.showId != null ? t('Next episode') : t('Up next')}</div>
              <div className="wn-body" onClick={() => nav(`/play/${next.item.id}`, { replace: true })}>
                <div className={'wn-thumb' + (next.item.showId != null ? ' wide' : '')}>{next.item.poster && <img src={sized(posterUrl(next.item), fitWidth(240))} alt="" />}</div>
                <div>
                  <div className="wn-title">{next.show ? next.show.title : next.item.showTitle || next.item.title}</div>
                  <div className="muted" style={{ fontSize: 12 }}>{next.item.showId != null ? [episodeLabel(next.item), next.item.title].filter(Boolean).map(bidi).join(' · ') : next.item.year}</div>
                  {upNext != null && <div className="wn-count" role="timer" aria-live="off">{t('Plays in {count} s', { count: upNext })}<i style={{ '--left': upNext / 8 } as React.CSSProperties} aria-hidden="true" /></div>}
                </div>
              </div>
              <div className="wn-actions">
                <button className="btn sm primary" onClick={() => nav(`/play/${next.item.id}`, { replace: true })}><IconPlay /> {t('Play now')}</button>
                <button className="btn sm ghost" onClick={() => { setNextDismissed(true); setUpNext(null) }}>{upNext != null ? t('Watch the credits') : t('Dismiss')}</button>
              </div>
            </div>
          )}
          <Controls video={video} duration={duration} offset={offset} onSeek={seek} onFullscreen={() => toggleFullscreen(root.current)}
            chapters={chapters} chapterNames={info?.chapters?.map((c) => c.title)} chapterThumb={sceneThumb} copy={copy}
            onPrev={stepPrev} onNext={chapters.length > 1 || (hasNext && !party.active) || (hasNext && party.room?.canControl) ? () => stepChapter(1) : undefined}
            quality={quality || (info?.quality ? t('Quality') : '')} onQuality={info ? () => setInfoOpen(true) : undefined}
            onQualityMenu={info?.quality ? () => setQualityOpen((o) => !o) : undefined} qualityMenuOpen={qualityOpen}
            audio={info?.audio.map((a) => ({ id: a.index, label: [trackLang(a.language), ownName(a), a.codec?.toUpperCase(), channelWords(a.channels)].filter(Boolean).map(bidi).join(' · '), active: a.index === audio }))}
            subtitles={info?.subtitles.map((s) => ({ id: s.index, label: trackLabel(s), active: s.index === sub }))}
            onAudio={(id) => switchTrack('audio', id)} onSubtitle={(id) => switchTrack('sub', id)} onPick={(k) => { if (k !== 'angle') setPicker((p) => (p === k ? null : k)) }}
            compact={compact} pauseForScenes={prefs.scenesPause === 'always' || touchOrTv} sheetItems={[
              ...(party.active ? [{ key: 'sync', icon: <IconRefresh />, label: t('Sync with the watch party'), onClick: party.sync }] : []),
              ...((may.party || party.room) ? [{ key: 'party', icon: <IconUsers />, label: t('Watch party'), value: party.room ? tn('{count} watching', '{count} watching', party.room.members.length) : undefined, on: party.active, onClick: () => setPartyOpen(true) }] : []),
              { key: 'mini', icon: <IconMini />, label: t('Keep playing in a corner'), onClick: chrome.minimize },
            ]}
            showSeek={prefs.seekBar} remoteOn={remoteOn} onRemote={() => setRemoteOn(!remoteOn)} onSettings={() => setSettingsOpen((o) => !o)}
            onEditInfo={user?.isAdmin && !copy && editorAllowed() ? () => setEditInfo((o) => !o) : undefined} />
          {settingsOpen && <ViewSettings prefs={prefs} scope={view.scope} isDisc={false} onClose={() => setSettingsOpen(false)} onChange={(p) => view.update(p, view.scope)} onScope={view.setScope}
            streaming={streamPref} onStreaming={(v) => { setDeviceStreaming(v); setStreamPref(v); ask({ reopen: (want.reopen || 0) + 1 }) }} />}
          {picker && info && (
            <TrackPicker heading={picker === 'audio' ? t('Audio & language') : t('Subtitles')} kind={picker} onClose={closePicker}
              onPick={(id) => switchTrack(picker === 'audio' ? 'audio' : 'sub', id)}
              tiles={picker === 'audio'
                ? info.audio.map((a) => ({ id: a.index, lang: a.language, title: trackLang(a.language), sub: ownName(a), detail: [a.codec?.toUpperCase(), channelWords(a.channels)].filter(Boolean).map(bidi).join(' · '), active: a.index === audio }))
                : [{ id: -1, title: t('Off'), active: sub == null || sub < 0 }, ...info.subtitles.flatMap((x) => {
                  const plain = { id: x.index, lang: x.language, title: trackLang(x.language), sub: ownName(x), detail: subKind(x.codec), active: x.index === sub && !burn?.styled }
                  // ASS can carry placement and styling that plain text loses: keeping it means drawing it into the picture.
                  return x.codec === 'ass' || x.codec === 'ssa' ? [plain, { id: x.index + STYLED, lang: x.language, title: trackLang(x.language), sub: t('With its styling'), detail: t('Drawn into the picture'), active: x.index === sub && !!burn?.styled }] : [plain]
                })]} />
          )}
          {statsOn && <StreamInfo lines={statLines} />}
          {qualityOpen && info?.quality && (
            <QualityMenu view={info.quality} decision={info.decision} where={here()} showInfo={statsOn}
              onShowInfo={(on) => { setStatsOn(on); setShowStreamInfo(on) }} onChoose={chooseQuality} onClose={() => setQualityOpen(false)} />
          )}
          {infoOpen && info && <PlayInfoPanel info={info} netLog={netLog} flattened={flat3d} onClose={() => setInfoOpen(false)} onFlat3d={(on) => ask({ flat3d: on })} onVideo={(i) => ask({ video: i })} />}
        </>
      )}
    </div>
    {/* Beside the player, not inside it: a click in a dialog isn't a click on the picture. */}
    {sendTo === 'device' && (
      <Suspense fallback={null}>
        {<PlayOn onClose={() => setSendTo(null)} source={{ kind: 'playing', itemId: item.id, title: item.title, positionSec: () => (video.current?.currentTime || 0) + offset, audio: String(audio), subtitle: sub == null || sub < 0 ? 'off' : String(sub), stop: chrome.close }} />}
      </Suspense>
    )}
    </>
  )
}
