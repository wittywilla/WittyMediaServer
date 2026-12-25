// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A live channel full screen, worked like a cable box: the banner at the bottom on every tune, channel up and down,
// numbers, the last channel, the mini guide, Info, recent channels and options. It draws over the player's picture
// and takes its keys first; the player plays. One thing is over the picture at a time.

import { forwardRef, useCallback, useEffect, useImperativeHandle, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from 'react'
import { useNavigate } from 'react-router-dom'
import { t } from '../../../i18n'
import { isBackKey } from '../../../ui/spatial'
import { toast } from '../../../ui/Toast'
import type { Http } from '../../api/http'
import { why } from '../../words'
import { StillWatching } from '../features/stillWatching'
import { pictureRect, type Rect } from '../stereo'
import { channelKey, numbered, onAt, stepTo, through, watched, type Channel, type ChannelLink, type Command, type Programme, type Row } from './channel'
import * as tv from './data'
import { IconBack, IconDown, IconFull, IconHistory, IconInfo, IconLock, IconMore, IconMute, IconPause, IconPlay, IconTv, IconUp, IconVolume } from '../../../icons'
import './cable.css'
import './cable-looks.css'
import { LOOKS } from '../../tv/looks'
import { keepTvLook } from '../../tvLook'
import { getModuleSettings, saveModuleSettings } from '../../api/client.generated'
import { ownVars, PALETTE, ROLES, SIZES, type Colors, type Role } from './ownLook'

export type CableProps = {
  http: Http
  link: ChannelLink
  /** The play's own name, until the guide has said the channel's. */
  title: string
  video: RefObject<HTMLVideoElement | null>
  root: RefObject<HTMLDivElement | null>
  tvMode: boolean
  paused: boolean
  /** No picture yet, or waiting for more. */
  waiting: boolean
  behind: boolean
  /** Where in what is kept, and how much is kept, seconds. */
  time: { now: number; duration: number }
  failed: string
  toggle: () => void
  seekBy: (s: number) => void
  seek: (to: number) => void
  backToLive: () => void
  close: () => void
  dock: () => void
  retry: () => void
  full?: { on: boolean; toggle: () => void }
  volume?: { muted: boolean; toggle: () => void }
  fill: boolean
  setFill: (fill: boolean) => void
  /** The chosen sound track's name, and the pickers, where there is a choice. */
  sound: string
  captions: boolean
  /** The programme on now has no subtitles, though they can be left on for one that has. */
  noSubtitles?: boolean
  onAudio?: () => void
  onSubtitles?: () => void
}
export type CableHandle = { key: (e: KeyboardEvent) => boolean }

type Panel = 'none' | 'banner' | 'mini' | 'recent' | 'info' | 'options'

// A press of a channel key starts the stream once the pressing stops; a number, after its last digit.
const SETTLE_MS = 500
const DIGITS_MS = 1300
const IDLE_MS = 4000
const LIST_IDLE_MS = 20_000
const STILL_MS = 4 * 3600 * 1000
const BANNER_CHOICES = [3, 5, 8, 0]

const kept = <T,>(name: string, or: T): T => { try { const v = localStorage.getItem('wms.cable.' + name); return v === null ? or : JSON.parse(v) as T } catch { return or } }
const keep = (name: string, value: unknown) => { try { localStorage.setItem('wms.cable.' + name, JSON.stringify(value)) } catch { /* a private window keeps nothing */ } }

const clockOf = (at: number) => new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit' }).format(new Date(at * 1000))
const span = (p: Programme) => `${clockOf(p.start)} – ${clockOf(p.end)}`

/** A control under the banner: its picture with its word. */
function Key({ icon, word, label, onClick, main, wide, info }: { icon: ReactNode; word: string; label?: string; onClick: () => void; main?: boolean; wide?: boolean; info?: boolean }) {
  return <button type="button" className={'cb-key' + (main ? ' cb-main' : '') + (wide ? ' cb-wide' : '') + (info ? ' cb-info-key' : '')} aria-label={label} onClick={onClick}><span aria-hidden="true">{icon}</span><small>{word}</small></button>
}

/** A row of the options. */
/** The TV themes, each with its name; the drawn picture of each is its own colours. */
// The nearest of `all` from `from` in an arrow's direction, by where they are drawn.
function beside(all: HTMLElement[], from: HTMLElement, key: string): HTMLElement | undefined {
  const a = from.getBoundingClientRect()
  const down = key === 'ArrowDown' ? 1 : key === 'ArrowUp' ? -1 : 0
  const right = key === 'ArrowRight' ? 1 : key === 'ArrowLeft' ? -1 : 0
  return all
    .map((el) => {
      const b = el.getBoundingClientRect()
      const x = b.x + b.width / 2 - (a.x + a.width / 2), y = b.y + b.height / 2 - (a.y + a.height / 2)
      const ahead = down ? y * down : x * right
      const off = down ? Math.abs(x) : Math.abs(y)
      return ahead > 4 && (down || off < a.height / 2) ? { el, far: ahead * 1000 + off } : null
    })
    .filter((c): c is { el: HTMLElement; far: number } => !!c)
    .sort((m, n) => m.far - n.far)[0]?.el
}

function Item({ label, value, onClick, first }: { label: string; value?: string; onClick: () => void; first?: boolean }) {
  return <button type="button" className="cb-item" data-first={first || undefined} onClick={onClick}><span>{label}</span>{value && <small>{value}</small>}</button>
}

export const CableBox = forwardRef<CableHandle, CableProps>(function CableBox(p, ref) {
  const { http, link, video, root } = p
  const navigate = useNavigate()
  const [panel, setPanel] = useState<Panel>('banner')
  const [bar, setBar] = useState(false)
  const [list, setList] = useState<Channel[]>([])
  const [row, setRow] = useState<Row | undefined>()
  const [around, setAround] = useState<Row[] | null>(null)
  const [info, setInfo] = useState<tv.Info | null>(null)
  const [recording, setRecording] = useState(false)
  const [picked, setPicked] = useState<Channel | null>(null)
  const [view, setView] = useState<'main' | 'sleep' | 'settings' | 'pad' | 'tracks' | 'looks' | 'colors' | 'color'>('main')
  // The TV theme: the one kept, and the one being looked at in the Look list, which Back puts away.
  const [theme, setTheme] = useState('')
  const [trying, setTrying] = useState<string | null>(null)
  // The person's own colours and size, and what is being looked at before one is chosen.
  const [colors, setColors] = useState<Colors>({})
  const [size, setSize] = useState('normal')
  const [role, setRole] = useState<Role>('guideColourBg')
  const [tryColor, setTryColor] = useState<string | null>(null)
  const [trySize, setTrySize] = useState<string | null>(null)
  useEffect(() => {
    getModuleSettings(http, link.module, { scope: 'person' }).then((got) => {
      const v = (got.values ?? {}) as Record<string, unknown>
      setColors(Object.fromEntries(ROLES.flatMap(([k]) => (typeof v[k] === 'string' && v[k] ? [[k, v[k]]] : []))))
      if (typeof v.guideDensity === 'string' && v.guideDensity) setSize(v.guideDensity)
    }, () => {})
  }, [http, link.module])
  const choosing = panel === 'options' && (view === 'looks' || view === 'colors' || view === 'color')
  const back = () => { setTryColor(null); setTrySize(null); setTrying(null); setView(view === 'color' ? 'colors' : view === 'colors' ? 'looks' : 'main') }
  const save = (values: Record<string, string>) => { saveModuleSettings(http, link.module, { values }, { scope: 'person' }).catch((e) => toast(why(e), { tone: 'danger' })) }
  const worn = (choosing && trying !== null ? trying : theme) || 'modern'
  const own = ownVars(worn, choosing && view === 'color' && tryColor !== null ? { ...colors, [role]: tryColor } : colors)
  const sized = (choosing && trySize) || size
  const [recentRows, setRecentRows] = useState<Record<string, Row>>({})
  // A phone held upright: the picture at the top, and everything else under it.
  const [under, setUnder] = useState<number | null>(null)
  const [typed, setTyped] = useState('')
  // This device's own choice, else what the guide says.
  const [chosenS, setBannerS] = useState<number | null>(() => kept<number | null>('banner', null))
  const [theirS, setTheirS] = useState(3)
  const bannerS = chosenS ?? theirS
  const [favOnly, setFavOnly] = useState(() => kept('favourites', false))
  const [recent, setRecent] = useState<string[]>(() => kept<string[]>('recent', []))
  const [sleepAt, setSleepAt] = useState<{ at: number; label: string } | null>(null)
  const [asking, setAsking] = useState(false)
  const [skew, setSkew] = useState(0)
  const [tick, setTick] = useState(0)
  const [note, setNote] = useState('')
  const [box, setBox] = useState<Rect | null>(null)
  const lastInput = useRef(Date.now())
  const settle = useRef(0)
  const stage = useRef<HTMLDivElement | null>(null)
  const panelEl = useRef<HTMLDivElement | null>(null)

  const now = Math.floor(Date.now() / 1000) + skew + tick * 0
  const key = picked?.key ?? link.channel
  const entry = list.find((c) => c.key === key)
  const shown: Row | undefined = row?.key === key ? row : entry ? { ...entry, programmes: [] } : undefined
  const on = onAt(shown, now)
  const failed = picked ? '' : link.failed || p.failed
  // Behind live, or on something from earlier: left and right move in it.
  const behind = p.behind || link.past
  const loading = !!picked || link.tuning || (p.waiting && !p.paused)

  useEffect(() => { const id = window.setInterval(() => setTick((n) => n + 1), 15_000); return () => window.clearInterval(id) }, [])
  const listed = useCallback(() => tv.channels(http, link.module).then(setList, () => {}), [http, link.module])
  useEffect(() => { void listed() }, [listed])

  // What is on the channel in view; asked again as programmes turn over.
  const titleOf = (p: Programme) => (p.back ? t('Back at {time}: {title}', { time: clockOf(p.back.start), title: p.back.title }) : p.title)
  const over = on.now ? on.now.end <= now : false
  useEffect(() => {
    let live = true
    tv.rows(http, link.module, { key }).then((g) => { if (live) { setSkew(g.now - Math.floor(Date.now() / 1000)); setRow(g.channels[0]); setTheirS(g.bannerSeconds ?? 3); setTheme(g.look ?? ''); keepTvLook(g.look ?? '') } }, () => {})
    return () => { live = false }
  }, [http, link.module, key, over, Math.floor(tick / 4)]) // eslint-disable-line react-hooks/exhaustive-deps

  // The channel that plays is kept as the newest of the recent ones, and the banner comes up for it.
  useEffect(() => {
    setPicked(null)
    setRecent((was) => { const next = watched(was, link.channel); keep('recent', next); return next })
    setPanel((was) => (was === 'none' ? 'banner' : was))
  }, [link.channel])
  useEffect(() => {
    // The buttons for a failed channel go away with it: the keys go back to the picture.
    if (!failed) { if (document.activeElement === document.body) root.current?.focus({ preventScroll: true }); return }
    setPanel('banner')
    // OK on a remote then tries again.
    const id = requestAnimationFrame(() => stage.current?.querySelector<HTMLElement>('[data-retry]')?.focus({ preventScroll: true }))
    return () => cancelAnimationFrame(id)
  }, [failed, root])

  const bannerUp = panel === 'banner'
  useEffect(() => {
    if (!bannerUp) return
    let live = true
    tv.recordings(http, link.module).then((all) => { if (live) setRecording(all.some((r) => r.status === 'recording' && r.channelKey === key)) }, () => {})
    return () => { live = false }
  }, [bannerUp, http, link.module, key])

  // The banner goes after its time, counted once there is a picture; a failure stays until something is done.
  useEffect(() => {
    if (!bannerUp || bar || loading || failed || !bannerS) return
    const id = window.setTimeout(() => setPanel((was) => (was === 'banner' ? 'none' : was)), bannerS * 1000)
    return () => window.clearTimeout(id)
  }, [bannerUp, bar, loading, failed, bannerS, key])
  // The lists put themselves away when left alone; Info stays while it is read.
  const [stirred, setStirred] = useState(0)
  const stir = useCallback(() => { lastInput.current = Date.now(); setStirred((n) => n + 1) }, [])
  useEffect(() => {
    if (panel !== 'mini' && panel !== 'recent' && panel !== 'options') return
    const id = window.setTimeout(() => setPanel('none'), LIST_IDLE_MS)
    return () => window.clearTimeout(id)
  }, [panel, stirred])
  useEffect(() => {
    if (!bar || panel !== 'none' && panel !== 'banner') return
    const id = window.setTimeout(() => { if (!stage.current?.querySelector('.cb-bar :focus-visible')) setBar(false) }, IDLE_MS)
    return () => window.clearTimeout(id)
  }, [bar, panel, stirred])

  const shut = useCallback(() => { setPanel('none'); requestAnimationFrame(() => root.current?.focus({ preventScroll: true })) }, [root])
  const open = (next: Panel) => { setPanel(next); if (next !== 'banner') setBar(false); if (next === 'options') { setView('main'); ask() } if (next === 'recent') looked() }
  const ask = () => {
    setInfo(null)
    tv.programme(http, link.module, key, on.now?.start !== undefined ? Math.max(on.now.start + 1, now) : now).then(setInfo, () => {})
  }
  const looked = () => {
    for (const k of recent.filter((x) => x !== key).slice(0, 5)) tv.rows(http, link.module, { key: k }).then((g) => { const r = g.channels[0]; if (r) setRecentRows((was) => ({ ...was, [k]: r })) }, () => {})
  }
  // A panel that opens takes the focus: the channel that plays, or its first button.
  useEffect(() => {
    if (panel === 'none' || panel === 'banner') return
    const id = requestAnimationFrame(() => (panelEl.current?.querySelector<HTMLElement>('[data-first]') ?? panelEl.current?.querySelector<HTMLElement>('button:not([disabled])'))?.focus({ preventScroll: true }))
    return () => cancelAnimationFrame(id)
  }, [panel, view, around, info])

  // To another channel: the banner says it at once; the stream starts when the pressing stops.
  const go = useCallback((c: Channel, wait = SETTLE_MS) => {
    window.clearTimeout(settle.current)
    setPicked(c.key === link.channel ? null : c)
    setPanel('banner')
    if (c.key === link.channel) return
    settle.current = window.setTimeout(() => link.tune(c.key), wait)
  }, [link])
  useEffect(() => () => window.clearTimeout(settle.current), [])
  const step = (by: 1 | -1) => { const c = stepTo(list, key, by, favOnly); if (c) go(c) }
  const last = () => { const k = recent.find((r) => r !== key); const c = list.find((x) => x.key === k); if (c) go(c, 0) }

  const dial = (number: string) => {
    const c = numbered(list, number)[0]
    setTyped('')
    if (c) go(c, 0)
    else setNote(t('No channel {number}', { number }))
  }
  useEffect(() => {
    if (!typed) return
    const id = window.setTimeout(() => dial(typed), DIGITS_MS)
    return () => window.clearTimeout(id)
  }, [typed, list]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { if (!note) return; const id = window.setTimeout(() => setNote(''), 3000); return () => window.clearTimeout(id) }, [note])

  const openMini = () => {
    const i = Math.max(0, list.findIndex((c) => c.key === key))
    const many = window.matchMedia('(max-width: 600px), (max-height: 520px)').matches || p.tvMode ? 4 : 5
    setAround(null)
    open('mini')
    const offset = Math.max(0, Math.min(i - (many >> 1), list.length - many))
    tv.rows(http, link.module, { offset, limit: many }).then((g) => setAround(g.channels), (e) => { toast(why(e), { tone: 'danger' }); shut() })
  }
  const openInfo = () => {
    setInfo(null)
    open('info')
    tv.programme(http, link.module, key, on.now?.start !== undefined ? Math.max(on.now.start + 1, now) : now).then(setInfo, (e) => { toast(why(e), { tone: 'danger' }); shut() })
  }
  const fullGuide = () => { setPanel('none'); navigate('/tv/guide') }

  const toLive = () => { if (link.past) link.tune(link.channel); else p.backToLive() }

  const does = (c: Command) => {
    if (c.do === 'banner') { open('banner'); if (p.tvMode || panel !== 'banner') setBar(false) }
    else if (c.do === 'step') step(c.by)
    else if (c.do === 'mini') openMini()
    else if (c.do === 'recent') open('recent')
    else if (c.do === 'info') (panel === 'info' ? shut() : openInfo())
    else if (c.do === 'options') open('options')
    else if (c.do === 'last') last()
    else if (c.do === 'digit') { setTyped((was) => (was + c.digit).slice(0, 8)); setPanel('none') }
    else toLive()
  }

  useImperativeHandle(ref, () => ({
    key: (e) => {
      if (e.ctrlKey || e.metaKey || e.altKey) return false
      stir()
      const trusted = e.nativeEvent.isTrusted
      const target = e.target as HTMLElement
      const onPicture = target === root.current
      const inPanel = !!panelEl.current?.contains(target)
      const eat = () => { e.preventDefault(); e.stopPropagation(); return true }
      if (e.key === 'Escape' || e.key === 'BrowserBack' || isBackKey(e)) {
        if (typed) { setTyped(''); return eat() }
        if (panel === 'options' && view !== 'main') { back(); return eat() }
        if (panel !== 'none' && panel !== 'banner') { shut(); return eat() }
        if (panel === 'banner' || bar) { setBar(false); shut(); return eat() }
        if (p.full?.on && e.key === 'Escape') return false
        fullGuide(); return eat()
      }
      if (typed && e.key === 'Enter') { dial(typed); return eat() }
      // A controller's buttons arrive as keys a page didn't get from a person's keyboard (ui/gamepad.ts): the shoulders
      // are the channels, View the last one, and A on the picture is the banner, as OK is.
      if (!trusted && (e.key === 'j' || e.key === 'l')) { step(e.key === 'l' ? 1 : -1); return eat() }
      if (!trusted && e.key === 't') { last(); return eat() }
      const ask = channelKey(!trusted && e.key === ' ' ? 'Enter' : e.key, document.dir === 'rtl')
      if (ask?.do === 'step' && (e.key.startsWith('Channel') || e.key.startsWith('Page'))) { does(ask); return eat() }
      if (inPanel) {
        // Inside a list the arrows move in it; the mini guide's own arrow again is the full guide.
        const all = [...(panelEl.current?.querySelectorAll<HTMLElement>('button:not([disabled]), select') ?? [])]
        const i = all.indexOf(target)
        const across = panel === 'info' || panel === 'options' || panel === 'recent'
        const by = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : !across ? 0 : (e.key === 'ArrowRight') === (document.dir !== 'rtl') && e.key.startsWith('Arrow') ? 1 : e.key.startsWith('Arrow') ? -1 : 0
        // A list laid out in two columns moves as it looks: up and down keep the column, left and right cross it.
        if (by && panel === 'options' && target.tagName !== 'SELECT' && all[i]) {
          const to = beside(all, all[i], e.key)
          if (to) { to.focus(); return eat() }
          if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') return eat()
        }
        if (by && target.tagName !== 'SELECT') { all[(i + by + all.length) % all.length]?.focus(); return eat() }
        if (panel === 'mini' && ask?.do === 'mini') { fullGuide(); return eat() }
        if (panel === 'recent' && ask?.do === 'recent') { shut(); return eat() }
        if (e.key === 'Enter' || e.key === ' ') return true
        if (ask?.do === 'info' || ask?.do === 'options') { shut(); return eat() }
        return false
      }
      // On a button of the bar, OK presses it and left and right go between them.
      if (!onPicture && (e.key === 'Enter' || e.key === ' ')) return true
      if (!onPicture && (e.key === 'ArrowLeft' || e.key === 'ArrowRight') && target.tagName !== 'INPUT') {
        const all = [...(stage.current?.querySelectorAll<HTMLElement>('.cb-bar button') ?? [])]
        const i = all.indexOf(target)
        if (i < 0) return false
        const by = (e.key === 'ArrowRight') === (document.dir !== 'rtl') ? 1 : -1
        all[(i + by + all.length) % all.length]?.focus(); return eat()
      }
      if (!onPicture && target.tagName === 'INPUT' && e.key.startsWith('Arrow')) return true
      // Behind live, left and right move in what is kept.
      if (behind && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) { p.seekBy(e.key === 'ArrowLeft' ? -10 : 30); return eat() }
      if (!ask) return false
      // Held, OK is the options.
      if (ask.do === 'banner' && e.repeat) { open('options'); return eat() }
      if (e.repeat && ask.do !== 'step' && ask.do !== 'digit') return eat()
      does(ask); return eat()
    },
  }))

  // The mouse and a finger: a press is the banner and the controls (it never pauses), a swipe up or down or the wheel
  // changes channel, a long press or the right button is the options.
  const act = useRef({ step, stir, open })
  act.current = { step, stir, open }
  useEffect(() => {
    const el = video.current
    const all = root.current
    if (!el || !all) return
    let down: { x: number; y: number; t: number; held: number; long: boolean } | null = null
    let wheeled = 0
    const start = (e: PointerEvent) => {
      if (e.button > 0) return
      down = { x: e.clientX, y: e.clientY, t: Date.now(), long: false, held: e.pointerType === 'mouse' ? 0 : window.setTimeout(() => { if (down) { down.long = true; act.current.open('options') } }, 500) }
    }
    const end = (e: PointerEvent) => {
      const d = down
      down = null
      if (!d) return
      window.clearTimeout(d.held)
      if (d.long) return
      act.current.stir()
      const dy = e.clientY - d.y, dx = e.clientX - d.x
      // A swipe from the screen's edge is the system's.
      if (e.pointerType !== 'mouse' && Math.abs(dy) > 60 && Math.abs(dy) > Math.abs(dx) && d.y > 24 && d.y < window.innerHeight - 24) { act.current.step(dy < 0 ? 1 : -1); return }
      if (Math.abs(dy) > 12 || Math.abs(dx) > 12) return
      setPanel((was) => (was === 'none' ? 'banner' : was === 'banner' && e.pointerType !== 'mouse' ? 'none' : was === 'banner' ? 'banner' : 'none'))
      setBar((was) => (e.pointerType === 'mouse' ? true : !was))
    }
    const move = (e: PointerEvent) => { if (e.pointerType === 'mouse') { act.current.stir(); setBar(true) } }
    const wheel = (e: WheelEvent) => {
      if ((e.target as Element).closest('.cb-panel')) return
      e.preventDefault()
      if (Math.abs(e.deltaY) < 8 || e.timeStamp - wheeled < 180) return
      wheeled = e.timeStamp
      act.current.step(e.deltaY < 0 ? 1 : -1)
    }
    const menu = (e: MouseEvent) => { e.preventDefault(); act.current.open('options') }
    el.addEventListener('pointerdown', start); el.addEventListener('pointerup', end); el.addEventListener('contextmenu', menu)
    all.addEventListener('pointermove', move); all.addEventListener('wheel', wheel, { passive: false })
    el.style.touchAction = 'none'
    return () => {
      el.removeEventListener('pointerdown', start); el.removeEventListener('pointerup', end); el.removeEventListener('contextmenu', menu)
      all.removeEventListener('pointermove', move); all.removeEventListener('wheel', wheel)
      el.style.touchAction = ''
    }
  }, [video, root])

  // Over the picture's own area, not the screen's edges; the whole screen where the picture is only a strip of it.
  useEffect(() => {
    const el = video.current
    if (!el) return
    const measure = () => { const r = pictureRect(el); setBox(r && r.height >= 380 ? r : null) }
    measure()
    el.addEventListener('loadedmetadata', measure); el.addEventListener('resize', measure)
    const seen = typeof ResizeObserver === 'function' ? new ResizeObserver(measure) : null
    seen?.observe(el)
    return () => { el.removeEventListener('loadedmetadata', measure); el.removeEventListener('resize', measure); seen?.disconnect() }
  }, [video])

  // Subtitles move up above whatever lies over the bottom of the picture.
  const covering = panel !== 'none' || bar
  useEffect(() => {
    const el = video.current
    if (!el || !covering) return
    const moved = new Set<VTTCue>()
    const lift = () => {
      const top = Math.min(...[...(stage.current?.querySelectorAll('.cb-panel, .cb-bar') ?? [])].map((x) => x.getBoundingClientRect().top), Infinity)
      const picture = el.getBoundingClientRect()
      if (!Number.isFinite(top) || !picture.height) return
      const shownAt = pictureRect(el) ?? { top: 0, height: picture.height, left: 0, width: 0 }
      const line = Math.max(8, Math.min(92, ((top - picture.top - shownAt.top) / shownAt.height) * 100 - 4))
      for (const track of el.textTracks) {
        if (track.mode !== 'showing') continue
        for (const cue of track.activeCues ?? []) {
          const c = cue as VTTCue
          if (!('line' in c)) continue
          c.snapToLines = false; c.line = line; c.lineAlign = 'end'; moved.add(c)
        }
      }
    }
    const id = window.setInterval(lift, 250)
    lift()
    return () => { window.clearInterval(id); for (const c of moved) { c.snapToLines = true; c.line = 'auto'; c.lineAlign = 'start' } }
  }, [video, covering, panel])

  // The sleep timer, and "are you still watching?" after hours without a touch.
  useEffect(() => {
    const id = window.setInterval(() => {
      if (sleepAt && Date.now() >= sleepAt.at) p.close()
      else if (Date.now() - lastInput.current > STILL_MS) setAsking(true)
    }, 5000)
    return () => window.clearInterval(id)
  }, [sleepAt, p.close])
  const sleep = (minutes: number, label: string) => {
    setSleepAt(minutes < 0 ? (on.now ? { at: ((on.now.back?.end ?? on.now.end) - skew) * 1000, label } : null) : minutes ? { at: Date.now() + minutes * 60_000, label } : null)
    shut()
  }

  const faves = !!entry?.favourite
  const setFavourite = () => tv.favourite(http, link.module, key, !faves).then(() => listed(), (e) => toast(why(e), { tone: 'danger' }))
  const doRecord = (x: Programme) => tv.record(http, link.module, key, x.title, x.sub ?? '', x.start, x.end).then(() => { toast(t('Recording is set')); setRecording(true) }, (e) => toast(why(e), { tone: 'danger' }))

  const name = shown?.name ?? p.title
  // Today needs no day, and the same channel no number.
  const again = (info?.schedule ?? []).filter((s) => !s.this && s.start > now).slice(0, 3).map((s) => {
    const at = new Date(s.start * 1000)
    const when = at.toDateString() === new Date(now * 1000).toDateString() ? clockOf(s.start) : new Intl.DateTimeFormat(undefined, { weekday: 'short', hour: 'numeric', minute: '2-digit' }).format(at)
    return String(s.number) === String(shown?.number) ? when : `${when} (${t('channel {number}', { number: s.number })})`
  })
  const controls = bar && (panel === 'none' || panel === 'banner')
  // One progress line: the programme's, or in its place the seek line while paused or behind live.
  const seeking = controls && (behind || p.paused) && p.time.duration > 0
  const style = under === null && box ? { left: box.left, top: box.top, width: box.width, height: box.height } : undefined
  useEffect(() => {
    const el = video.current
    const upright = window.matchMedia('(max-width: 700px) and (orientation: portrait)')
    const place = () => {
      root.current?.classList.toggle('cb-upright', upright.matches)
      setUnder(upright.matches ? Math.round(window.innerWidth * (el?.videoWidth ? el.videoHeight / el.videoWidth : 9 / 16)) : null)
    }
    place()
    window.addEventListener('resize', place); el?.addEventListener('resize', place); el?.addEventListener('loadedmetadata', place)
    return () => { window.removeEventListener('resize', place); el?.removeEventListener('resize', place); el?.removeEventListener('loadedmetadata', place) }
  }, [video, root])
  const hits = typed ? numbered(list, typed) : []

  return (
    <div ref={stage} className={'cb' + (p.tvMode ? ' cb-tv' : '')} style={{ ...style, ...own }} data-look={own && worn === 'modern' ? 'own' : (choosing && trying !== null ? trying : theme) || undefined} data-own-bg={own?.['--tv-panel'] ? '' : undefined} data-own-live={own?.['--tv-live'] ? '' : undefined} data-size={sized === 'normal' ? undefined : sized}>
      {typed && <div className="cb-dial" role="status"><strong>{typed}</strong>{hits.length ? <ul>{hits.map((c) => <li key={c.key}><b>{c.number}</b> <bdi>{c.name}</bdi></li>)}</ul> : <p>{t('No channel {number}', { number: typed })}</p>}</div>}
      {note && !typed && <div className="cb-dial" role="status"><p>{note}</p></div>}
      {sleepAt && panel === 'banner' && <div className="cb-sleep" role="status">{t('Sleep timer: {time}', { time: sleepAt.label })}</div>}
      <div className="cb-low" style={under === null ? undefined : { insetBlockStart: `calc(env(safe-area-inset-top) + ${under}px)` }}>
        {(panel === 'banner' || controls) && (
          <div className="cb-panel cb-dock">
            {panel === 'banner' && (
              <div className="cb-banner" role="region" aria-label={t('Channel')}>
                <div className="cb-tile">{shown?.logo ? <img src={shown.logo} alt="" onError={(e) => { e.currentTarget.style.visibility = 'hidden' }} /> : <b aria-hidden="true">{shown?.number}</b>}</div>
                <div className="cb-what" aria-live="polite">
                  <p className="cb-channel">{shown?.logo ? <b>{shown.number}</b> : <span className="sr-only">{shown?.number}</span>} <bdi>{name}</bdi></p>
                  {failed ? <p className="cb-failed" role="alert">{failed}</p> : <>
                    <p className="cb-title">{on.now?.locked && <IconLock aria-label={t('Locked')} />}<bdi>{on.now ? titleOf(on.now) : loading ? t('Tuning…') : ''}</bdi>{on.now?.rating && <span className="cb-badge">{on.now.rating}</span>}{on.now?.sub && <bdi className="cb-sub">{on.now.sub}</bdi>}</p>
                    {on.now && <p className="cb-times"><span>{clockOf(on.now.start)}</span>{seeking ? <span aria-hidden="true">–</span> : <span className="cb-line"><span style={{ inlineSize: through(on.now, now) * 100 + '%' }} /></span>}<span>{clockOf(on.now.end)}</span></p>}
                    {on.next && <p className="cb-next">{t('Next {time}: {title}', { time: clockOf(on.next.start), title: on.next.title })}</p>}
                    {link.past && <p className="cb-next">{t('From the start')}</p>}
                    {shown?.notices?.map((n) => <p key={n} className="cb-next">{n}</p>)}
                  </>}
                </div>
                <div className="cb-side">
                  <span className="cb-clock">{clockOf(now)}</span>
                  <span className="cb-badges">
                    {shown?.hd && <span className="cb-badge">{t('HD')}</span>}
                    {p.sound && <span className="cb-badge">{p.sound}</span>}
                    {p.captions && <span className="cb-badge">{t('Captions')}</span>}
                    {recording && <span className="cb-badge cb-rec">{t('Recording')}</span>}
                    {behind && <span className="cb-badge">{t('Behind live')}</span>}
                  </span>
                  {failed && <span className="cb-acts">
                    <button type="button" className="ap-pill ap-accent" data-retry onClick={link.failed ? link.retry : p.retry}>{t('Try again')}</button>
                    <button type="button" className="ap-pill" data-first onClick={() => step(1)}>{t('Next channel')}</button>
                    <button type="button" className="ap-pill" onClick={p.dock}>{t('Back')}</button>
                  </span>}
                </div>
              </div>
            )}
            {seeking && <input type="range" className="ap-seek cb-seek" min={0} max={Math.round(p.time.duration)} value={Math.round(p.time.now)} aria-label={t('Seek')} onChange={(e) => p.seek(Number(e.target.value))} />}
            {controls && (
              <div className="cb-bar" role="toolbar" aria-label={t('Channel controls')}>
                <div className="cb-side-a">
                  <Key icon={<IconBack />} word={t('Back')} onClick={p.dock} />
                  <Key icon={<IconTv />} word={t('Guide')} onClick={openMini} />
                  <span className="cb-pair">
                    <Key icon={<IconDown />} word="CH −" label={t('Channel down')} onClick={() => step(-1)} />
                    <Key icon={<IconUp />} word="CH +" label={t('Channel up')} onClick={() => step(1)} />
                  </span>
                </div>
                <Key main icon={p.paused ? <IconPlay /> : <IconPause />} word={p.paused ? t('Play') : t('Pause')} onClick={() => { stir(); p.toggle() }} />
                <div className="cb-side-b">
                  {behind && <Key icon={<IconUp />} word={t('Live')} label={t('Back to live')} onClick={toLive} />}
                  <Key info icon={<IconInfo />} word={t('Info')} onClick={openInfo} />
                  <Key wide icon={<IconHistory />} word={t('Recent')} onClick={() => open('recent')} />
                  <Key icon={<IconMore />} word={t('Options')} onClick={() => open('options')} />
                  {p.volume && <Key wide={!p.volume.muted} icon={p.volume.muted ? <IconMute /> : <IconVolume />} word={p.volume.muted ? t('Unmute') : t('Mute')} onClick={p.volume.toggle} />}
                  {p.full && <Key wide icon={<IconFull />} word={t('Full screen')} label={p.full.on ? t('Leave full screen') : t('Full screen')} onClick={p.full.toggle} />}
                </div>
              </div>
            )}
          </div>
        )}
        {panel === 'mini' && (
          <div ref={panelEl} className="cb-panel cb-mini" role="dialog" aria-label={t('Mini guide')}>
            {around && <div className="cb-head" aria-hidden="true"><span>{clockOf(now)}</span><span>{t('Now')}</span><span className="cb-then">{t('Next')}</span><span className="cb-later">{t('Later')}</span></div>}
            {!around ? <p className="cb-wait">{t('Loading…')}</p> : around.map((c) => {
              const at = onAt(c, now)
              return (
                <button key={c.key} type="button" data-first={c.key === key || undefined} aria-current={c.key === link.channel || undefined} className="cb-row" onClick={() => { shut(); go(c, 0) }}>
                  <span className="cb-ch"><b>{c.number}</b><bdi>{c.name}</bdi></span>
                  <span className="cb-now"><bdi>{at.now?.locked && <IconLock aria-hidden />} {at.now ? titleOf(at.now) : '—'}</bdi>{at.now && (at.now.locked || !at.now.back) && <small>{at.now.locked ? t('Locked') : t('{n} min left', { n: Math.max(1, Math.round((at.now.end - now) / 60)) })}</small>}<span className="cb-line"><span style={{ inlineSize: through(at.now, now) * 100 + '%' }} /></span></span>
                  <span className="cb-then">{at.next && <><bdi>{at.next.title}</bdi><small>{clockOf(at.next.start)}</small></>}</span>
                  <span className="cb-later">{at.later && <><bdi>{at.later.title}</bdi><small>{clockOf(at.later.start)}</small></>}</span>
                </button>
              )
            })}
            <div className="cb-foot"><button type="button" className="ap-pill" onClick={fullGuide}>{t('Full guide')}</button></div>
          </div>
        )}
        {panel === 'recent' && (
          <div ref={panelEl} className="cb-panel cb-recent" role="dialog" aria-label={t('Recent channels')}>
            <h2>{t('Recent channels')}</h2>
            {recent.filter((k) => k !== key).slice(0, 5).map((k) => list.find((c) => c.key === k)).filter((c): c is Channel => !!c).map((c) => {
              const at = onAt(recentRows[c.key], now).now
              return (
                <button key={c.key} type="button" className="cb-card" onClick={() => { shut(); go(c, 0) }}>
                  <span className="cb-shot">{at?.picture ? <img src={at.picture} alt="" /> : at?.locked ? <IconLock aria-hidden /> : <b aria-hidden="true">{c.number}</b>}</span>
                  <span className="cb-ch2"><b>{c.number}</b> <bdi>{c.name}</bdi></span>
                  <bdi className="cb-on">{at ? (at.locked ? t('Locked') : titleOf(at)) : '…'}</bdi>
                </button>
              )
            })}
            {recent.filter((k) => k !== key).length === 0 && <p className="cb-wait">{t('Nothing here yet.')}</p>}
            <div className="cb-foot"><button type="button" className="ap-pill" onClick={shut}>{t('Close')}</button></div>
          </div>
        )}
        {panel === 'info' && (
          <div ref={panelEl} className="cb-panel cb-info" role="dialog" aria-label={t('Info')}>
            {!info ? <p className="cb-wait">{t('Loading…')}</p> : <>
              <p className="cb-channel"><b>{shown?.number}</b> <bdi>{name}</bdi></p>
              <h2><bdi>{info.programme.title}</bdi></h2>
              <p className="cb-next">{[info.programme.sub, !info.programme.sub && info.programme.season !== undefined && info.programme.episode !== undefined ? t('S{season} · E{episode}', { season: info.programme.season, episode: info.programme.episode }) : '', span(info.programme as Programme), info.programme.rating, info.programme.genre, info.programme.year || ''].filter(Boolean).join(' · ')}</p>
              <div className="cb-scroll">
                {(info.programme.description ?? info.programme.desc) && <p>{info.programme.description ?? info.programme.desc}</p>}
                {!!info.credits?.cast?.length && <p className="cb-next">{t('Cast: {names}', { names: info.credits.cast.slice(0, 6).map((c) => c.name).join(', ') })}</p>}
                {again.length > 0 && <p className="cb-next">{t('On again: {times}', { times: again.join(', ') })}</p>}
              </div>
            </>}
            <div className="cb-acts">
              {info?.actions.record && <button type="button" className="ap-pill" onClick={() => void doRecord(info.programme as Programme)}>{t('Record')}</button>}
              {info?.actions.remind && <button type="button" className="ap-pill" disabled={info.actions.reminded} onClick={() => void tv.remind(http, link.module, key, info.programme.title, info.programme.start).then(() => { toast(t('Reminder set')); shut() }, (e) => toast(why(e), { tone: 'danger' }))}>{info.actions.reminded ? t('Reminder set') : t('Remind me')}</button>}
              {info?.actions.fromStart && <button type="button" className="ap-pill" onClick={() => { shut(); link.tune(`${key}@${info.programme.start}-${info.programme.end}`) }}>{t('Start over')}</button>}
              {!!info?.library?.itemId && <button type="button" className="ap-pill" data-first onClick={() => navigate('/item/' + info.library!.itemId)}>{t('Open the title')}</button>}
              <button type="button" className="ap-pill" data-first={!info?.library?.itemId || undefined} onClick={shut}>{t('Close')}</button>
            </div>
          </div>
        )}
        {panel === 'options' && (
          <div ref={panelEl} className="cb-panel cb-options" role="dialog" aria-label={t('Options')}>
            {view === 'main' && <p className="cb-channel"><b>{shown?.number}</b> <bdi>{name}</bdi></p>}
            {view === 'main' && <div className="cb-menu">
              {info?.actions.record && <Item first label={t('Record')} onClick={() => { void doRecord(info.programme as Programme); shut() }} />}
              {info?.actions.fromStart && <Item label={t('Start over')} onClick={() => { shut(); link.tune(`${key}@${info.programme.start}-${info.programme.end}`) }} />}
              <Item first={!info?.actions.record} label={t('Subtitles and sound')} onClick={() => { if (p.onAudio || p.onSubtitles) setView('tracks'); else setNote(t('One sound track and no subtitles here.')) }} />
              <Item label={t('Sleep timer')} value={sleepAt?.label ?? t('Off')} onClick={() => setView('sleep')} />
              <Item label={t('Info')} onClick={openInfo} />
              <Item label={t('Go to channel')} onClick={() => setView('pad')} />
              <Item label={t('Recent channels')} onClick={() => open('recent')} />
              <Item label={faves ? t('Remove from favorites') : t('Add to favorites')} onClick={setFavourite} />
              <Item label={t('Channel settings')} onClick={() => setView('settings')} />
              <Item label={t('Look')} value={LOOKS.find(([id]) => id === theme)?.[1]} onClick={() => { setTrying(null); setTrySize(null); setView('looks') }} />
              <hr />
              {/* Playing and moving about are not settings: a group of their own. */}
              {(p.tvMode || behind) && <div className="cb-menu cb-transport">
                {p.tvMode && <Item label={p.paused ? t('Play') : t('Pause')} onClick={() => { p.toggle(); shut() }} />}
                {p.tvMode && <Item label={t('Back {n} seconds', { n: 10 })} onClick={() => p.seekBy(-10)} />}
                {behind && <Item label={t('Back to live')} onClick={() => { toLive(); shut() }} />}
              </div>}
              {(p.tvMode || behind) && <hr />}
              <Item label={t('Stop watching')} onClick={p.close} />
              <Item label={t('Close')} onClick={shut} />
            </div>}
            {view === 'tracks' && <div className="cb-menu">
              {p.onAudio && <Item first label={t('Audio & language')} onClick={() => { shut(); p.onAudio!() }} />}
              {p.noSubtitles && <p className="cb-note">{t('This programme has no subtitles')}</p>}
              {p.onSubtitles && <Item first={!p.onAudio} label={t('Subtitles')} onClick={() => { shut(); p.onSubtitles!() }} />}
              <Item label={t('Back')} onClick={() => setView('main')} />
            </div>}
            {view === 'sleep' && <div className="cb-menu" role="group" aria-label={t('Sleep timer')}>
              {[0, 15, 30, 60, 90, -1].map((n) => <Item key={n} first={n === 0} label={n === 0 ? t('Off') : n < 0 ? t('End of this programme') : t('{n} minutes', { n })} onClick={() => { sleep(n, n === 0 ? t('Off') : n < 0 ? t('End of this programme') : t('{n} minutes', { n })); setView('main') }} />)}
              <Item label={t('Back')} onClick={() => setView('main')} />
            </div>}
            {choosing && <h2 className="cb-title">{t(view === 'looks' ? 'Look' : view === 'colors' ? 'Colors' : ROLES.find(([k]) => k === role)![1])}</h2>}
            {view === 'looks' && <div className="cb-menu cb-looks" role="group" aria-label={t('Look')}>
              {LOOKS.map(([id, name]) => <button key={id} type="button" className="cb-item cb-look" data-first={id === (theme || 'modern') || undefined} aria-pressed={id === (theme || 'modern')}
                onFocus={() => { setTrying(id); setTrySize(null) }} onPointerEnter={() => setTrying(id)}
                onClick={() => {
                  setTheme(id); keepTvLook(id); setTrySize(null); setView('main')
                  save({ guideTheme: id })
                }}>
                <span className="cb-swatch" data-look={id} aria-hidden="true"><i /><i /><i /></span><span>{name}</span>
              </button>)}
            </div>}
            {view === 'looks' && <div className="cb-sizes" role="group" aria-label={t('Size')}>
              {SIZES.map(([id, name]) => <button key={id} type="button" className="cb-item" aria-pressed={id === size} onFocus={() => { setTrying(null); setTrySize(id) }}
                onClick={() => { setSize(id); setTrySize(null); save({ guideDensity: id }) }}><span>{t(name)}</span></button>)}
            </div>}
            {view === 'looks' && <div className="cb-menu cb-looks-back"><Item label={t('Colors')} onClick={() => { setTrySize(null); setTrying(null); setView('colors') }} /><Item label={t('Back')} onClick={back} /></div>}
            {view === 'colors' && <div className="cb-menu" role="group" aria-label={t('Colors')}>
              {ROLES.map(([k, name], i) => <button key={k} type="button" className="cb-item cb-role" data-first={i === 0 || undefined} onClick={() => { setRole(k); setTryColor(null); setView('color') }}>
                <span>{t(name)}</span><small>{colors[k] ? <i className="cb-dot" style={{ background: colors[k] }} aria-hidden="true" /> : null}{colors[k] ? t(PALETTE.find(([c]) => c === colors[k])?.[1] ?? 'Your own') : t('From the look')}</small>
              </button>)}
              {ROLES.some(([k]) => colors[k]) && <Item label={t('All from the look')} onClick={() => { setColors({}); save(Object.fromEntries(ROLES.map(([k]) => [k, '']))) }} />}
              <Item label={t('Back')} onClick={back} />
            </div>}
            {view === 'color' && <div className="cb-menu cb-swatches" role="group" aria-label={t(ROLES.find(([k]) => k === role)![1])}>
              {[['', 'From the look'] as const, ...PALETTE].map(([c, name]) => <button key={c} type="button" className="cb-item cb-role" data-first={c === (colors[role] ?? '') || undefined} aria-pressed={c === (colors[role] ?? '')}
                onFocus={() => setTryColor(c)} onPointerEnter={() => setTryColor(c)}
                onClick={() => { setColors({ ...colors, [role]: c || undefined }); setTryColor(null); setView('colors'); save({ [role]: c }) }}>
                <span>{c ? <i className="cb-dot" style={{ background: c }} aria-hidden="true" /> : null}{t(name)}</span>
              </button>)}
              <Item label={t('Back')} onClick={back} />
            </div>}
            {view === 'settings' && <div className="cb-menu">
              <Item first label={t('Channel up and down')} value={favOnly ? t('Favorites only') : t('All channels')} onClick={() => { keep('favourites', !favOnly); setFavOnly(!favOnly) }} />
              <Item label={t('Banner stays')} value={bannerS ? t('{n} seconds', { n: bannerS }) : t('Until dismissed')} onClick={() => { const v = BANNER_CHOICES[(BANNER_CHOICES.indexOf(bannerS) + 1) % BANNER_CHOICES.length]; keep('banner', v); setBannerS(v) }} />
              <Item label={t('Picture')} value={p.fill ? t('Fill the screen') : t('Fit')} onClick={() => p.setFill(!p.fill)} />
              <Item label={t('Back')} onClick={() => setView('main')} />
            </div>}
            {view === 'pad' && <>
              <div className="cb-pad" role="group" aria-label={t('Channel number')}>
                {['1', '2', '3', '4', '5', '6', '7', '8', '9', '.', '0'].map((d) => <button key={d} type="button" data-first={d === '1' || undefined} className="ap-pill" onClick={() => { stir(); setTyped((was) => (was + d).slice(0, 8)) }}>{d}</button>)}
                <button type="button" className="ap-pill" onClick={last}>{t('Last')}</button>
              </div>
              <div className="cb-menu"><Item label={t('Back')} onClick={() => setView('main')} /></div>
            </>}
          </div>
        )}
      </div>
      {asking && <StillWatching onGoOn={() => { setAsking(false); stir(); root.current?.focus({ preventScroll: true }) }} onStop={p.close} />}
    </div>
  )
})
