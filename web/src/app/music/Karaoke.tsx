// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Karaoke for one song, over the whole player. The singer comes out two ways: the server's separated parts, played in
// time with the song (which is silent meanwhile), or, until there are any, a quick version made from the song as it
// plays. The first view holds what singing needs: the words, previous, play, next and the Voice switch. All else is
// behind More.
import { useCallback, useEffect, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from 'react'
import { t, tx } from '../../i18n'
import { IconClose, IconFull, IconNext, IconPause, IconPlay, IconPrev } from '../../icons'
import { useTvMode } from '../../tvmode/mode'
import { Button, IconButton } from '../../ui/Button'
import { Segmented } from '../../ui/Choice'
import { Select, Switch } from '../../ui/Field'
import { Sheet, useBackCloses } from '../../ui/Overlay'
import { isBackKey } from '../../ui/spatial'
import { getKaraoke, getLyrics, playStemPath, prepareKaraoke, setLyricsOffset, type KaraokeState, type Lyrics } from '../api/client.generated'
import { BASE, Failed, type Http } from '../api/http'
import { lineAt, placeOf, unsettled } from '../player/lyrics'
import { useMe } from '../session'
import { Spinner } from '../ui/parts'
import { why } from '../words'
import { coverUrl } from './cover'
import { useMedia } from '../../ui/useMedia'
import { useIdle } from './idle'
import { BEHIND, type MusicPrefs } from './look'
import { karaokeOffered, partLevel } from './model'
import { LEVELS, type Levels } from './prefs'
import { openStage, type Live, type Stage } from './stage'
import type { Engine } from './useEngine'
import { waysOf } from './ways'
import { VoiceFxPanel } from './VoiceFxPanel'
import { decodeFx, encodeFx, fxKey, isOff, type Fx } from './voiceFx'
import './karaoke.css'

const WHOLE_MAX_S = 15 * 60
/** How far the parts may be from the song before they are started again. */
const ADRIFT_S = 0.04

/**
 * The parts decoded whole, played by the audio engine in time with the song, and started again when it pauses, moves or
 * they have wandered. `gains` is null until every part is decoded; `failed` says to stream them instead.
 */
function useDecoded(http: Http, itemId: string, stage: Stage | null, k: KaraokeState | null, media: RefObject<HTMLAudioElement | null>) {
  const [got, setGot] = useState<{ key: string; gains: Map<string, GainNode> | null } | null>(null)
  const key = stage && k ? itemId + ':' + k.way + ':' + k.version : ''
  useEffect(() => {
    if (!key || !stage || !k) return
    const abort = new AbortController()
    let stop = () => {}
    void (async () => {
      const parts = await Promise.all(k.stems.map(async (part) => {
        const gain = stage.part(part.role === 'vocals' || part.role === 'full')
        const bytes = await (await http.raw('GET', playStemPath(itemId, part.name, { way: k.way || undefined }), undefined, { signal: abort.signal })).arrayBuffer()
        return { name: part.name, gain, buffer: await gain.context.decodeAudioData(bytes) }
      }))
      const m = media.current
      if (abort.signal.aborted || !m || !parts.length) return
      const ctx = parts[0].gain.context
      let sources: AudioBufferSourceNode[] = [], from = 0, at = 0
      const halt = () => { sources.forEach((s) => { s.stop(); s.disconnect() }); sources = [] }
      const start = () => {
        halt()
        if (m.paused || m.ended) return
        from = m.currentTime; at = ctx.currentTime + 0.02
        sources = parts.map((p) => {
          const s = ctx.createBufferSource()
          s.buffer = p.buffer
          s.connect(p.gain)
          s.start(at, Math.min(p.buffer.duration, from + 0.02))
          return s
        })
      }
      const events = ['playing', 'pause', 'seeked', 'waiting', 'ratechange', 'ended', 'emptied']
      const follow = (e: Event) => { if (e.type === 'playing' || e.type === 'seeked') start(); else halt() }
      events.forEach((e) => m.addEventListener(e, follow))
      const watch = window.setInterval(() => {
        if (sources.length && Math.abs(from + Math.max(0, ctx.currentTime - at - 0.02) - m.currentTime) > ADRIFT_S) start()
      }, 2000)
      stop = () => { window.clearInterval(watch); events.forEach((e) => m.removeEventListener(e, follow)); halt() }
      start()
      setGot({ key, gains: new Map(parts.map((p) => [p.name, p.gain])) })
    })().catch(() => { if (!abort.signal.aborted) setGot({ key, gains: null }) })
    return () => { abort.abort(); stop(); setGot(null) }
  }, [key, stage]) // eslint-disable-line react-hooks/exhaustive-deps
  const mine = got && got.key === key ? got : null
  return { gains: mine?.gains ?? null, failed: !!mine && !mine.gains }
}

/** Asks for the chosen way, and without it where this song can't have that one. */
async function byWay(way: string, ask: (query: { way?: string }) => Promise<KaraokeState>) {
  try { return await ask(way ? { way } : {}) } catch (e) { if (way && e instanceof Failed && e.status === 400) return ask({}); throw e }
}

/** What the server has for a song, asked again while it is being made. Null until it says, and where it can't. */
export function useKaraoke(http: Http, itemId: string | null, way: string) {
  // Kept with the song it is about, so one song's parts are never taken for the next one's.
  const [got, setGot] = useState<{ item: string; state: KaraokeState } | null>(null)
  const state = got && got.item === itemId ? got.state : null
  const [problem, setProblem] = useState<unknown>(null)
  const [asks, setAsks] = useState(0)
  useEffect(() => { setProblem(null) }, [itemId])
  useEffect(() => {
    if (!itemId) return
    let on = true, timer = 0, known = false, pause = 3
    const ask = async () => {
      try {
        const now = await byWay(way, (query) => getKaraoke(http, itemId, query))
        if (!on) return
        known = true
        pause = 3
        setGot({ item: itemId, state: now })
        if (now.pollSeconds > 0) timer = window.setTimeout(ask, Math.max(1, Math.min(60, now.pollSeconds)) * 1000)
      } catch {
        // A server that never answered has no karaoke to offer; one that did is asked again, less and less often.
        if (on && known) { timer = window.setTimeout(ask, pause * 1000); pause = Math.min(30, pause * 2) }
      }
    }
    void ask()
    return () => { on = false; window.clearTimeout(timer) }
  }, [http, itemId, asks, way])
  const prepare = async () => {
    if (!itemId) return
    setProblem(null)
    try { setGot({ item: itemId, state: await byWay(way, (query) => prepareKaraoke(http, itemId, { quick: true, ...query })) }); setAsks((n) => n + 1) } catch (e) { setProblem(e) }
  }
  return { state: karaokeOffered(state) ? state : null, problem, prepare }
}

export type KaraokeHook = ReturnType<typeof useKaraoke>

export const GUIDE = 0.35
/** How long each way plays when two are compared. */
const TRY_MS = 20000
/** A line after a break this long is counted in. */
const BREAK_MS = 5000
const COUNT_MS = 3000
const TIMING_MS = 100
const KEY_STEPS = 6

type Props = {
  http: Http; itemId: string; karaoke: KaraokeHook; engine: Engine; hidden: boolean
  prefs: MusicPrefs; change: (to: Partial<MusicPrefs>) => void
  /** The cover, and the canvas to put behind the words where there is one. */
  art: ReactNode; colour: string; canvas: ReactNode
  /** Opens the search for this song's words, where the person may change them; `fixed` counts what was saved there. */
  findWords?: () => void; fixed: number
  /** Whether the parts are what is heard, so the song itself is silenced. */
  onSounding: (on: boolean) => void
  /** How loud the singer, the music and both together are; the player holds them, as it offers the Voice choice too. */
  levels: Levels; setLevels: (to: Partial<Levels>) => void
  close: () => void
}

export function Karaoke({ http, itemId, karaoke, engine, hidden, prefs, change, art, colour, canvas, findWords, fixed, onSounding, levels, setLevels: level, close }: Props) {
  const k = karaoke.state
  const me = useMe()
  const tv = useTvMode()
  const touch = useMedia('(hover: none) and (pointer: coarse)')
  const { media, volume, muted, ensureGraph } = engine
  const vocals = levels.voice
  const [fx, setFx] = useState<Fx>(() => { try { return decodeFx(localStorage.getItem(fxKey(me.id))) } catch { return decodeFx('') } })
  const voice = (to: Fx) => { setFx(to); try { localStorage.setItem(fxKey(me.id), encodeFx(to)) } catch { /* for this visit only */ } }
  const [more, setMore] = useState(false)
  const [reading, setReading] = useState(false)
  useBackCloses(more && !hidden, () => setMore(false), 'kara-more')
  const [broken, setBroken] = useState(false)
  const stems = useRef(new Map<string, HTMLAudioElement>())
  // While two ways are compared, the one being tried; nothing is chosen by it.
  const [trying, setTrying] = useState<{ way: 'quick' | 'quick-strong'; from: number } | null>(null)
  // Both are made as the song plays, so what the server made stands aside meanwhile.
  const ready = !trying && k?.state === 'ready' && !!k.stems.length && !broken

  // The sound graph, where this browser has one: the quick version, the voice settings and the key need it.
  const [stage, setStage] = useState<Stage | null>(null)
  const [noGraph, setNoGraph] = useState(false)
  useEffect(() => {
    let live = true, made: Stage | null = null
    void ensureGraph().then((g) => { if (!live) return; if (g) { made = openStage(g); setStage(made) } else setNoGraph(true) })
    return () => { live = false; made?.close() }
  }, [ensureGraph])
  // At normal speed and up to a quarter of an hour the parts are decoded whole and started on one clock, so they are
  // on the same sample as each other. Otherwise (or with no sound graph) each is streamed by an element of its own.
  const whole = ready && !!stage && engine.time.duration <= WHOLE_MAX_S && (media.current?.playbackRate ?? 1) === 1
  const decoded = useDecoded(http, itemId, whole && stage ? stage : null, k, media)
  const parted = whole ? decoded.failed : ready && (!!stage || noGraph)
  // Until the parts can sound, the quick version stands in and the song is still heard.
  const sounding = parted || (whole && !!decoded.gains)
  useEffect(() => { onSounding(sounding); return () => onSounding(false) }, [sounding, onSounding])

  useEffect(() => { stage?.setFx(fx) }, [stage, fx])
  useEffect(() => {
    if (!parted || !stage || !k) return
    for (const part of k.stems) {
      const el = stems.current.get(part.name)
      if (el) stage.stem(el, part.role === 'vocals' || part.role === 'full')
    }
  }, [parted, stage, k?.version]) // eslint-disable-line react-hooks/exhaustive-deps

  const quick = !sounding && !!k && !!stage
  // The server's quick way; when it can't be used, why is said in place of asking for it.
  const noQuick = waysOf(k).find((w) => w.id === 'quick' && !w.available)
  const liveWay = trying?.way ?? (k?.way === 'quick-strong' || (!k?.way && prefs.karWay === 'quick-strong') ? 'quick-strong' : 'quick')
  const compare = () => {
    const m = media.current
    if (trying) { setTrying(null); return }
    if (!m) return
    setTrying({ way: 'quick', from: m.currentTime })
    engine.play()
  }
  // Each way plays the same stretch; after the second the chosen one is back, at the place where it began.
  useEffect(() => {
    const m = media.current
    if (!trying || !m) return
    m.currentTime = trying.from
    const timer = window.setTimeout(() => {
      if (trying.way === 'quick') setTrying({ way: 'quick-strong', from: trying.from })
      else { setTrying(null); m.currentTime = trying.from }
    }, TRY_MS)
    return () => window.clearTimeout(timer)
  }, [trying, media])
  const comparable = ['quick', 'quick-strong'].every((id) => waysOf(k).some((w) => w.id === id && w.available))
  const [narrow, setNarrow] = useState(false)
  const live = useRef<Live | null>(null)
  useEffect(() => {
    if (!quick || !stage) return
    const made = stage.live(setNarrow, liveWay)
    live.current = made
    return () => { live.current = null; made.close(); setNarrow(false) }
  }, [quick, stage, liveWay])
  useEffect(() => { live.current?.set(vocals * levels.track, levels.music * levels.track) }, [quick, liveWay, vocals, levels.music, levels.track])
  // What is still held of the sound before a seek isn't heard after it.
  useEffect(() => {
    const m = media.current
    if (!quick || !m) return
    const drop = () => live.current?.reset()
    m.addEventListener('seeking', drop)
    return () => m.removeEventListener('seeking', drop)
  }, [quick, media])

  const [steps, setSteps] = useState(0)
  const [noKey, setNoKey] = useState(false)
  const key = useCallback((to: number) => {
    const n = Math.max(-KEY_STEPS, Math.min(KEY_STEPS, to))
    setSteps(n)
    void ensureGraph().then(async (g) => { if (!g || !await g.setKey(n)) { setNoKey(true); setSteps(0) } })
  }, [ensureGraph])
  // The key is this song's alone.
  useEffect(() => () => { void engine.graph.current?.setKey(0) }, [engine.graph])

  // The parts take over over a quarter of a second.
  const [fade, setFade] = useState(0)
  useEffect(() => {
    if (!sounding) { setFade(0); return }
    const timer = window.setInterval(() => setFade((f) => Math.min(1, f + 0.2)), 50)
    return () => window.clearInterval(timer)
  }, [sounding])
  useEffect(() => {
    if (!sounding || !k) return
    for (const part of k.stems) {
      const el = stems.current.get(part.name)
      const gain = decoded.gains?.get(part.name)
      const singer = part.role === 'vocals' || part.role === 'full'
      const to = Math.min(1, volume * fade * levels.track * partLevel(k.mix, part.role, vocals) * (singer ? 1 : levels.music))
      if (el) { el.volume = to; el.muted = muted }
      if (gain) gain.gain.setTargetAtTime(muted ? 0 : to, gain.context.currentTime, 0.03)
    }
  }, [sounding, decoded.gains, k, volume, muted, vocals, fade, levels.music, levels.track])

  useEffect(() => {
    const m = media.current
    if (!parted || !m) return
    // The song is the clock: a part a little out is played a little faster or slower, one far out is moved.
    const follow = () => {
      for (const el of stems.current.values()) {
        if (m.paused || m.ended) { if (!el.paused) el.pause() } else if (el.paused) void el.play().catch(() => {})
        const out = el.currentTime - m.currentTime
        if (Math.abs(out) > 0.4 || (m.paused && Math.abs(out) > 0.05)) el.currentTime = m.currentTime
        const rate = m.playbackRate * (m.paused || Math.abs(out) <= 0.04 || Math.abs(out) > 0.4 ? 1 : out > 0 ? 0.97 : 1.03)
        if (el.playbackRate !== rate) el.playbackRate = rate
      }
    }
    follow()
    const timer = window.setInterval(follow, 200)
    const events = ['play', 'pause', 'seeked']
    events.forEach((e) => m.addEventListener(e, follow))
    const held = [...stems.current.values()]
    return () => { window.clearInterval(timer); events.forEach((e) => m.removeEventListener(e, follow)); held.forEach((el) => el.pause()) }
  }, [parted, media, k?.version])

  // The words, and this person's timing for them.
  const [lyrics, setLyrics] = useState<Lyrics | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [offset, setOffset] = useState(0)
  const moved = useRef(false)
  useEffect(() => {
    let on = true, timer = 0, times = 0
    const ask = async () => {
      try {
        const got = await getLyrics(http, itemId, { fetch: true })
        if (!on) return
        setLyrics(got)
        if (!moved.current) setOffset(got.offsetMs)
        if (unsettled(got) && ++times < 20) timer = window.setTimeout(ask, 3000)
      } catch (e) { if (on) setFailed(e) }
    }
    setFailed(null)
    void ask()
    return () => { on = false; window.clearTimeout(timer) }
  }, [http, itemId, fixed])
  // The singer is taken out once there are words to sing, and not before: it is work for the server.
  const wordy = !!lyrics && (!!lyrics.lines.length || !!lyrics.plain.trim())
  const asked = useRef(false)
  useEffect(() => {
    if (asked.current || !wordy || noQuick || k?.state !== 'unavailable') return
    asked.current = true
    void karaoke.prepare()
  }, [wordy, noQuick, k?.state]) // eslint-disable-line react-hooks/exhaustive-deps
  const saving = useRef(0)
  const timing = (to: number, keep: number | undefined) => {
    moved.current = true
    setOffset(to)
    window.clearTimeout(saving.current)
    saving.current = window.setTimeout(() => void setLyricsOffset(http, itemId, { offsetMs: keep }).catch(() => {}), 500)
  }

  const lines = lyrics?.synced ? lyrics.lines : []
  const lineStep = (by: 1 | -1) => {
    const m = media.current
    if (!m || !lines.length) return
    const i = lineAt(lines, heardAt(m, live) * 1000 - offset)
    // Back goes to the start of this line first, once it is under way.
    const to = by < 0 && i >= 0 && m.currentTime - placeOf(lines[i], offset) > 2 ? i : i + by
    if (to >= 0 && to < lines.length) m.currentTime = placeOf(lines[to], offset)
  }

  const root = useRef<HTMLElement>(null)
  const idle = useIdle(root, !hidden && !more, tv || touch)
  const keys = useRef<(e: KeyboardEvent) => void>(() => {})
  keys.current = (e) => {
    if (e.ctrlKey || e.metaKey || e.altKey || e.defaultPrevented || (e.target as Element).closest?.('textarea, select, input:not([type=range])')) return
    const c = e.key.toLowerCase()
    if (c === 'v') level({ voice: vocals === 0 ? GUIDE : vocals < 1 ? 1 : 0 })
    else if (c === 'm') setMore((was) => !was)
    else if (c === '-') key(steps - 1)
    else if (c === '+' || c === '=') key(steps + 1)
    else if (c === '[') timing(offset - TIMING_MS, offset - TIMING_MS)
    else if (c === ']') timing(offset + TIMING_MS, offset + TIMING_MS)
    else return
    e.preventDefault()
  }
  useEffect(() => {
    if (hidden) return
    const on = (e: KeyboardEvent) => keys.current(e)
    window.addEventListener('keydown', on, true)
    return () => window.removeEventListener('keydown', on, true)
  }, [hidden])

  const slider = (name: string, at: keyof Levels) => {
    const n = Math.round(levels[at] * 100)
    return (
      <label className="kar-slider">
        <span>{name}</span>
        <input type="range" min={0} max={100} step={5} value={n} aria-valuetext={t('{n}%', { n })}
          style={{ '--done': n + '%' } as CSSProperties} onChange={(e) => level({ [at]: Number(e.target.value) / 100 })} />
        <span className="mu-num">{t('{n}%', { n })}</span>
      </label>
    )
  }
  // One calm line for what is going on: something wrong first, then how the version stands.
  const problem = karaoke.problem ? why(karaoke.problem) : broken ? t('This browser couldn’t play the separated parts.') : noKey ? t('This browser can’t change the key.') : ''
  const preparing = k?.state === 'preparing' || !!k?.improving
  const waiting = !!k && k.state !== 'ready' && k.state !== 'preparing'
  const quickNote = !quick ? '' : narrow ? t('This recording is the same on both sides, so the quick version can’t take the voice out.') : t('Quick version: the voice is turned down, not gone.')
  const note = preparing ? (k!.progress === undefined ? t('Separating…') : t('Separating {percent}%', { percent: k!.progress }))
    : !ready && noGraph ? t('This browser can’t change the sound as it plays, so the voice stays until the karaoke version is made.')
    : waiting && noQuick ? tx(noQuick.reason)
    : waiting && !narrow && k!.message ? tx(k!.message) : quickNote
  const singer = vocals === 0 ? 'off' : vocals === GUIDE ? 'guide' : vocals === 1 ? 'on' : ''
  const song = engine.entry
  const fill = () => {
    if (document.fullscreenElement) void document.exitFullscreen().catch(() => {})
    else void root.current?.parentElement?.requestFullscreen?.().catch(() => {})
  }
  return (
    <>
      {parted && k!.stems.map((part) => (
        <audio key={part.name + ':' + k!.way + ':' + part.version} preload="auto" crossOrigin="use-credentials" src={BASE + playStemPath(itemId, part.name, { way: k!.way || undefined })}
          ref={(el) => { if (el) stems.current.set(part.name, el); else stems.current.delete(part.name) }} onError={() => setBroken(true)} />
      ))}
      {!hidden && (
        <section ref={root} className={'kar' + (idle ? ' mu-idle' : '') + (engine.time.paused ? ' kar-paused' : '')} aria-label={t('Karaoke')}
          style={colour ? { '--cover': colour } as CSSProperties : undefined} data-behind={prefs.karBehind}>
          <div className="kar-behind" aria-hidden="true">
            {prefs.karBehind === 'blur' && song?.picture && <img key={song.picture} src={coverUrl(song.picture, { w: 24 })} alt="" onError={(e) => { e.currentTarget.hidden = true }} />}
            {prefs.karBehind === 'canvas' && canvas}
          </div>
          <header className="kar-head">
            <div className="kar-song">
              <h2><bdi>{song?.title ?? t('Karaoke')}</bdi></h2>
              {song?.subtitle && <p><bdi>{song.subtitle}</bdi></p>}
            </div>
            <div className="kar-top mu-fades">
              {document.fullscreenEnabled && <IconButton label={t('Fill the screen')} hideTip onClick={fill}><IconFull /></IconButton>}
              <IconButton label={t('Leave karaoke')} hideTip onClick={close}><IconClose /></IconButton>
            </div>
          </header>
          <div className="kar-mid">
            {(prefs.karArt || (!!lyrics && !wordy)) && <div className="kar-art">{art}</div>}
            <BigWords lyrics={lyrics} failed={failed} offset={offset} media={media} live={live} reading={reading} findWords={findWords} />
          </div>
          <footer className="kar-foot">
            {problem ? <p className="kar-note kar-problem" role="alert">{problem}</p> : !k ? <Spinner /> : <div className={'kar-note' + (preparing || waiting ? '' : ' mu-fades')}>
              <p role="status">{note}</p>
              {waiting && !noQuick && <Button size="sm" onClick={() => void karaoke.prepare()}>{t('Make the karaoke version')}</Button>}
            </div>}
            <div className="kar-bar mu-fades">
              <div className="kar-voice">
                {(sounding || quick) && <>
                  <span aria-hidden="true">{t('Voice')}</span>
                  <Segmented label={t('Voice')} value={singer} onChange={(v) => level({ voice: v === 'off' ? 0 : v === 'on' ? 1 : GUIDE })}
                    options={[{ value: 'off', label: t('Off') }, { value: 'guide', label: t('Guide') }, { value: 'on', label: t('On') }]} />
                </>}
              </div>
              <div className="kar-keys">
                <IconButton label={t('Previous line')} hideTip disabled={!lines.length} onClick={() => lineStep(-1)}><IconPrev /></IconButton>
                <IconButton label={engine.time.paused ? t('Play') : t('Pause')} hideTip variant="primary" round onClick={engine.toggle}>{engine.time.paused ? <IconPlay /> : <IconPause />}</IconButton>
                <IconButton label={t('Next line')} hideTip disabled={!lines.length} onClick={() => lineStep(1)}><IconNext /></IconButton>
              </div>
              <div className="kar-end"><Button aria-haspopup="dialog" aria-expanded={more} onClick={() => setMore(true)}>{t('More')}</Button></div>
            </div>
          </footer>
          {/* The sheet's keys reach the player through the portal: Back and Escape close the sheet and nothing under it. */}
          {more && <div className="kar-portal" onKeyDown={(e) => { if (e.key === 'Escape' || isBackKey(e)) { e.preventDefault(); e.stopPropagation(); setMore(false) } }}><Sheet title={t('More')} onClose={() => setMore(false)} className="kar-sheet">
            <section>
              <h3>{t('Mix sliders')}</h3>
              {slider(t('Voice'), 'voice')}
              {(!ready || k!.mix !== 'blend') && slider(t('Background music'), 'music')}
              {slider(t('Track'), 'track')}
              <Button size="sm" variant="ghost" onClick={() => level(LEVELS)}>{t('Reset')}</Button>
              {k?.state === 'ready' && k.canImprove && !k.improving && <Button size="sm" onClick={() => void karaoke.prepare()}>{t('Make a better version')}</Button>}
            </section>
            {!!k && waysOf(k).length > 1 && <fieldset className="kar-ways">
              <legend>{t('Ways to remove the voice')}</legend>
              {waysOf(k).map((w) => (
                <label key={w.id}>
                  <input type="radio" name="kar-way" checked={w.id === (k.way || k.ways.find((x) => x.available)?.id)} disabled={!w.available} onChange={() => change({ karWay: w.id })} />
                  <span>{tx(w.name)}{!w.available && <small>{tx(w.reason)}</small>}</span>
                </label>
              ))}
              {(!!trying || quick || sounding) && !!stage && comparable && <div className="kar-row">
                <Button size="sm" onClick={compare}>{trying ? t('Stop comparing') : t('Compare')}</Button>
                <span className="kar-hint" role="status">{trying ? t('Playing: {name}', { name: tx(waysOf(k).find((w) => w.id === trying.way)?.name ?? '') }) : t('20 seconds of each quick way')}</span>
              </div>}
            </fieldset>}
            {!noKey && !noGraph && <section>
              <h3>{t('Key')}</h3>
              <div className="kar-row" role="group" aria-label={t('Key')}>
                <Button size="sm" variant="ghost" aria-label={t('Key down')} disabled={steps <= -KEY_STEPS} onClick={() => key(steps - 1)}>−</Button>
                <span className="mu-num" role="status">{t('Key {n}', { n: steps > 0 ? '+' + steps : steps })}</span>
                <Button size="sm" variant="ghost" aria-label={t('Key up')} disabled={steps >= KEY_STEPS} onClick={() => key(steps + 1)}>+</Button>
              </div>
            </section>}
            {!!lines.length && <section>
              <h3>{t('Words')}</h3>
              <Segmented label={t('Words')} value={reading ? 'read' : 'follow'} onChange={(v) => setReading(v === 'read')}
                options={[{ value: 'follow', label: t('Follow along') }, { value: 'read', label: t('Read') }]} />
              <div className="kar-row" role="group" aria-label={t('Timing')}>
                <Button size="sm" variant="ghost" onClick={() => timing(offset - TIMING_MS, offset - TIMING_MS)}>{t('Sooner')}</Button>
                <Button size="sm" variant="ghost" onClick={() => timing(offset + TIMING_MS, offset + TIMING_MS)}>{t('Later')}</Button>
                {offset !== (lyrics?.startMs ?? 0) && <Button size="sm" variant="ghost" onClick={() => timing(lyrics?.startMs ?? 0, undefined)}>{t('Reset')}</Button>}
              </div>
            </section>}
            {!!stage && <details>
              <summary>{t('Voice settings')}{!isOff(fx) && <span className="kar-dot" aria-hidden="true" />}</summary>
              <VoiceFxPanel fx={fx} set={voice} />
            </details>}
            <section>
              <h3>{t('Look')}</h3>
              <label className="mu-set"><span>{t('Behind the words')}</span>
                <Select value={prefs.karBehind} onChange={(e) => change({ karBehind: e.target.value as MusicPrefs['karBehind'] })}>
                  {BEHIND.map(([id, name]) => <option key={id} value={id}>{t(name)}</option>)}
                </Select></label>
              <div className="mu-set kar-cover-set"><span>{t('Cover beside the words')}</span><Switch label={t('Cover beside the words')} checked={prefs.karArt} onChange={(karArt) => change({ karArt })} /></div>
            </section>
          </Sheet></div>}
        </section>
      )}
    </>
  )
}

/** How long a word may take to fill, however long the gap after it. */
const LONGEST_WORD_MS = 4000
/** Hebrew and Arabic words fill from the right. */
const RTL = /[\u0590-\u08ff\ufb1d-\ufdff\ufe70-\ufefc]/

/** Where in the song what is heard now is: the live way of taking the voice out is a moment late. */
const heardAt = (m: HTMLMediaElement, live: RefObject<Live | null>) => m.currentTime - (live.current?.latency ?? 0) * m.playbackRate

function BigWords({ lyrics, failed, offset, media, live, reading, findWords }: { lyrics: Lyrics | null; failed: unknown; offset: number; media: RefObject<HTMLAudioElement | null>; live: RefObject<Live | null>; reading: boolean; findWords?: () => void }) {
  const [ms, setMs] = useState(0)
  const synced = !!lyrics?.synced && !!lyrics.lines.length
  useEffect(() => {
    if (!synced) return
    const timer = window.setInterval(() => { if (!document.hidden && media.current) setMs(Math.round(heardAt(media.current, live) * 10) * 100) }, 100)
    return () => window.clearInterval(timer)
  }, [synced, media, live])

  if (failed) return <div className="kar-words"><p role="alert">{why(failed)}</p></div>
  if (!lyrics) return <div className="kar-words"><p className="kar-hint" role="status">{t('Looking for the words…')}</p><Spinner /></div>
  if (!synced) return <div className="kar-words">{lyrics.plain ? <><p className="kar-hint">{t('These words have no times. A timed .lrc file beside the song makes them follow along.')}</p><pre className="kar-plain" tabIndex={0} dir="auto">{lyrics.plain}</pre></> : <><p className="kar-hint">{t('No lyrics for this song')}</p>{findWords && <Button onClick={findWords}>{t('Search for lyrics')}</Button>}</>}</div>
  if (reading) return <div className="kar-words"><pre className="kar-plain" tabIndex={0} dir="auto">{lyrics.plain || lyrics.lines.map((l) => l.text).join('\n')}</pre></div>
  const at = ms - offset
  const i = lineAt(lyrics.lines, at)
  const line = lyrics.lines[i]
  const next = lyrics.lines[i + 1]
  const before = line ? (line.endMs ?? line.atMs) : 0
  const count = next && next.atMs - before >= BREAK_MS && next.atMs - at <= COUNT_MS && next.atMs > at ? Math.ceil((next.atMs - at) / 1000) : 0
  // A word takes until the next one starts, the last until the line ends.
  const takes = (n: number) => Math.max(100, Math.min(LONGEST_WORD_MS, (line.words[n + 1]?.atMs ?? line.endMs ?? next?.atMs ?? line.words[n].atMs + 600) - line.words[n].atMs))
  return (
    <div className="kar-words">
      {!!count && <><p className="kar-hint">{t('Get ready…')}</p><p className="kar-count" aria-hidden="true">{count}</p></>}
      <p key={i} className={'kar-line' + (line && RTL.test(line.text) ? ' kar-rtl' : '')} dir="auto">
        {!line ? '♪' : line.words.length
          ? line.words.map((w, n) => <span key={n} className={'kar-word' + (w.atMs <= at ? ' sung' : '')} style={{ '--fill': takes(n) + 'ms' } as CSSProperties}>{w.text}</span>)
          : line.text || '♪'}
      </p>
      <p className="kar-next" dir="auto">{next?.text ?? ''}</p>
    </div>
  )
}
