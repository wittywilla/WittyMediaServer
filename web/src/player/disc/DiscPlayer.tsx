// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { Failed, type Http } from '../../app/api/http'
import { t, tk, tn, languageNameHere } from '../../i18n'
import { IconBack, IconDevices, IconDown, IconFull, IconLeft, IconMenu, IconMini, IconMute, IconPlay, IconRight, IconSettings, IconUp, IconVolume } from '../../icons'
import { useRemote, useSteered } from '../../app/remote/RemoteProvider'
import { stateOf, steer } from '../../app/remote/steer'
import { SAVE_EVERY_MS } from '../../app/player/media'
import InsertDisc from '../InsertDisc'
import { barAllowed, COLOUR_KEYS, discForm, keyWorks, remoteNote, type RemoteKey } from '../remoteKeys'
import { Controls, useVolume, type PickKind } from './Controls'
import { focusControls, isBack, onTv, stepFocus, toggleFullscreen, useFocusBack, useHidden, useIdle, useSheetLayout, useVideoState } from './hooks'
import { useSource } from './hls'
import { StereoLayer, SubtitleLayer } from './Layers'
import { MiniBar } from './MiniBar'
import { planMusic, type MusicSource } from './music'
import { Picker, type Tile } from './Picker'
import { buttonsOn, commandFor, discKeyFor, DRAWN_SHARE, drawnShare, filmTitle, framePoint, inJavaMenu, javaKeyFor, labelName, menuHasKeys, neighbour, pictureRect, savesProgress, seriesTitles, skipKey, stepChapter, type Rect } from './plan'
import { isLocked, withDefaults, type DiscPrefs } from './prefs'
import { useScenesPause } from '../useScenesPause'
import { RemoteBar, RemoteFloat, RemoteSheet } from './Remote'
import { gapAhead, stallStep } from './stall'
import type { Action, Answer, BdjPoll, Info, OpenRequest, Presentation, Start, Stream } from './types'
import { OPEN_WAIT_MS, failureOf, type Failure } from './reach'
import { actionPath, analysisPath, artUrl, chapterPicUrl, bdjFrameUrl, bdjPath, openPath, sessionPath, soundOf, soundUrl, streamUrl } from './urls'
import './disc.css'
import { getMyLimits } from '../../app/api/client.generated'
import { tellTimeOver } from '../../app/timeover'
import { isFinger, pictureTap, sideOf, tapRun, type TapRun } from '../gestures'
import { SkipMark, useSkipMark } from '../SkipMark'

/** Choices of tracks the viewer made for this disc earlier, so a disc opens as it was left. */
export type DiscMemory = { audioLanguage?: string; subtitleLanguage?: string; subtitlesOff?: boolean; angle?: number }

export type DiscPlayerProps = {
  http: Http
  /** The disc module's route prefix, such as /modules/wittydvd. */
  base: string
  /** The item: a DVD or Blu-ray image or folder. */
  item: string
  /** Where the disc starts; without it, the viewer's start preference says. */
  start?: Start
  /** What the page knows of the item, for the heading, the mini player and the insert animation. */
  title?: string
  poster?: string
  kind?: 'dvd' | 'bluray'
  prefs?: Partial<DiscPrefs>
  /** The player changed one of the viewer's choices (3D off, remote shown or hidden). */
  onPrefs?: (change: Partial<DiscPrefs>) => void
  memory?: DiscMemory
  onMemory?: (change: DiscMemory) => void
  /** Where the person got to in the disc's film: it plays from there, past whatever the disc starts with. */
  resumeSec?: number
  /** Play the "insert the disc" animation first. */
  insert?: boolean
  mini?: boolean
  menuLanguage?: string
  audioLanguage?: string
  subtitleLanguage?: string
  angle?: number
  /** The parental level of the version to play, when the address names one. */
  parental?: number
  /** A sound track or subtitle track to choose once the film is up, by its number on the disc (-1 for no subtitles). */
  audioStream?: number
  subtitleStream?: number
  /** The viewing settings the page offers: a gear in the top bar opens what this draws (it gets a way to close itself). */
  settings?: (close: () => void) => React.ReactNode
  /** Back to the app, playback carries on in the corner; defaults to onClose. */
  onMinimize?: () => void
  onExpand?: () => void
  /** Stop and leave. */
  onClose?: () => void
  /** The film's place: every so often, on pause, at the end and on leaving. */
  /** `episodes`: set when the title is one of a series disc's episodes, which keep a place each. */
  onProgress?: (p: { positionSec: number; durationSec: number; ttn: number; episodes?: number[] }) => void
}

type Source = { url: string; token: string }

const langName = (code?: string) => {
  if (!code) return t('Unknown')
  const name = languageNameHere(code)
  return name === code ? code.toUpperCase() : name
}
const SPEEDS = [0.5, 0.75, 1, 1.25, 1.5, 2]
const channelsText = (n?: number) => (!n ? '' : n > 2 ? `${n - 1}.1` : n === 2 ? t('Stereo') : t('Mono'))
const problem = (e: unknown) => (e instanceof Failed && e.message ? e.message : t('The disc could not be played.'))
/** Each failure's page: what happened, what to do next, and whether trying again can help. */
const failurePage = (f: { kind: Failure; said: string }): { title: string; next: string; again?: string } => {
  switch (f.kind) {
    case 'protected': return { title: t('This disc is copy-protected'), next: t('Protected discs aren’t played here. Choose another title.') }
    case 'gone': return { title: t('This disc isn’t there any more'), next: t('It may have been moved or removed. Scan the library again, or ask whoever runs the server.'), again: t('Try again') }
    case 'denied': return { title: t('You can’t play this disc any more'), next: t('What you may play has changed. Ask a parent or whoever runs the server.') }
    case 'time': return { title: t('That’s all for today'), next: t('Ask a parent for more time, or come back later.') }
    case 'ended': return { title: t('Playback stopped on the server'), next: t('Open the disc again to carry on.'), again: t('Open again') }
    case 'unreachable': return { title: t('The disc player isn’t available on this server.'), next: t('Ask whoever runs the server to check it, then try again.'), again: t('Try again') }
    case 'timeout': return { title: t('The disc player didn’t answer. Try again in a moment.'), next: '', again: t('Try again') }
    default: return { title: f.said || t('The disc could not be played.'), next: '', again: t('Try again') }
  }
}
/** How a disc module says that what it played is over, when nothing of the disc's own comes after. */
const NOTHING_FOLLOWS = 'the playlist ended and nothing follows it'
const lessMotion = () => window.matchMedia('(prefers-reduced-motion: reduce)').matches

/** The most menus Back goes up one after another before it leaves. */
const MOST_RETURNS = 6
/** The same in a Java menu, which only knows its pop-up key: it says nothing of whether Back did something. */
const MOST_JAVA_BACKS = 3
/** How long a Java menu has to answer Back, and how long a second Back then leaves. */
const JAVA_ANSWERS_MS = 900, LEAVE_WITHIN_MS = 6000
/** Where the player's own buttons are. */
const OWN_CONTROLS = '.dp-bigplay, .dp-msg, .dp-starting, .dp-bottom, .dp-top, .dp-pad, .dp-remote, .dp-remote-bar'

/** Whether a picture of a Java menu shows anything: discs keep an empty one up all through the film. */
function drawnOn(img: HTMLImageElement): boolean {
  try {
    const c = document.createElement('canvas')
    c.width = 192
    c.height = 108
    const g = c.getContext('2d', { willReadFrequently: true })!
    g.drawImage(img, 0, 0, c.width, c.height)
    return drawnShare(g.getImageData(0, 0, c.width, c.height).data) >= DRAWN_SHARE
  } catch { return false }
}

export default function DiscPlayer(props: DiscPlayerProps) {
  const { http, base, item, mini = false, onClose, onProgress } = props
  const [chosen, setChosen] = useState<Partial<DiscPrefs>>({})
  const prefs = useMemo(() => withDefaults({ ...props.prefs, ...chosen }), [props.prefs, chosen])
  // With a page that keeps the choices (onPrefs), its prefs are the truth; without one the player holds them itself.
  const update = (change: Partial<DiscPrefs>) => { if (props.onPrefs) props.onPrefs(change); else setChosen((c) => ({ ...c, ...change })) }
  const root = useIdle(prefs.hideAfter * 1000, [mini])
  const stage = useRef<HTMLDivElement | null>(null)
  const video = useRef<HTMLVideoElement | null>(null)
  const [sid, setSid] = useState<string | null>(null)
  // Timers and the first presentation run before React re-renders with the new session id and presentation, so callbacks read them from refs.
  const sidRef = useRef<string | null>(null)
  const [pres, setPres] = useState<Presentation | null>(null)
  const presRef = useRef<Presentation | null>(null)
  const [info, setInfo] = useState<Info | null>(null)
  const [names, setNames] = useState<{ ttn?: number; names: string[] } | null>(null)
  const [source, setSource] = useState<Source | null>(null)
  // Music beside a still picture or slideshow, in its own hidden element on its own clock.
  const audio = useRef<HTMLAudioElement | null>(null)
  const [music, setMusic] = useState<MusicSource | null>(null)
  const musicRef = useRef<MusicSource | null>(null)
  const musicHeld = useRef(false) // paused by the viewer or the disc
  // The scenes panel's pause, where the disc allows one.
  const scenes = useScenesPause(video, prefs.scenesPause, () => !locked('pause'))
  const [fail, setFail] = useState<{ kind: Failure; said: string } | null>(null)
  // Counts the times the disc is opened again after a failure.
  const [attempt, setAttempt] = useState(0)
  const [said, setSaid] = useState('')
  // What the disc or the server had to say while playing on: something refused, or left out of the stream.
  const [note, setNote] = useState<{ text: string } | null>(null)
  const [needClick, setNeedClick] = useState(false)
  const [rect, setRect] = useState<Rect | null>(null)
  const [selected, setSelected] = useState(0)
  const [showButtons, setShowButtons] = useState(true)
  const [busy, setBusy] = useState(false)
  const [stopped, setStopped] = useState(false)
  const [inserting, setInserting] = useState(() => !!props.insert && prefs.insertAnimation && !mini && !lessMotion())
  const [picker, setPicker] = useState<PickKind | null>(null)
  const [settingsOpen, setSettingsOpen] = useState(false)
  // A Blu-ray's pop-up menu during the film: shown on the Menu key.
  const [popupOpen, setPopupOpen] = useState(false)
  const [hlFrame, setHlFrame] = useState(0)
  // The last frame of the previous clip, shown over the video until the next clip draws its first picture.
  const [frozen, setFrozen] = useState<string | null>(null)
  const pendingSeek = useRef<number | null>(null)
  const resumeAt = useRef(props.resumeSec)
  const mainRef = useRef<number | undefined>(undefined)
  // The titles that are a series disc's episodes, as the module ranked them; null until it has said.
  const [episodes, setEpisodes] = useState<number[] | null>(null)
  const [speed, setSpeed] = useState(1)
  const stillTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined)
  const navTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined)
  const serialRef = useRef(0)
  const tokenRef = useRef<string | null>(null)
  const forcedDone = useRef(0)
  const holdPlay = useRef(!!props.insert && prefs.insertAnimation && !mini && !lessMotion())
  const endedFor = useRef(0) // serial whose clip end was already reported
  const played = useRef(false) // the stream there is has shown picture
  const memoryApplied = useRef(false)
  // The module keeps the sound, subtitles and angle itself: then this browser neither keeps nor restores them.
  const remembers = useRef(false)
  const keep = (change: DiscMemory) => { if (!remembers.current) props.onMemory?.(change) }
  const startedTitle = useRef(false)
  const st = useVideoState(video, false)
  const hidden = useHidden()
  // Nothing answered late starts a timer on a player that is gone.
  const alive = useRef(true)
  useEffect(() => {
    alive.current = true
    return () => { alive.current = false; clearTimeout(stillTimer.current); clearTimeout(navTimer.current) }
  }, [])

  const say = (text: string) => setSaid(text)
  // Said once: after it, what is on screen is announced again.
  useEffect(() => {
    if (!said) return
    const timer = setTimeout(() => setSaid(''), 4000)
    return () => clearTimeout(timer)
  }, [said])
  useEffect(() => {
    if (!note) return
    setSaid(note.text)
    const timer = setTimeout(() => setNote(null), 6000)
    return () => clearTimeout(timer)
  }, [note])
  const failed = useCallback((e: unknown, opening: boolean) => {
    tellTimeOver(e)
    setFail({ kind: failureOf(e, opening), said: problem(e) })
    video.current?.pause(); audio.current?.pause()
  }, [])
  const showRef = useRef<(a: { presentation: Presentation; stream?: Stream; info?: Info; chapterNames?: string[]; music?: Stream }) => void>(() => {})
  const actRef = useRef<(a: Action) => Promise<unknown>>(async () => {})

  // The start the page asked for, or the viewer's own: a menu, the disc's choice, or its film (the menu opens, then the
  // film's title is asked for once the disc has said which it is).
  const startKey = JSON.stringify(props.start ?? null)
  const memory = props.memory
  useEffect(() => {
    let cancelled = false
    const start: Start = props.start ?? (prefs.start === 'disc' ? { mode: 'disc' } : { mode: 'menu', menu: 'root' })
    const body: OpenRequest = {
      start, wide: true, menuLanguage: props.menuLanguage,
      audioLanguage: props.audioLanguage ?? memory?.audioLanguage,
      subtitleLanguage: props.subtitleLanguage ?? (memory?.subtitlesOff ? undefined : memory?.subtitleLanguage),
      angle: props.angle ?? memory?.angle, parental: props.parental, ignoreLocks: !prefs.discLocks,
    }
    http.json<Answer>('POST', openPath(base, item), body, { signal: AbortSignal.timeout(OPEN_WAIT_MS) })
      .then((r) => {
        if (cancelled) { http.none('DELETE', sessionPath(base, r.sessionId)).catch(() => {}); return }
        sidRef.current = r.sessionId
        remembers.current = !!r.remembers
        serialRef.current = 0 // a session counts its own
        setSid(r.sessionId)
        showRef.current(r)
        const inFilm = r.presentation.kind === 'title' && r.presentation.title?.ttn === r.info?.mainTitle
        // Resumed, or the viewer's start is the film: on to it, unless the disc opened there by itself.
        const wanted = resumeAt.current ? !inFilm : !props.start && prefs.start === 'title'
        if (wanted && r.info?.mainTitle != null && !startedTitle.current) {
          startedTitle.current = true
          actRef.current({ type: 'title', ttn: filmTitle(r.info.mainTitle) })
        }
      })
      .catch((e) => { if (!cancelled) failed(e, true) })
    return () => { cancelled = true }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [http, base, item, startKey, props.angle, props.parental, props.audioLanguage, props.subtitleLanguage, props.menuLanguage, attempt])

  // The disc is closed on the server when the player goes, or when it is opened again.
  useEffect(() => () => { if (sid) http.none('DELETE', sessionPath(base, sid)).catch(() => {}) }, [http, base, sid])
  // And when the page goes: a disc's Java mustn't run on for a tab that was closed. A page the browser kept, and shows
  // again, opens the disc again.
  const again = useRef(() => {})
  useEffect(() => {
    if (!sid) return
    const gone = () => { http.none('DELETE', sessionPath(base, sid), undefined, { keepalive: true }).catch(() => {}) }
    const back = (e: PageTransitionEvent) => { if (e.persisted) again.current() }
    window.addEventListener('pagehide', gone)
    window.addEventListener('pageshow', back)
    return () => { window.removeEventListener('pagehide', gone); window.removeEventListener('pageshow', back) }
  }, [http, base, sid])

  const insertDone = useCallback(() => {
    setInserting(false)
    holdPlay.current = false
    video.current?.play().catch(() => setNeedClick(true))
  }, [])

  // freeze keeps the last picture on screen while the next clip loads. The browser starts the new clip (and its sound)
  // before its decoder has drawn a picture, up to a second later; the frame stays on top until then, so switching
  // clips (menu to menu, a vote to its answer) never flashes black.
  const freeze = () => {
    const v = video.current
    if (!v || v.readyState < 2 || !v.videoWidth) return
    try {
      const c = document.createElement('canvas')
      c.width = v.videoWidth
      c.height = v.videoHeight
      c.getContext('2d')!.drawImage(v, 0, 0)
      const frame = c.toDataURL('image/jpeg', 0.85)
      v.poster = frame
      setFrozen(frame)
    } catch { /* a picture the browser won't copy: the next clip just starts */ }
  }

  // What the server said is now on screen. The stream's token says whether it is a new stream: the same token means the
  // same stream carries on, and only the highlight, a message or the place in it changes (a seek). An answer without a
  // stream for a clip means the clip already playing; without a clip, none.
  const show = (a: { presentation: Presentation; stream?: Stream; info?: Info; chapterNames?: string[]; music?: Stream }) => {
    if (!alive.current) return
    let p = a.presentation
    // An answer that was overtaken: what came after it is on screen already.
    if (p.serial < serialRef.current) return
    if (p.kind === 'stop' && p.reason === NOTHING_FOLLOWS) {
      // Over before it was ever seen: the place asked for couldn't be opened, and can be tried again.
      if (!played.current) { setFail({ kind: 'other', said: t('This scene couldn’t be opened.') }); video.current?.pause(); return }
      p = { ...p, reason: undefined }
    }
    // The music plays on while its address is the same, and stops when an answer leaves it out.
    const plan = planMusic(musicRef.current, a.music ? { url: streamUrl(a.music.url), token: a.music.token } : null)
    if (plan.changed) { musicRef.current = plan.next; setMusic(plan.next) }
    // The names belong to the title playing: kept while it stays the same, replaced when an answer brings others.
    if (a.chapterNames) setNames({ ttn: p.title?.ttn, names: a.chapterNames })
    else if (p.kind !== 'title') setNames(null)
    if (a.info) { setInfo(a.info); mainRef.current = a.info.mainTitle }
    const prev = presRef.current
    // A stop says its reason in its own box. A repeat of the same screen's reason, as a Java menu's updates bring, is said once.
    const why = [p.kind !== 'stop' && !(p.serial === prev?.serial && p.reason === prev?.reason) ? p.reason : '', ...(a.info?.notes ?? [])].filter(Boolean).join(' ')
    if (why) setNote({ text: why })
    if (p.pause != null) { scenes.forget(); const v = video.current; if (v) { if (p.pause) v.pause(); else v.play().catch(() => {}) } musicHeld.current = p.pause; const m = audio.current; if (m) { if (p.pause) m.pause(); else m.play().catch(() => {}) } }
    const token = a.stream ? a.stream.token : p.media?.type === 'clip' ? tokenRef.current : null
    const sameStream = token === tokenRef.current
    // Same screen, same stream: only the highlight (or a message) changed.
    if (p.serial === serialRef.current && sameStream) {
      presRef.current = p
      setPres(p)
      if (p.menu) setSelected(p.menu.selected || 0)
      if (p.menu?.closed) setPopupOpen(false)
      return
    }
    setPopupOpen(false)
    if (!sameStream) freeze()
    if (!sameStream && a.stream) played.current = false
    clearTimeout(stillTimer.current)
    clearTimeout(navTimer.current)
    serialRef.current = p.serial
    tokenRef.current = token
    forcedDone.current = 0
    presRef.current = p
    setStopped(false)
    setPres(p)
    setSelected(p.menu?.selected || 0)
    setShowButtons(!(p.menu?.buttonsFromSec && p.menu.buttonsFromSec > 0.3))
    if (!sameStream) setSource(a.stream && token ? { url: streamUrl(a.stream.url), token } : null)
    if (p.kind === 'title') {
      let from = p.media?.startAt ?? p.title?.startSec ?? 0
      // The first time the film is up, it goes to where the person got to.
      const resume = resumeAt.current
      if (resume && p.title && p.title.ttn === mainRef.current) {
        resumeAt.current = undefined
        if (resume < p.title.durationSec) from = resume
      }
      if (sameStream && prev?.kind === 'title') {
        // The same stream from another place (a pop-up menu chose a chapter): seek.
        const v = video.current
        if (v && Math.abs(v.currentTime - from) > 1.5) v.currentTime = from
      } else {
        pendingSeek.current = from
        // Already loaded (the disc went from its menu straight back into the same stream): go there now.
        const v = video.current
        if (sameStream && v && v.readyState > 0 && from > 0.5) v.currentTime = from
      }
    }
    // A picture held with no clip behind it moves on by itself after its time. A Java program keeps its own.
    if (!p.bdj && p.media?.type === 'none' && p.media.stillSec != null && p.media.stillSec >= 0) {
      stillTimer.current = setTimeout(() => actRef.current({ type: 'ended' }), Math.max(300, p.media.stillSec * 1000))
    }
    if (p.timerSec && p.timerSec > 0) navTimer.current = setTimeout(() => actRef.current({ type: 'tick' }), p.timerSec * 1000 + 150)
  }
  showRef.current = show

  const act = useCallback(async (a: Action) => {
    const id = sidRef.current
    if (!id) return false
    setBusy(true)
    if (presRef.current?.reason && a.type !== 'tick') presRef.current = { ...presRef.current, reason: undefined }
    try {
      showRef.current(await http.json<Answer>('POST', actionPath(base, id), a))
      return true
    } catch (e) { failed(e, false); return false } finally { setBusy(false) }
  }, [http, base, failed])
  actRef.current = act

  // Highlight moves are applied locally at once and synced in the background, so the highlight never lags or jumps back on slow connections.
  const selectQuiet = useCallback((n: number) => {
    const id = sidRef.current
    if (!id) return
    const serial = serialRef.current
    http.json<Answer>('POST', actionPath(base, id), { type: 'select', button: n } satisfies Action)
      .then((r) => { if (r.presentation.serial !== serial) showRef.current(r) })
      .catch(() => {})
  }, [http, base])

  // A Blu-ray's button sounds: loaded on first use, then played at once.
  const sounds = useRef(new Map<string, HTMLAudioElement>())
  const playSound = useCallback((menuId?: number) => {
    const id = sidRef.current
    if (!menuId || !id) return
    const url = soundUrl(base, id, soundOf(menuId))
    let a = sounds.current.get(url)
    if (!a) { a = new Audio(url); sounds.current.set(url, a) }
    a.currentTime = 0
    a.play().catch(() => {})
  }, [base])
  // They are this disc session's: let go with it.
  useEffect(() => () => {
    sounds.current.forEach((a) => { a.pause(); a.removeAttribute('src') })
    sounds.current.clear()
  }, [sid])

  // The Java menu's pictures so far: whether a key changed anything.
  const frames = useRef(0)
  // A disc's BD-J applications: their graphics come as pictures whenever they change, and everything else they do arrives with the same message.
  const bdj = pres?.bdj
  const bdjOn = !!bdj
  const [bdjFrame, setBdjFrame] = useState<string | null>(null)
  const [drawn, setDrawn] = useState(false)
  // Out of sight it is still asked after, so that the module knows somebody is here; only its pictures wait.
  const out = useRef(hidden)
  const waitingFrame = useRef<string | null>(null)
  useEffect(() => {
    out.current = hidden
    if (!hidden && waitingFrame.current) { setBdjFrame(waitingFrame.current); waitingFrame.current = null }
  }, [hidden])
  useEffect(() => {
    if (!bdjOn || !sid) { setBdjFrame(null); setDrawn(false); waitingFrame.current = null; return }
    const abort = new AbortController()
    let since = -1
    // A clip the poll named whose stream hasn't been told yet: it is named once, so it is asked for until it is.
    let owed = false
    const tell = async () => {
      const now = await http.json<Answer>('GET', sessionPath(base, sid), undefined, { signal: abort.signal })
      if (abort.signal.aborted) return
      owed = false
      showRef.current(now)
    }
    const poll = async () => {
      while (!abort.signal.aborted) {
        try {
          if (owed) await tell()
          if (abort.signal.aborted) return
          const r = await http.json<BdjPoll>('GET', bdjPath(base, sid, since), undefined, { signal: abort.signal })
          if (abort.signal.aborted) return
          since = r.change
          if (r.frame) { const url = bdjFrameUrl(base, sid, r.change); frames.current++; if (out.current) waitingFrame.current = url; else setBdjFrame(url) }
          const clip = r.presentation?.media?.type === 'clip' ? r.presentation.media.token : null
          if (clip && clip !== tokenRef.current) {
            // The disc's program started another clip: the poll names it, and the session says where its stream is.
            owed = true
            await tell()
            if (abort.signal.aborted) return
          } else if (r.presentation) showRef.current({ presentation: r.presentation, music: musicRef.current ?? undefined }) // the poll says nothing of the music: it goes on
          r.sounds?.forEach((id) => playSound(id + 1))
          const v = video.current
          if (v && r.pause != null) { scenes.forget(); if (r.pause) v.pause(); else v.play().catch(() => {}) }
          if (v && r.seek != null) v.currentTime = r.seek
          if (r.gone) return
        } catch {
          if (abort.signal.aborted) return
          await new Promise((res) => setTimeout(res, 2000))
        }
      }
    }
    poll()
    // The applications keep time by the video, so they hear where it is.
    const tick = setInterval(() => {
      const v = video.current
      if (v && !v.paused) http.none('POST', actionPath(base, sid), { type: 'tick', positionSec: v.currentTime } satisfies Action).catch(() => {})
    }, 1000)
    return () => { abort.abort(); clearInterval(tick) }
  }, [bdjOn, sid, http, base, playSound])
  const bdjKey = (key: string) => {
    const id = sidRef.current
    if (id) http.none('POST', actionPath(base, id), { type: 'key', key, positionSec: video.current?.currentTime || 0 } satisfies Action).catch(() => {})
  }

  const javaMenu = inJavaMenu(pres, info?.mainTitle, drawn)

  const pos = () => video.current?.currentTime || 0
  const titleMenu = () => act({ type: 'menu', menu: 'title', positionSec: pres?.kind === 'title' ? pos() : 0 })
  const rootMenu = () => act({ type: 'menu', menu: 'root', positionSec: pres?.kind === 'title' ? pos() : 0 })
  // A tap on the picture, for a Java menu that takes a pointer: where it landed on the disc's 1920x1080 frame.
  const bdjTap = (e: React.MouseEvent) => {
    const id = sidRef.current, s = stage.current?.getBoundingClientRect()
    if (!id || !s || !rect) return false
    const at = framePoint(e.clientX, e.clientY, s, rect)
    if (!at) return false
    http.none('POST', actionPath(base, id), { type: 'pointer', x: at.x, y: at.y } satisfies Action).catch(() => {})
    return true
  }

  // The music: its own source, started when ready unless held, and paused with the player.
  useSource(audio, music?.url ?? null, music?.token ?? null, {
    onReady: () => { if (!musicHeld.current && !holdPlay.current) audio.current?.play().catch(() => {}) },
    onError: () => { /* the picture goes on without its music */ },
  })
  useEffect(() => {
    const v = video.current, m = audio.current
    if (!v || !m) return
    const follow = () => { if (v.paused) m.pause(); else if (!musicHeld.current) m.play().catch(() => {}) }
    v.addEventListener('pause', follow); v.addEventListener('play', follow)
    return () => { v.removeEventListener('pause', follow); v.removeEventListener('play', follow) }
  }, [])

  // Media source.
  const missing = useSource(video, source?.url ?? null, source?.token ?? null, {
    startAt: () => (presRef.current?.kind === 'title' ? pendingSeek.current : null),
    onReady: () => {
      const v = video.current
      if (!v) return
      const p = presRef.current
      if (p?.kind === 'title' && pendingSeek.current != null && pendingSeek.current > 0.5 && Math.abs(v.currentTime - pendingSeek.current) > 1) v.currentTime = pendingSeek.current
      pendingSeek.current = null
      v.loop = !!p?.media?.loop
      if (!holdPlay.current) v.play().catch(() => setNeedClick(true))
    },
    onError: (m, status) => {
      // Refused by the server: either the time is up or this is no longer theirs to play.
      if (status === 401 || status === 403) {
        getMyLimits(http).then((l) => failed({ status, code: l.screenTime.allowed ? 'forbidden' : 'screen_time' }, false), () => failed({ status }, false))
      } else {
        setFail({ kind: status === 404 ? 'ended' : 'other', said: m })
        video.current?.pause(); audio.current?.pause()
      }
    },
  })

  // Drop the frozen frame once the new clip has drawn a picture: "playing" comes before that, so wait for the first
  // presented frame (with a time limit, in case the browser never reports one).
  useEffect(() => {
    const v = video.current
    if (!v) return
    let limit: ReturnType<typeof setTimeout>
    const clear = () => { clearTimeout(limit); setFrozen(null); v.removeAttribute('poster') }
    const shown = () => {
      clearTimeout(limit)
      limit = setTimeout(clear, 2500)
      if ('requestVideoFrameCallback' in v) v.requestVideoFrameCallback(() => clear())
      else clear()
    }
    v.addEventListener('playing', shown)
    v.addEventListener('seeked', shown)
    return () => { clearTimeout(limit); v.removeEventListener('playing', shown); v.removeEventListener('seeked', shown) }
  }, [])
  useEffect(() => { if (!source) setFrozen(null) }, [source])

  const menu = pres?.menu
  const buttons = menu?.buttons || []
  // How many menus Back has gone up in a row, so that a disc whose menus go round can still be left.
  const backs = useRef(0)
  const going = useRef(false)
  // Presses carry the playhead: a Blu-ray pop-up menu's buttons read the current chapter and time from the player's registers.
  const pressButton = useCallback((n: number) => {
    backs.current = 0
    playSound(presRef.current?.menu?.buttons.find((b) => b.n === n)?.soundPress)
    return act({ type: 'press', button: n, positionSec: presRef.current?.kind === 'title' ? video.current?.currentTime || 0 : 0 })
  }, [act, playSound])

  // Clip ended: tell the navigator (after any still time). Also used by the stall watchdog below, so it reports each clip at most once.
  const clipEnded = useCallback(() => {
    const p = presRef.current
    if (!p || p.media?.type !== 'clip' || p.media.loop || endedFor.current === p.serial) return
    if (missing.current) return // a piece is being asked for again
    const after = p.media.stillSec ?? 0
    if (after < 0) return // hold the last frame until the viewer acts
    endedFor.current = p.serial
    const serial = p.serial
    stillTimer.current = setTimeout(() => { if (serialRef.current === serial) act({ type: 'ended' }) }, after * 1000)
  }, [act, missing])
  useEffect(() => {
    const v = video.current
    if (!v) return
    const seen = () => { played.current = true }
    v.addEventListener('playing', seen)
    return () => v.removeEventListener('playing', seen)
  }, [])

  useEffect(() => {
    const v = video.current
    if (!v) return
    const onTime = () => {
      const m = pres?.menu
      // The disc's buttons work from buttonsFromSec until buttonsUntilSec (when its highlight or button selection ends);
      // a looping clip brings them back when it starts over.
      const on = buttonsOn(m, v.currentTime)
      if (on !== showButtons && (on || m?.buttonsUntilSec)) setShowButtons(on)
      if (m?.forcedAction && m.actionAtSec && v.currentTime >= m.actionAtSec && forcedDone.current !== pres!.serial) {
        forcedDone.current = pres!.serial
        pressButton(m.forcedAction)
      }
    }
    v.addEventListener('ended', clipEnded)
    v.addEventListener('timeupdate', onTime)
    return () => { v.removeEventListener('ended', clipEnded); v.removeEventListener('timeupdate', onTime) }
  }, [pres, showButtons, pressButton, clipEnded])

  // Stall watchdog (stall.ts): playback that stops moving near the end counts as ended, and a stall in front of a gap in
  // what is buffered is moved past it. A seek still loading is left be.
  useEffect(() => {
    if (pres?.media?.type !== 'clip' || pres.media.loop || !st.playing) return
    let last = -1, still = 0
    const timer = setInterval(() => {
      const v = video.current
      if (!v || v.paused || v.ended || holdPlay.current) { still = 0; last = -1; return }
      if (Math.abs(v.currentTime - last) > 0.05) { last = v.currentTime; still = 0; return }
      still++
      const end = pres.kind === 'title' ? (pres.title?.durationSec || v.duration) : (isFinite(v.duration) && v.duration > 0 ? v.duration : pres.media?.durationSec || 0)
      const step = stallStep(still, v.currentTime, end, v.seeking, v.buffered)
      if (step === 'ended') { still = 0; clipEnded() }
      else if (step === 'nudge') {
        still = 0
        const to = gapAhead(v.buffered, v.currentTime)
        try { if (to != null) v.currentTime = to + 0.05 } catch { /* not seekable now */ }
      }
    }, 1000)
    return () => clearInterval(timer)
  }, [pres, clipEnded, st.playing])

  // Forced action on menus with no clip (no timeupdate there).
  useEffect(() => {
    const m = pres?.menu
    if (pres?.media?.type !== 'none' || !m?.forcedAction || !m.actionAtSec) return
    const serial = pres.serial
    const timer = setTimeout(() => { if (serialRef.current === serial) pressButton(m.forcedAction!) }, m.actionAtSec * 1000)
    return () => clearTimeout(timer)
  }, [pres, pressButton])

  useEffect(() => {
    if (!sid) return
    let gone = false
    setEpisodes(null)
    http.json<{ rank?: { episodes?: { ttn: number }[] } | null }>('GET', analysisPath(base, item))
      .then((r) => { if (!gone) setEpisodes(r.rank?.episodes?.map((e) => e.ttn) ?? []) })
      // A module that can't say: the main title alone decides.
      .catch(() => { if (!gone) setEpisodes([]) })
    return () => { gone = true }
  }, [http, base, item, sid])

  // The person's place in the film: kept every so often, on pause, at the end and on leaving, as a file's is.
  const report = useRef(onProgress)
  report.current = onProgress
  const series = useMemo(() => seriesTitles(episodes ?? []), [episodes])
  const playing = pres?.kind === 'title' ? pres.title : null
  const ofSeries = !!playing && series.includes(playing.ttn)
  const saved = playing && episodes && (ofSeries || savesProgress(info?.mainTitle, playing.ttn, episodes)) ? playing : null
  const savedTtn = saved?.ttn, savedLength = saved?.durationSec
  useEffect(() => {
    const v = video.current
    if (!v || savedTtn == null || !savedLength) return
    // Held here: by the time this is taken down the stream is let go of, and the element no longer says where it was.
    let at = 0, sent = 0, when = Date.now()
    const send = () => {
      if (!at || at === sent) return
      sent = at; when = Date.now()
      report.current?.({ positionSec: at, durationSec: savedLength, ttn: savedTtn, episodes: ofSeries ? series : undefined })
    }
    const tick = () => {
      // The first seconds are a stream still finding its place.
      if (v.currentTime >= 5) at = v.currentTime
      if (Date.now() - when >= SAVE_EVERY_MS) send()
    }
    const stopped = () => { tick(); send() }
    v.addEventListener('timeupdate', tick)
    v.addEventListener('pause', stopped)
    v.addEventListener('ended', stopped)
    window.addEventListener('pagehide', stopped)
    // A phone may end a page it has put away without another word.
    const away = () => { if (document.hidden) stopped() }
    document.addEventListener('visibilitychange', away)
    return () => {
      v.removeEventListener('timeupdate', tick); v.removeEventListener('pause', stopped); v.removeEventListener('ended', stopped)
      window.removeEventListener('pagehide', stopped)
      document.removeEventListener('visibilitychange', away)
      send()
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [savedTtn, savedLength])

  // The speed is the film's alone: menus and warnings play as they are, and a disc that forbids seeking forbids it.
  const rate = pres?.kind === 'title' && !(prefs.discLocks && pres.title?.locks?.includes('seek')) ? speed : 1
  useEffect(() => {
    const v = video.current
    if (v) { v.defaultPlaybackRate = rate; v.playbackRate = rate }
  }, [rate, source])

  // Displayed video rectangle inside the stage, for the overlays. "Fill" zooms features to cover the screen; menus always fit so no button is cut.
  const aspect = pres?.kind === 'title' ? pres.title?.aspect : pres?.menu?.aspect
  const fill = prefs.picture === 'fill' && pres?.kind === 'title'
  useLayoutEffect(() => {
    const calc = () => {
      const s = stage.current
      if (s) setRect(pictureRect(s.clientWidth, s.clientHeight, aspect, fill, devicePixelRatio))
    }
    calc()
    const ro = new ResizeObserver(calc)
    if (stage.current) ro.observe(stage.current)
    return () => ro.disconnect()
  }, [aspect, pres?.serial, fill])

  const hasPopup = pres?.kind === 'title' && !!menu?.popup && buttons.length > 0
  const inMenu = (pres?.kind === 'menu' && buttons.length > 0 && showButtons) || (hasPopup && popupOpen)
  // Menu, from the remote, the keyboard and the buttons alike: a Blu-ray's pop-up menu while the film plays, else the menu. A Java menu has its own pop-up.
  const menuKey = () => { if (bdjOn) bdjKey('menu'); else if (hasPopup) setPopupOpen((o) => !o); else rootMenu() }

  // Animated highlights (Blu-ray menus): cycle the selected button's frames.
  const selectedBtn = buttons.find((b) => b.n === selected)
  const hlFrames = !hidden && !lessMotion() && inMenu && selectedBtn?.frames && selectedBtn.frames > 1 ? selectedBtn.frames : 0
  useEffect(() => {
    setHlFrame(0)
    if (!hlFrames) return
    const timer = setInterval(() => setHlFrame((f) => (f + 1) % hlFrames), 1000 / Math.max(1, selectedBtn?.fps || 12))
    return () => clearInterval(timer)
  }, [hlFrames, selectedBtn?.fps, selected, pres?.serial])

  // Only show the spinner when waiting is noticeable; quick button presses and segment fetches would otherwise make it flash.
  const [spin, setSpin] = useState(false)
  useEffect(() => {
    if (!(st.waiting || busy)) { setSpin(false); return }
    const timer = setTimeout(() => setSpin(true), 400)
    return () => clearTimeout(timer)
  }, [st.waiting, busy])

  // Remote-style navigation along the disc's own button links.
  const move = useCallback((dir: 'up' | 'down' | 'left' | 'right') => {
    if (!inMenu) return
    const cur = buttons.find((b) => b.n === selected) || buttons[0]
    const target = neighbour(buttons, cur, dir)
    if (!target) {
      // Past the disc's own buttons: on to the player's (a remote has no other way to reach Play movie or Resume). Up or down from there comes back.
      focusControls(root.current, dir === 'up' || dir === 'left' ? 'top' : 'first')
      return
    }
    if (target.auto) { pressButton(target.n); return }
    playSound(target.soundSelect)
    setSelected(target.n)
    selectQuiet(target.n)
  }, [inMenu, buttons, selected, pressButton, selectQuiet, playSound, root])

  // A pop-up closes by itself when the disc says no key has come for long enough.
  useEffect(() => {
    const secs = menu?.userTimeoutSec
    if (!popupOpen || !secs) return
    const timer = setTimeout(() => setPopupOpen(false), secs * 1000)
    return () => clearTimeout(timer)
  }, [popupOpen, menu?.userTimeoutSec, selected])

  // A menu page's opening transition, picture by picture.
  const [effect, setEffect] = useState<string | null>(null)
  const effectFrames = pres?.kind !== 'title' || popupOpen ? menu?.inEffect : undefined
  const art = menu?.art
  useEffect(() => {
    if (!effectFrames?.length || !sid || art == null || lessMotion()) { setEffect(null); return }
    let i = 0
    let timer: ReturnType<typeof setTimeout>
    const step = () => {
      if (i >= effectFrames.length) { setEffect(null); return }
      setEffect(artUrl(base, sid, art, 'effect', i))
      timer = setTimeout(step, Math.max(16, effectFrames[i] * 1000))
      i++
    }
    step()
    return () => clearTimeout(timer)
  }, [effectFrames, sid, art, base])

  useEffect(() => {
    const layer = stage.current?.querySelector('.dp-layer')
    if (layer?.contains(document.activeElement)) layer.querySelector<HTMLButtonElement>('.hit.selected')?.focus({ preventScroll: true })
  }, [selected])

  // A menu that appears takes the focus on its chosen option, so it is read out; controls that went away give it back
  // to the player, never to nowhere. Focus the viewer put on the player's own buttons stays.
  useEffect(() => {
    if (mini || picker || settingsOpen || fail) return
    const at = document.activeElement
    if (at && at !== document.body && at !== root.current && !at.closest('.dp-layer')) return
    const hit = inMenu ? stage.current?.querySelector<HTMLButtonElement>('.hit.selected') : null
    ;(hit ?? root.current)?.focus({ preventScroll: true })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [inMenu, pres?.serial, pres?.kind, rect === null, mini, stopped, prefs.stereo])
  const title = pres?.title
  // A mark in the last two seconds is where the title ends, not a scene to go to.
  const marks = title?.chapters || []
  const chapters = marks.length > 1 && (title?.durationSec || 0) - marks[marks.length - 1] < 2 ? marks.slice(0, -1) : marks
  const known = info?.kind ?? props.kind
  const form = discForm({ kind: known ?? 'dvd' })
  // Until the disc has said what it is (or when it never opens), it isn't called either.
  const discName = !known ? t('Disc') : form === 'bluray' ? 'Blu-ray' : 'DVD'
  const heading = props.title || labelName(info?.label) || discName
  const main = info?.mainTitle
  const isFeature = !!title && (main != null ? main === title.ttn : !!info?.titles?.find((x) => x.n === title.ttn)?.main)
  const titleName = !title ? '' : isFeature ? t('Feature presentation') : t('Title {n}', { n: title.ttn })

  // What the disc forbids here, as a disc player would (viewers can opt out).
  const locked = (what: string) => isLocked(prefs.discLocks, title?.locks, what)
  const seek = (sec: number) => { const v = video.current; if (v && !locked('seek') && !locked('chapter')) v.currentTime = Math.max(0, sec) }
  const seekChapter = (dir: 1 | -1) => {
    const v = video.current
    if (!v || locked('skip')) return
    const step = stepChapter(chapters, v.currentTime, dir)
    if (!step) return
    if (step.do === 'key') act({ type: 'key', key: step.key })
    else if (step.do === 'ended') act({ type: 'ended' })
    else seek(step.to)
  }
  // Audio and angles need a new stream: the server restarts it exactly where we are.
  const switchAudio = (n: number) => {
    const at = pos(); pendingSeek.current = at
    const language = title?.audio.find((a) => a.n === n)?.language
    if (language) keep({ audioLanguage: language })
    act({ type: 'audio', stream: n, positionSec: at })
  }
  const switchAngle = (n: number) => {
    const at = pos(); pendingSeek.current = at
    keep({ angle: n })
    act({ type: 'angle', stream: n, positionSec: at })
  }
  // A second sound is mixed in, and a second picture laid over, by the server: a new stream from where we are.
  const switchSecond = (type: 'secondaryAudio' | 'secondaryVideo', n: number) => {
    const at = pos(); pendingSeek.current = at
    const now = type === 'secondaryAudio' ? title?.secondaryAudioStream : title?.secondaryVideoStream
    act({ type, stream: n < 0 ? now ?? 0 : n, on: n >= 0, positionSec: at })
  }
  // Subtitles are drawn here: switching is instant.
  const switchSub = (n: number) => {
    const language = title?.subtitles.find((s) => s.n === n)?.language
    keep(n < 0 ? { subtitlesOff: true } : { subtitlesOff: false, subtitleLanguage: language })
    act({ type: 'subtitle', stream: Math.max(0, n), on: n >= 0 })
  }

  // Memory: the first time the feature starts in this session, put back the tracks the viewer picked last time (if the disc offers them).
  useEffect(() => {
    if (!title || memoryApplied.current) return
    memoryApplied.current = true
    const kept = remembers.current ? undefined : memory
    if (kept?.subtitlesOff && title.subtitleStream >= 0) act({ type: 'subtitle', stream: 0, on: false })
    else if (!kept?.subtitlesOff && kept?.subtitleLanguage) {
      const s = title.subtitles.find((x) => x.language === kept.subtitleLanguage && !x.purpose)
      if (s && s.n !== title.subtitleStream) act({ type: 'subtitle', stream: s.n, on: true })
    }
    // What the address asked for wins over what was remembered, if the title has it.
    const { audioStream, subtitleStream } = props
    if (audioStream != null && audioStream !== title.audioStream && title.audio.some((a) => a.n === audioStream)) { const at = pendingSeek.current ?? pos(); pendingSeek.current = at; act({ type: 'audio', stream: audioStream, positionSec: at }) }
    if (subtitleStream != null) {
      if (subtitleStream < 0) { if (title.subtitleStream >= 0) act({ type: 'subtitle', stream: 0, on: false }) }
      else if (title.subtitles.some((x) => x.n === subtitleStream)) act({ type: 'subtitle', stream: subtitleStream, on: true })
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [title])

  const togglePlay = () => {
    scenes.forget()
    const v = video.current
    const m = audio.current
    // A picture with music and no clip: the song is what plays or pauses.
    if (m && music && pres?.media?.type !== 'clip') {
      if (m.paused) { musicHeld.current = false; setStopped(false); m.play().catch(() => {}) } else if (!locked('pause')) { musicHeld.current = true; m.pause() }
      return
    }
    if (!v) return
    if (stopped) { setStopped(false); v.play().catch(() => {}); return }
    if (v.paused) v.play().catch(() => {}); else if (!locked('pause')) v.pause()
  }
  // On a phone, and in the mini player, the remote is a sheet, opened each time it's wanted.
  const sheetLayout = useSheetLayout()
  const [sheetOpen, setSheetOpen] = useState(false)
  useEffect(() => setSheetOpen(false), [mini])
  const remoteOn = sheetLayout || mini ? sheetOpen : prefs.remote
  const setRemote = (on: boolean) => { if (sheetLayout || mini) setSheetOpen(on); else update({ remote: on }) }
  useFocusBack(!!picker, root)
  useFocusBack(settingsOpen, root)
  useFocusBack(remoteOn && (sheetLayout || mini), root)
  // 3D is said out loud as it changes, and when a disc opens with it on, as it changes everything on screen.
  const stereoWords = prefs.stereo === 'sbs' ? t('side by side') : prefs.stereo === 'ou' ? t('over-under') : ''
  const saidStereo = useRef<DiscPrefs['stereo']>('off')
  useEffect(() => {
    if (saidStereo.current === prefs.stereo) return
    saidStereo.current = prefs.stereo
    say(stereoWords ? t('3D on: {mode}, for this disc only', { mode: stereoWords }) : t('3D off'))
  }, [prefs.stereo, stereoWords])
  // In TV mode Back stops the disc and leaves, as a TV app does; otherwise it carries on in the corner.
  const close = () => onClose?.()
  // A failure leaves nothing to carry on with in the corner.
  const back = () => (onTv() || fail ? close() : (props.onMinimize ?? close)())
  const toPicture = () => {
    const hit = inMenu ? stage.current?.querySelector<HTMLElement>('.hit.selected') : null
    ;(hit ?? root.current)?.focus({ preventScroll: true })
  }
  const leave = () => { if (document.fullscreenElement) document.exitFullscreen().catch(() => {}); else back() }
  // Back in a Java menu. Blu-ray's Java knows no Back key: its pop-up key closes the menu over the film. A disc that does
  // nothing with it is left by a second Back.
  const leaveBy = useRef(0)
  const javaBack = () => {
    if (performance.now() < leaveBy.current || backs.current >= MOST_JAVA_BACKS) { leaveBy.current = 0; backs.current = 0; leave(); return }
    backs.current++
    const picture = frames.current, serial = serialRef.current
    bdjKey('menu')
    setTimeout(() => {
      if (!alive.current || frames.current !== picture || serialRef.current !== serial) return
      leaveBy.current = performance.now() + LEAVE_WITHIN_MS
      setNote({ text: t('Press Back again to leave the disc.') })
    }, JAVA_ANSWERS_MS)
  }
  // Skip on a Java disc's clip sends the disc's own key. The disc decides: one that does nothing with it is not offered again
  // for that clip.
  const [askedToSkip, setAskedToSkip] = useState(-1)
  const passKey = pres?.serial === askedToSkip ? null : skipKey(pres, drawn && !!bdjFrame)
  const skipClip = () => {
    if (!passKey) return
    const serial = serialRef.current
    setAskedToSkip(serial)
    bdjKey(passKey)
    setTimeout(() => { if (alive.current && serialRef.current === serial) setNote({ text: t('The disc doesn’t skip this part.') }) }, JAVA_ANSWERS_MS)
  }
  // Back goes one step: a pop-up menu closes, then from the controls to the picture, then up the disc's menus, and only
  // then out of the disc. (Lists, settings and the remote close themselves first.)
  const goBack = (from: HTMLElement | null) => {
    if (popupOpen) { setPopupOpen(false); return }
    if (javaMenu && !fail && pres?.kind !== 'stop') { javaBack(); return }
    if (!fail && pres?.kind !== 'stop' && from?.closest('.dp-top, .dp-bottom, .dp-remote-bar') && from.matches(':focus-visible')) { toPicture(); return }
    if (going.current) return
    if (pres?.kind === 'menu' && !bdjOn && !fail && backs.current < MOST_RETURNS) {
      const before = serialRef.current
      going.current = true
      backs.current++
      // As the remote's Return key does; a disc with nothing above this menu answers with the same one.
      act({ type: 'key', key: 'return', positionSec: 0 }).then((ok) => {
        going.current = false
        if (ok && alive.current && serialRef.current === before) leave()
      })
      return
    }
    leave()
  }
  const retry = () => {
    clearTimeout(stillTimer.current)
    clearTimeout(navTimer.current)
    const main = mainRef.current
    if (presRef.current?.kind === 'title' && presRef.current.title?.ttn === main) resumeAt.current = pos() || resumeAt.current
    sidRef.current = null; presRef.current = null; serialRef.current = 0; tokenRef.current = null
    startedTitle.current = false; memoryApplied.current = false
    setSid(null); setPres(null); setSource(null); setInfo(null); setFail(null); setNote(null)
    setAttempt((n) => n + 1)
    root.current?.focus({ preventScroll: true })
  }
  again.current = retry

  const onRemote = (k: RemoteKey) => {
    const v = video.current
    if (bdjOn && (k === 'up' || k === 'down' || k === 'left' || k === 'right' || k === 'enter' || k === 'menu' || k.startsWith('digit') || COLOUR_KEYS.includes(k))) { backs.current = 0; bdjKey(k); return }
    switch (k) {
      case 'eject': close(); break
      case 'topmenu': titleMenu(); break
      case 'menu': menuKey(); break
      case 'return': if (javaMenu) { javaBack(); break } if (popupOpen) setPopupOpen(false); else act({ type: 'key', key: 'return', positionSec: pres?.kind === 'title' ? pos() : 0 }); break
      case 'up': case 'down': case 'left': case 'right': move(k); break
      case 'enter': if (inMenu && selected) pressButton(selected); break
      case 'audio': if ((title?.audio.length || 0) > 1) setPicker('audio'); break
      case 'subtitle': if (title?.subtitles.length) setPicker('subtitle'); break
      case 'angle': if ((title?.angles || 1) > 1) setPicker('angle'); break
      case 'prev': if (pres?.kind === 'title') seekChapter(-1); else act({ type: 'chapter', chapter: -1 }); break
      case 'next': if (pres?.kind === 'title') seekChapter(1); else act({ type: 'chapter', chapter: 1 }); break
      case 'rew': { const c = pres?.media?.type !== 'clip' && music && audio.current ? audio.current : v; if (c && !locked('seek')) c.currentTime = Math.max(0, c.currentTime - 10); break }
      case 'ff': { const c = pres?.media?.type !== 'clip' && music && audio.current ? audio.current : v; if (c && !locked('seek')) c.currentTime += 30; break }
      case 'play': scenes.forget(); setStopped(false); musicHeld.current = false; v?.play().catch(() => {}); audio.current?.play().catch(() => {}); break
      case 'pause': scenes.forget(); musicHeld.current = true; v?.pause(); audio.current?.pause(); break
      case 'stop': scenes.forget(); musicHeld.current = true; v?.pause(); audio.current?.pause(); setStopped(true); break
      default:
        if (k.startsWith('digit')) {
          const d = Number(k.slice(5))
          if (inMenu) { const b = buttons.find((x) => (x.num ?? x.n) === d); if (b) pressButton(b.n) } else if (d >= 1 && chapters[d - 1] != null) seek(chapters[d - 1])
        }
    }
  }
  // Steered from another device, and handed over to one. What the disc forbids here it forbids from there too.
  const remote = useRemote()
  const onDisc = () => {
    const v = video.current
    // A picture with music and no clip: the song is what plays.
    const m = music && audio.current && pres?.media?.type !== 'clip' ? audio.current : v
    const opening = !pres || (pres.media?.type === 'clip' && (v?.readyState ?? 0) < 1)
    return { media: m, length: title && !opening ? title.durationSec : 0, opening }
  }
  const tracksNow = () => (title ? { audio: String(title.audioStream), subtitle: title.subtitleStream < 0 ? 'off' : String(title.subtitleStream) } : {})
  useSteered({
    kind: 'disc', item,
    state: () => {
      const { media, length, opening } = onDisc()
      return {
        ...stateOf(media, length, st.waiting), ...(opening ? { status: 'buffering' } : {}), ...(title ? tracksNow() : { screen: 'disc-menu' }),
        audioTracks: title?.audio.map((a) => ({ id: String(a.n), label: langName(a.language), lang: a.language })) ?? [],
        subtitleTracks: title?.subtitles.map((s) => ({ id: String(s.n), label: langName(s.language), lang: s.language })) ?? [],
      }
    },
    command: (c) => {
      const { media, length } = onDisc()
      const need = (...what: string[]) => { if (what.some(locked)) throw new Error(t('The disc doesn’t allow that here.')) }
      const pick = (list: { n: number }[] | undefined, id: string | undefined) => { const one = list?.find((x) => String(x.n) === id); if (!one) throw new Error(t('That track isn’t here.')); return one.n }
      switch (c.type) {
        case 'stop': close(); return
        case 'resume': onRemote('play'); return
        case 'pause': need('pause'); onRemote('pause'); return
        case 'next': need('skip'); onRemote('next'); return
        case 'previous': need('skip'); onRemote('prev'); return
        case 'audio': switchAudio(pick(title?.audio, c.audio)); return
        case 'subtitle': switchSub(c.subtitle === 'off' ? -1 : pick(title?.subtitles, c.subtitle)); return
        case 'seek': need('seek', 'chapter'); if (!length) throw new Error(t('A disc’s menu has no place to go to.')); break
      }
      if (c.type === 'rate') need('seek')
      if (media) steer(media, c, length)
      if (c.type === 'rate' && media) setSpeed(media.playbackRate)
      // Both sounds are one to whoever holds the remote.
      for (const other of [video.current, audio.current]) if (media && other && other !== media) { other.volume = media.volume; other.muted = media.muted }
    },
    // Handed over in the film: past the menu, to the film.
    toFilm: async () => { await act({ type: 'title', ttn: filmTitle(info?.mainTitle) }) },
  }, () => video.current, [pres, st.waiting, music])
  // Which keys work now (remoteKeys.ts): a Java menu takes the arrows, OK and colour keys though it lists no buttons.
  const remoteState = {
    inMenu, bdj: bdjOn, popup: hasPopup, hasMenus: info?.hasMenus, playing: pres?.media?.type === 'clip',
    audio: title?.audio.length, subtitles: title?.subtitles.length, angles: title?.angles, chapters: chapters.length,
  }
  const remoteEnabled = (k: RemoteKey) => keyWorks(form, k, remoteState)
  const keysNote = remoteNote(form, remoteState)
  // Why a greyed key does nothing, where there is a line for it.
  const why = (k: RemoteKey): string => {
    if (k === 'audio' && (remoteState.audio || 0) <= 1) return tk('This title has one sound track')
    if ((k === 'prev' || k === 'next' || k.startsWith('digit')) && remoteState.chapters <= 1) return tk('This title has no chapters')
    return ''
  }

  // The picture and the disc's menus have the arrow keys until the viewer goes to the controls.
  useEffect(() => { if (!mini) root.current?.focus({ preventScroll: true }) }, [mini, root])

  // While a disc's menu is up its keys are the disc's from the first moment, wherever the page left the focus: heard before
  // anything else on the page. The player's own buttons get them after Tab, or while the pointer is over them.
  const tabbed = useRef(false), over = useRef(false)
  const discMenu = menuHasKeys(pres, javaMenu, inMenu)
  useEffect(() => {
    if (mini || !discMenu) { tabbed.current = over.current = false; return }
    const onKey = (e: KeyboardEvent) => {
      if (e.ctrlKey || e.metaKey || e.altKey || picker || settingsOpen || fail || needClick || inserting) return
      if (document.querySelector('.modal-backdrop, [aria-modal="true"]:not(.dp-picker):not(.dp-remote)')) return
      if (e.key === 'Tab') { tabbed.current = true; return }
      const at = document.activeElement
      if (at instanceof HTMLInputElement || at instanceof HTMLTextAreaElement || at instanceof HTMLSelectElement) return
      const own = !!at?.closest(OWN_CONTROLS)
      if (!own) tabbed.current = false
      // A Java menu's applications have keys of their own (the colours); the other menus take what a remote has.
      const cmd = isBack(e) ? 'back' : commandFor(e.key)
      const key = javaMenu ? discKeyFor(isBack(e) ? 'Escape' : e.key)
        : cmd && (/^(up|down|left|right|enter|menu|back)$/.test(cmd) || cmd.startsWith('digit')) ? cmd : null
      if (!key) return
      if (own && (tabbed.current || over.current)) {
        // Back goes from the player's buttons to the disc.
        if (key === 'back' && !at?.closest('.dp-remote')) { e.preventDefault(); e.stopPropagation(); tabbed.current = over.current = false; toPicture() }
        return
      }
      e.preventDefault()
      e.stopPropagation()
      if (own) toPicture()
      if (key === 'back') { if (!e.repeat) { if (javaMenu) javaBack(); else goBack(null) } return }
      backs.current = 0
      if (javaMenu) { bdjKey(key); return }
      // Until the menu's buttons light up there is nothing to choose: the keys wait.
      if (key === 'up' || key === 'down' || key === 'left' || key === 'right') {
        move(key)
        // Past the disc's own buttons are the player's: the keys are theirs from here.
        if (document.activeElement?.closest(OWN_CONTROLS)) tabbed.current = true
      } else if (key === 'enter') { if (inMenu && !e.repeat) pressButton(selected) }
      else if (key === 'menu') menuKey()
      else onRemote(key as RemoteKey)
    }
    const onPointer = (e: PointerEvent) => { over.current = !!(e.target as Element | null)?.closest?.(OWN_CONTROLS) }
    window.addEventListener('keydown', onKey, true)
    window.addEventListener('pointermove', onPointer, { passive: true })
    return () => { window.removeEventListener('keydown', onKey, true); window.removeEventListener('pointermove', onPointer) }
  })

  // Keyboard and TV remotes. Not while minimized: the app owns the keys then.
  useEffect(() => {
    if (mini) return
    const onKey = (e: KeyboardEvent) => {
      if (e.ctrlKey || e.metaKey || e.altKey) return
      if (picker) return
      if (settingsOpen) { if (isBack(e)) { e.preventDefault(); setSettingsOpen(false) } return }
      // A window over the player has the keys.
      if (document.querySelector('.modal-backdrop, [aria-modal="true"]:not(.dp-picker):not(.dp-remote)')) return
      // Already used, as an arrow that moved the focus between the controls is.
      if (e.defaultPrevented) return
      const target = e.target as HTMLElement | null
      const tag = target?.tagName
      if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return
      const inControls = !!target?.closest?.(OWN_CONTROLS)
      const v = video.current
      if (bdjOn) {
        // The disc's applications have the remote; F1 to F4 are its colour keys.
        const key = javaKeyFor(e.key)
        if (key && !(inControls && !e.key.startsWith('F') && !/^[0-9]$/.test(e.key) && e.key !== 'm' && e.key !== 'ContextMenu')) { e.preventDefault(); bdjKey(key); return }
      }
      const cmd = isBack(e) ? 'back' : commandFor(e.key)
      if (cmd !== 'back') backs.current = 0
      switch (cmd) {
        case 'up': case 'down': case 'left': case 'right':
          // Focus on the player's own controls: arrows move between them.
          if (inControls) {
            if (target && stepFocus(root.current, target, cmd)) e.preventDefault()
            else if (cmd === 'up' || cmd === 'left') { root.current?.focus({ preventScroll: true }); e.preventDefault() }
            break
          }
          if (inMenu) { e.preventDefault(); move(cmd) }
          else if (v && pres?.kind === 'title') {
            e.preventDefault()
            if (!locked('seek')) { if (cmd === 'right') v.currentTime += 10; if (cmd === 'left') v.currentTime -= 10 }
            if (cmd === 'down') focusControls(root.current)
            if (cmd === 'up') focusControls(root.current, 'top')
          }
          // A menu still loading, a warning screen: nothing to choose yet.
          else if (cmd === 'down') focusControls(root.current)
          else if (cmd === 'up') focusControls(root.current, 'top')
          break
        case 'enter':
          if (inControls) break
          if (inMenu) { e.preventDefault(); pressButton(selected) }
          // OK on the film brings up the controls, as on a television.
          else if (target === root.current) { e.preventDefault(); focusControls(root.current) }
          break
        case 'play': e.preventDefault(); onRemote('play'); break
        case 'pause': e.preventDefault(); if (!locked('pause')) onRemote('pause'); break
        case 'toggle': if (!(inControls && e.key === ' ')) { e.preventDefault(); togglePlay() } break
        case 'menu': menuKey(); break
        case 'title': titleMenu(); break
        case 'remote': setRemote(!remoteOn); break
        case 'fullscreen': toggleFullscreen(root.current); break
        case 'audio': onRemote('audio'); break
        case 'subtitle': onRemote('subtitle'); break
        case 'back': e.preventDefault(); if (!e.repeat) goBack(target); break
        case 'next': onRemote('next'); break
        case 'prev': onRemote('prev'); break
        case 'stop': onRemote('stop'); break
        case 'rew': onRemote('rew'); break
        case 'ff': onRemote('ff'); break
        default: if (cmd?.startsWith('digit')) onRemote(cmd as RemoteKey)
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  })

  // Touch, as on the film player: a tap shows or hides the controls, and a double tap at either side skips. Not while
  // the disc shows a menu, where a tap is for the menu.
  const press = useRef({ type: '', hidden: false })
  const run = useRef<TapRun | null>(null)
  const skips = useSkipMark()
  const byFinger = () => !mini && !inMenu && !bdjOn && pres?.kind === 'title' && isFinger(press.current.type)
  const tap = (e: React.MouseEvent) => {
    const el = root.current, v = video.current
    if (!el || !v) return
    const box = el.getBoundingClientRect()
    const x = (e.clientX - box.left) / Math.max(1, box.width)
    const step = tapRun(run.current, { at: e.timeStamp, side: sideOf(document.dir === 'rtl' ? 1 - x : x) })
    run.current = step.run
    const hide = () => el.classList.add('controls-hidden', 'hide-cursor')
    if (step.skip) {
      if (step.begins && !v.paused) hide()
      if (locked('seek')) return
      v.currentTime = Math.max(0, v.currentTime + step.by)
      skips.show({ side: step.skip < 0 ? 'left' : 'right', total: step.total, x, y: (e.clientY - box.top) / Math.max(1, box.height) })
    } else if (pictureTap({ pointerType: press.current.type, hidden: press.current.hidden, paused: v.paused, menuOpen: !!picker || settingsOpen }) === 'hide') hide()
  }

  const scale = useMemo(() => (rect && menu ? { x: rect.width / menu.width, y: rect.height / menu.height } : null), [rect, menu])

  // Tiles for the pickers.
  const tiles = (k: PickKind): Tile[] => {
    if (!title) return []
    if (k === 'audio') return title.audio.map((a) => ({
      id: a.n, title: langName(a.language), sub: a.purpose || undefined,
      detail: [a.codec?.toUpperCase(), channelsText(a.channels)].filter(Boolean).join(' · '),
      active: a.n === title.audioStream,
    }))
    if (k === 'subtitle') return [
      { id: -1, title: t('Off'), sub: title.forcedStream >= 0 ? (prefs.forcedSubs ? t('Forced captions still show (turn them off in viewing settings)') : t('Forced captions are off too')) : undefined, active: title.subtitleStream < 0 },
      ...title.subtitles.map((s) => ({ id: s.n, title: langName(s.language), sub: s.purpose || undefined, active: s.n === title.subtitleStream })),
    ]
    if (k === 'mix') return [
      { id: -1, title: t('Off'), active: title.secondaryAudioStream == null },
      ...(title.secondaryAudio ?? []).map((a) => ({
        id: a.n, title: langName(a.language),
        detail: [a.codec?.toUpperCase(), channelsText(a.channels)].filter(Boolean).join(' · '),
        active: a.n === title.secondaryAudioStream,
      })),
    ]
    if (k === 'pip') return [
      { id: -1, title: t('Off'), active: title.secondaryVideoStream == null },
      ...(title.secondaryVideo ?? []).map((v, i) => ({ id: v.n, title: t('Picture {n}', { n: i + 1 }), active: v.n === title.secondaryVideoStream })),
    ]
    return Array.from({ length: title.angles || 1 }, (_, i) => ({
      id: i + 1, title: t('Version {n}', { n: i + 1 }), sub: t('Camera angle {n}', { n: i + 1 }), active: (title.angle || 1) === i + 1,
    }))
  }
  const pickerText: Record<PickKind, { heading: string; hint?: string }> = {
    audio: { heading: t('Audio & language'), hint: t('Changes what you hear. Playback continues from the same moment.') },
    subtitle: { heading: t('Subtitles') },
    mix: { heading: t('Second sound'), hint: t('Mixed into the movie’s own sound, such as a commentary.') },
    pip: { heading: t('Picture in picture') },
    angle: {
      heading: t('Video version'),
      hint: t('Angles switch the picture, not the sound. Discs use them for alternate camera views or for on-screen text in other languages. Your choice is remembered for this disc.'),
    },
  }
  const pick = (k: PickKind, id: number) => {
    if (k === 'audio') switchAudio(id)
    else if (k === 'subtitle') switchSub(id)
    else if (k === 'angle') switchAngle(id)
    else switchSecond(k === 'mix' ? 'secondaryAudio' : 'secondaryVideo', id)
  }
  const objectFit = fill ? 'cover' : 'contain'
  const play = filmTitle(main)
  const loud = useVolume(video)
  const volumeTo = (volume: number, muted: boolean) => { for (const media of [video.current, audio.current]) if (media) { media.volume = volume; media.muted = muted } }
  const headerSub = javaMenu ? t('Disc menu') : pres?.kind === 'title'
    ? `${titleName} · ${tn('{count} scene', '{count} scenes', chapters.length)}${hasPopup ? ' · ' + (popupOpen ? (onTv() ? t('pop-up menu (Back closes)') : t('pop-up menu (Esc closes)')) : (onTv() ? t('Menu button: pop-up menu') : t('Menu key: pop-up menu'))) : ''}`
    : pres?.kind === 'menu' ? (menu?.inTitle && buttons.length ? t('Interactive feature') : menu?.inTitle ? '' : t('{name} menu', { name: discName })) : ''

  return (
    <div /* design-ok: a tap on the picture is a shortcut; play, pause and everything else are real buttons and keys */ className={'dp' + (mini ? ' mini' : '') + (pres?.kind !== 'title' || javaMenu ? ' menu-mode' : '') + (javaMenu && !mini ? ' java-menu' : '')} ref={root} tabIndex={-1}
      role="region" aria-label={heading} data-ok={inMenu || bdjOn ? '' : undefined}
      onPointerDownCapture={(e) => { press.current = { type: e.pointerType, hidden: !!root.current?.classList.contains('controls-hidden') } }}
      onDoubleClick={() => { if (mini) props.onExpand?.(); else if (!javaMenu && !byFinger()) toggleFullscreen(root.current) }}
      onClick={(e) => { if (bdjOn && bdj?.pointer && !mini && bdjTap(e)) return; if (pres?.kind === 'title' && !needClick && !fail && (mini || !javaMenu)) { if (byFinger()) tap(e); else togglePlay() } }}>
      <div className={'dp-stage' + (prefs.stereo !== 'off' ? ` stereo-${prefs.stereo}` : '')} ref={stage}>
        {/* The video element stays mounted so the picture never blanks between clips. A BD-J application can shrink the
            video into a corner of its own menu. Otherwise the picture gets exactly the rectangle the buttons, subtitles
            and highlights are placed in, in the disc's own shape, and fills it, so the browser never letterboxes it itself. */}
        <video ref={video} playsInline preload="auto" style={{
          objectFit, opacity: prefs.stereo !== 'off' ? 0 : 1,
          ...(bdj?.video?.length === 4 && rect
            ? { position: 'absolute', left: rect.left + bdj.video[0] / 1920 * rect.width, top: rect.top + bdj.video[1] / 1080 * rect.height, width: bdj.video[2] / 1920 * rect.width, height: bdj.video[3] / 1080 * rect.height }
            : rect && !fill ? { left: rect.left, top: rect.top, width: rect.width, height: rect.height, maxWidth: 'none', maxHeight: 'none', objectFit: 'fill' } : { inset: 0 }),
        }} />
        {prefs.stereo !== 'off' && rect && <StereoLayer video={video} rect={rect} mode={prefs.stereo} out={prefs.stereoOut} />}
        <audio ref={audio} hidden preload="auto" />
        {/* In 3D the drawn picture stays up by itself between clips; the held frame would show both views at once. */}
        {frozen && source && prefs.stereo === 'off' && <img className="dp-frozen" src={frozen} alt="" style={{ objectFit }} />}
        {menu && sid && rect && scale && (pres?.kind !== 'title' || (hasPopup && popupOpen)) && (
          <div className="dp-layer" role={inMenu ? 'application' : undefined} aria-label={inMenu ? t('Disc menu') : undefined} style={{ left: rect.left, top: rect.top, width: rect.width, height: rect.height }}>
            {effect ? <img src={effect} alt="" /> : menu.hasOverlay && <img src={artUrl(base, sid, menu.art, 'overlay', 0)} alt="" />}
            {/* Every highlight is loaded up front and only shown or hidden, so moving the selection never waits for an image (no flicker). */}
            {inMenu && menu.hasHighlights && buttons.filter((b) => b.lit).map((b) => (
              b.frames && b.frames > 1 && b.n === selected
                ? Array.from({ length: b.frames }, (_, f) => (
                  <img key={`${b.n}-${f}`} className={'hl' + (f === hlFrame ? ' on' : '')} src={artUrl(base, sid, menu.art, 'highlight', b.n, f)} alt="" />
                ))
                : <img key={b.n} className={'hl' + (b.n === selected ? ' on' : '')} src={artUrl(base, sid, menu.art, 'highlight', b.n)} alt="" />
            ))}
            {/* Real buttons (not just hit areas) so screen readers and keyboards can reach every menu option; the disc's own artwork is the label. */}
            {inMenu && buttons.map((b, i) => (
              <button key={b.n} type="button" tabIndex={b.n === selected ? 0 : -1} aria-label={t('Menu option {n} of {count}', { n: i + 1, count: buttons.length })}
                className={'hit' + (b.n === selected ? ' selected' : '') + (!menu.hasHighlights || !b.lit ? ' fallback' : '')}
                style={{ left: b.x1 * scale.x, top: b.y1 * scale.y, width: (b.x2 - b.x1) * scale.x, height: (b.y2 - b.y1) * scale.y }}
                onMouseEnter={() => { if (b.n !== selected) { setSelected(b.n); selectQuiet(b.n) } }}
                onClick={(e) => { e.stopPropagation(); pressButton(b.n) }} />
            ))}
          </div>
        )}
        {bdjOn && bdjFrame && rect && <img className="dp-bdj" src={bdjFrame} alt="" onLoad={(e) => setDrawn(drawnOn(e.currentTarget))} style={{ left: rect.left, top: rect.top, width: rect.width, height: rect.height }} />}
        {pres?.kind === 'title' && title && sid && rect && (
          <SubtitleLayer http={http} base={base} sid={sid} video={video} title={title} rect={rect} size={prefs.subtitleSize} forced={prefs.forcedSubs}
            stageH={stage.current?.clientHeight || 0} clear={remoteOn && prefs.remoteStyle === 'bar' && !sheetLayout ? 150 : 104} />
        )}
      </div>
      {/* Announces what is on screen to screen readers. */}
      <div className="sr-only" role="status" aria-live="polite">
        {said || (javaMenu ? (bdjFrame ? t('Disc menu') : '') : pres?.kind === 'title' ? t('Playing {name}', { name: titleName }) : pres?.kind === 'menu' ? (inMenu ? tn('Disc menu, {count} option. Use the arrow keys and Enter.', 'Disc menu, {count} options. Use the arrow keys and Enter.', buttons.length) : t('Disc menu loading')) : '')}
      </div>
      {!mini && <SkipMark mark={skips.mark} />}
      {note && !mini && !fail && <div className="dp-note" aria-hidden="true">{note.text}</div>}
      {inserting && !mini && <InsertDisc poster={props.poster} title={heading} label={discName} onDone={insertDone} sound={prefs.driveSounds} />}
      {spin && !needClick && !inserting && pres?.media?.type === 'clip' && <div className="dp-center"><div className="dp-spinner" role="progressbar" aria-label={t('Loading')} /></div>}
      {needClick && !inserting && <div className="dp-bigplay"><button type="button" autoFocus aria-label={t('Play')} onClick={(e) => { e.stopPropagation(); setNeedClick(false); video.current?.play() }}><IconPlay /></button></div>}
      {stopped && !mini && <div className="dp-msg"><div className="box" role="status">{t('Stopped · press Play to continue')}</div></div>}
      {fail && (() => {
        const page = failurePage(fail)
        return (
          <div className="dp-msg" onClick={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()}>
            <div className="box" role="alert">
              <h2>{page.title}</h2>
              {page.next && <p>{page.next}</p>}
              {page.again && <><button type="button" className="dp-btn primary" autoFocus onClick={retry}>{page.again}</button>{' '}</>}
              <button type="button" className="dp-btn" autoFocus={!page.again} onClick={close}>{t('Back')}</button>
            </div>
          </div>
        )
      })()}
      {/* A disc's Java menu can take half a minute to come: its intros play first, and the film needn't wait for it. */}
      {bdjOn && (!bdjFrame || passKey) && !fail && !mini && pres?.kind !== 'stop' && (
        <div className="dp-starting" onClick={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()}>
          {!bdjFrame && <span role="status">{t('Starting the disc’s menu…')}</span>}
          {passKey && <button type="button" className="dp-btn" onMouseDown={(e) => e.preventDefault()} onClick={skipClip}>{t('Skip')}</button>}
          {!bdjFrame && <button type="button" className="dp-btn" onClick={() => act({ type: 'title', ttn: play })}>{t('Play movie')}</button>}
        </div>
      )}
      {pres?.kind === 'stop' && !fail && !mini && (
        <div className="dp-msg" onClick={(e) => e.stopPropagation()}><div className="box" role="status">
          <div style={{ marginBottom: 10 }}>{pres.reason || t('Playback stopped.')}</div>
          <button type="button" className="dp-btn" autoFocus onClick={(e) => { e.stopPropagation(); titleMenu() }}>{t('Title menu')}</button>{' '}
          <button type="button" className="dp-btn" onClick={(e) => { e.stopPropagation(); act({ type: 'title', ttn: play }) }}>{t('Play movie')}</button>{' '}
          <button type="button" className="dp-btn ghost" onClick={close}>{t('Back')}</button>
        </div></div>
      )}

      {mini ? (
        <>
          <MiniBar title={heading} subtitle={pres?.kind === 'title' ? titleName : t('{name} menu', { name: discName })} playing={st.playing} isTitle={pres?.kind === 'title'}
            onPlay={togglePlay} onPrev={() => onRemote('prev')} onNext={() => onRemote('next')}
            onMenu={menuKey} onTitleMenu={titleMenu} remoteOn={remoteOn} onRemote={() => setRemote(!remoteOn)} onExpand={() => props.onExpand?.()} onClose={close} />
          {remoteOn && <RemoteSheet docked onKey={onRemote} enabled={remoteEnabled} onClose={() => setRemote(false)} form={form} note={keysNote} why={why} />}
        </>
      ) : (
        <>
          <div className="dp-top" onClick={(e) => e.stopPropagation()}>
            <button type="button" className="dp-ibtn" onClick={back} title={t('Back (playback continues in the mini player)')} aria-label={t('Back')}><IconBack /></button>
            <div className="grow">
              <h1>{heading}</h1>
              <div className="sub">{headerSub}</div>
            </div>
            {javaMenu && <>
              <button type="button" className="dp-ibtn" onClick={() => volumeTo(loud.volume || 1, !loud.muted && loud.volume > 0)} title={t('Mute')} aria-label={t('Mute')} aria-pressed={loud.muted}>{loud.muted || loud.volume === 0 ? <IconMute /> : <IconVolume />}</button>
              <button type="button" className="dp-ibtn" onClick={() => toggleFullscreen(root.current)} title={t('Full screen (F)')} aria-label={t('Full screen')}><IconFull /></button>
            </>}
            {!javaMenu && <>
            {stereoWords && (
              <span className="dp-stereo-chip" role="group" aria-label={t('3D on: {mode}', { mode: stereoWords })}>
                <span aria-hidden="true">3D<span className="stereo-words">: {stereoWords}</span></span>
                <button type="button" className="dp-btn sm" onClick={() => update({ stereo: 'off' })}>{t('Turn off')}</button>
              </span>
            )}
            {remote.allowed && <button type="button" className="dp-ibtn" title={t('Play on another device')} aria-label={t('Play on another device')} aria-haspopup="dialog"
              onClick={() => remote.open({ item, title: heading, kind: 'video', stop: close, now: () => (isFeature ? { positionSec: pos(), ...tracksNow() } : {}) })}><IconDevices /></button>}
            {props.settings && <button type="button" className="dp-ibtn" onClick={() => setSettingsOpen((o) => !o)} title={t('Viewing settings')} aria-label={t('Viewing settings')} aria-haspopup="dialog" aria-expanded={settingsOpen}><IconSettings /></button>}
            <button type="button" className="dp-btn sm hide-narrow" onClick={titleMenu} title={t('Disc title menu (t)')}>{t('Title menu')}</button>
            <button type="button" className="dp-btn sm" onClick={menuKey} title={hasPopup || bdjOn ? t('Pop-up menu (m)') : t('Menu (m)')}><IconMenu /> {t('Menu')}</button>
            <button type="button" className="dp-ibtn" onClick={back} title={t('Mini player')} aria-label={t('Mini player')}><IconMini /></button>
            </>}
          </div>
          {javaMenu && !bdj?.pointer && !remoteOn && !fail && !onTv() && (
            // A press leaves the focus where it is, so the keyboard goes on being the disc's.
            <div className="dp-pad" role="group" aria-label={t('Disc menu')} onPointerDown={(e) => e.preventDefault()} onMouseDown={(e) => e.preventDefault()} onClick={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()}>
              <button type="button" tabIndex={-1} className="dp-ibtn u" aria-label={t('Up')} onClick={() => onRemote('up')}><IconUp /></button>
              <button type="button" tabIndex={-1} className="dp-ibtn l" aria-label={t('Left')} onClick={() => onRemote('left')}><IconLeft /></button>
              <button type="button" tabIndex={-1} className="dp-ibtn ok" aria-label={t('Enter')} onClick={() => onRemote('enter')}>OK</button>
              <button type="button" tabIndex={-1} className="dp-ibtn r" aria-label={t('Right')} onClick={() => onRemote('right')}><IconRight /></button>
              <button type="button" tabIndex={-1} className="dp-ibtn d" aria-label={t('Down')} onClick={() => onRemote('down')}><IconDown /></button>
            </div>
          )}
          {remoteOn && (sheetLayout
            ? <RemoteSheet onKey={onRemote} enabled={remoteEnabled} onClose={() => setRemote(false)} form={form} note={keysNote} why={why} />
            : (prefs.remoteStyle === 'bar' || prefs.remoteStyle === 'barBelow') && barAllowed()
              ? <RemoteBar below={prefs.remoteStyle === 'barBelow'} onKey={onRemote} enabled={remoteEnabled} note={keysNote} form={form} why={why} />
              : <RemoteFloat onKey={onRemote} enabled={remoteEnabled} onClose={() => setRemote(false)} form={form} note={keysNote} why={why} />)}
          {pres?.kind === 'title' && !javaMenu && (
            <Controls video={video} duration={title?.durationSec || 0} chapters={chapters} onSeek={seek} holdFilm={scenes.hold}
              chapterNames={names && names.ttn === title?.ttn ? names.names : undefined}
              chapterPic={title ? (n) => chapterPicUrl(base, item, title.ttn, n) : undefined}
              onPrev={() => seekChapter(-1)} onNext={() => seekChapter(1)} onTogglePlay={togglePlay}
              audio={title?.audio.length || 0} subtitles={title?.subtitles.length || 0} angles={title?.angles || 1} onPick={setPicker}
              mixes={title?.secondaryAudio?.length || 0} pips={title?.secondaryVideo?.length || 0}
              seekLocked={locked('seek') || locked('chapter')} skipLocked={locked('skip')}
              onVolume={volumeTo}
              speed={locked('seek') ? undefined : { now: speed, all: SPEEDS, pick: setSpeed }} onTitleMenu={titleMenu}
              showSeek={prefs.seekBar && !locked('seek')} showChapterMarks={prefs.chapterMarks}
              remoteOn={remoteOn} onRemote={() => setRemote(!remoteOn)} onFullscreen={() => toggleFullscreen(root.current)} />
          )}
          {pres?.kind !== 'title' && !javaMenu && (
            <div className="dp-bottom" onClick={(e) => e.stopPropagation()}>
              <div className="dp-ctl">
                <div className="dp-ctl-left">
                  <span className="muted hide-narrow">{inMenu ? t('Arrows / mouse to choose · Enter to select') : menu?.buttonsFromSec ? t('Waiting for the menu…') : ''}</span>
                </div>
                <div className="dp-ctl-right">
                  <button type="button" className="dp-btn sm" onClick={() => act({ type: 'resume' })}>{t('Resume')}</button>
                  <button type="button" className="dp-btn sm primary" onClick={() => act({ type: 'title', ttn: play })}><IconPlay /> {t('Play movie')}</button>
                  {!bdjOn && pres?.media?.type === 'clip' && !pres.media.loop && pres.media.stillSec !== 0 && <button type="button" className="dp-btn sm ghost" onClick={() => act({ type: 'ended' })}>{t('Skip')}</button>}
                  {!bdjOn && pres?.media?.type === 'clip' && (pres.media.loop || pres.media.stillSec === 0) && buttons.length === 0 && <button type="button" className="dp-btn sm ghost" onClick={() => act({ type: 'ended' })}>{t('Skip')}</button>}
                  {/* A picture held until the viewer acts, with nothing to press: a player's Play key goes on. */}
                  {pres?.media?.type === 'none' && (pres.media.stillSec ?? 0) < 0 && buttons.length === 0 && <button type="button" className="dp-btn sm ghost" onClick={() => act({ type: 'ended' })}>{t('Continue')}</button>}
                  <button type="button" className={'dp-btn sm remote-toggle' + (remoteOn ? ' primary' : '')} onClick={() => setRemote(!remoteOn)} aria-pressed={remoteOn} title={t('Show or hide the on-screen remote (r)')}>{t('Remote')}</button>
                  <button type="button" className="dp-ibtn" onClick={() => toggleFullscreen(root.current)} title={t('Full screen (F)')} aria-label={t('Full screen')}><IconFull /></button>
                </div>
              </div>
            </div>
          )}
          {settingsOpen && props.settings && <div className="dp-settings" onClick={(e) => e.stopPropagation()}>{props.settings(() => setSettingsOpen(false))}</div>}
          {picker && title && (
            <Picker heading={pickerText[picker].heading} hint={pickerText[picker].hint} tiles={tiles(picker)} onPick={(id) => pick(picker, id)} onClose={() => setPicker(null)} />
          )}
        </>
      )}
    </div>
  )
}

