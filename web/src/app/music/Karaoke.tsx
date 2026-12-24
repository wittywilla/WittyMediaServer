// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Karaoke for one song, over the whole player. The singer comes out two ways: the server's separated parts, played in
// time with the song (which is silent meanwhile), or, until there are any, a quick version made from the song as it
// plays. The words are large; the key, the timing and the voice can be set.
import { useCallback, useEffect, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from 'react'
import { t, tx } from '../../i18n'
import { IconClose, IconNext, IconPause, IconPlay, IconPrev } from '../../icons'
import { useTvMode } from '../../tvmode/mode'
import { Button, IconButton } from '../../ui/Button'
import { getKaraoke, getLyrics, playStemPath, prepareKaraoke, setLyricsOffset, type KaraokeState, type Lyrics } from '../api/client.generated'
import { BASE, type Http } from '../api/http'
import { lineAt, placeOf, unsettled } from '../player/lyrics'
import { useMe } from '../session'
import { Spinner } from '../ui/parts'
import { why } from '../words'
import { useIdle } from './idle'
import { BEHIND, KAR_PARTS, type MusicPrefs } from './look'
import { karaokeOffered, partLevel } from './model'
import { keepLevels, LEVELS, levelsKept, type Levels } from './prefs'
import { openStage, type Live, type Stage } from './stage'
import type { Engine } from './useEngine'
import { waysOf } from './ways'
import { VoiceFxPanel } from './VoiceFxPanel'
import { decodeFx, encodeFx, fxKey, isOff, type Fx } from './voiceFx'

const WHOLE_MAX_S = 15 * 60
/** How far the parts may be from the song before they are started again. */
const ADRIFT_S = 0.04

/**
 * The parts decoded whole, played by the audio engine in time with the song, and started again when it pauses, moves or
 * they have wandered. `gains` is null until every part is decoded; `failed` says to stream them instead.
 */
function useDecoded(http: Http, itemId: string, stage: Stage | null, k: KaraokeState | null, media: RefObject<HTMLAudioElement | null>) {
  const [got, setGot] = useState<{ key: string; gains: Map<string, GainNode> | null } | null>(null)
  const key = stage && k ? itemId + ':' + k.version : ''
  useEffect(() => {
    if (!key || !stage || !k) return
    const abort = new AbortController()
    let stop = () => {}
    void (async () => {
      const parts = await Promise.all(k.stems.map(async (part) => {
        const gain = stage.part(part.role === 'vocals' || part.role === 'full')
        const bytes = await (await http.raw('GET', playStemPath(itemId, part.name), undefined, { signal: abort.signal })).arrayBuffer()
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

/** What the server has for a song, asked again while it is being made. Null until it says, and where it can't. */
export function useKaraoke(http: Http, itemId: string | null) {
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
        const now = await getKaraoke(http, itemId)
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
  }, [http, itemId, asks])
  const prepare = async () => {
    if (!itemId) return
    setProblem(null)
    try { setGot({ item: itemId, state: await prepareKaraoke(http, itemId, { quick: true }) }); setAsks((n) => n + 1) } catch (e) { setProblem(e) }
  }
  return { state: karaokeOffered(state) ? state : null, problem, prepare }
}

export type KaraokeHook = ReturnType<typeof useKaraoke>

const GUIDE = 0.35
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
  /** Whether the parts are what is heard, so the song itself is silenced. */
  onSounding: (on: boolean) => void
  close: () => void
}

export function Karaoke({ http, itemId, karaoke, engine, hidden, prefs, change, art, colour, canvas, onSounding, close }: Props) {
  const k = karaoke.state
  const me = useMe()
  const tv = useTvMode()
  const { media, volume, muted, ensureGraph } = engine
  const [levels, setLevels] = useState(() => levelsKept(me.id))
  const vocals = levels.voice
  const level = (to: Partial<Levels>) => setLevels((was) => { const now = { ...was, ...to }; keepLevels(me.id, now); return now })
  const [fx, setFx] = useState<Fx>(() => { try { return decodeFx(localStorage.getItem(fxKey(me.id))) } catch { return decodeFx('') } })
  const voice = (to: Fx) => { setFx(to); try { localStorage.setItem(fxKey(me.id), encodeFx(to)) } catch { /* for this visit only */ } }
  const [panel, setPanel] = useState<'none' | 'mix' | 'voice' | 'shown'>('none')
  const open = (p: typeof panel) => setPanel((was) => (was === p ? 'none' : p))
  const shows = (part: MusicPrefs['karHide'][number]) => !prefs.karHide.includes(part)
  const [broken, setBroken] = useState(false)
  const stems = useRef(new Map<string, HTMLAudioElement>())
  const ready = k?.state === 'ready' && !!k.stems.length && !broken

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
  const [narrow, setNarrow] = useState(false)
  const live = useRef<Live | null>(null)
  useEffect(() => {
    if (!quick || !stage) return
    const made = stage.live(setNarrow)
    live.current = made
    return () => { live.current = null; made.close(); setNarrow(false) }
  }, [quick, stage])
  useEffect(() => { live.current?.set(vocals * levels.track, levels.music * levels.track) }, [quick, vocals, levels.music, levels.track])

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
    void ask()
    return () => { on = false; window.clearTimeout(timer) }
  }, [http, itemId])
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
    const i = lineAt(lines, m.currentTime * 1000 - offset)
    // Back goes to the start of this line first, once it is under way.
    const to = by < 0 && i >= 0 && m.currentTime - placeOf(lines[i], offset) > 2 ? i : i + by
    if (to >= 0 && to < lines.length) m.currentTime = placeOf(lines[to], offset)
  }

  const root = useRef<HTMLElement>(null)
  const idle = useIdle(root, !hidden, tv)
  const keys = useRef<(e: KeyboardEvent) => void>(() => {})
  keys.current = (e) => {
    if (e.ctrlKey || e.metaKey || e.altKey || e.defaultPrevented || (e.target as Element).closest?.('textarea, select, input:not([type=range])')) return
    const c = e.key.toLowerCase()
    if (c === 'v') level({ voice: vocals === 0 ? GUIDE : vocals < 1 ? 1 : 0 })
    else if (c === 'm') open('mix')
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
      <label className="mu-vocals">
        <span>{name}</span>
        <input type="range" min={0} max={100} step={5} value={n} aria-valuetext={t('{n}%', { n })}
          style={{ '--done': n + '%' } as CSSProperties} onChange={(e) => level({ [at]: Number(e.target.value) / 100 })} />
        <span className="mu-num">{t('{n}%', { n })}</span>
      </label>
    )
  }
  const badge = ready ? (k!.quality === 'approximate' ? t('Quick version') : t('Separated'))
    : k?.state === 'preparing' || k?.improving ? (k.progress === undefined ? t('Separating…') : t('Separating {percent}%', { percent: k.progress }))
    : quick ? t('Quick version') : ''
  return (
    <>
      {parted && k!.stems.map((part) => (
        <audio key={part.name + ':' + part.version} preload="auto" crossOrigin="use-credentials" src={BASE + playStemPath(itemId, part.name)}
          ref={(el) => { if (el) stems.current.set(part.name, el); else stems.current.delete(part.name) }} onError={() => setBroken(true)} />
      ))}
      {!hidden && (
        <section ref={root} className={'mu-kara' + (idle ? ' mu-idle' : '')} aria-label={t('Karaoke')}
          style={prefs.karBehind === 'colour' && colour ? { '--cover': colour } as CSSProperties : undefined} data-behind={prefs.karBehind}>
          {prefs.karBehind === 'canvas' && canvas}
          <header className="mu-panel-head mu-fades">
            <h2>{t('Karaoke')}</h2>
            {badge && <span className="mu-chip" role="status">{badge}</span>}
            <IconButton label={t('Leave karaoke')} hideTip onClick={close}><IconClose /></IconButton>
          </header>
          <div className="mu-kara-mid">
            {prefs.karArt && <div className="mu-kara-art">{art}</div>}
            <BigWords lyrics={lyrics} failed={failed} offset={offset} media={media} />
          </div>
          <div className="mu-kara-controls mu-fades">
            {!!karaoke.problem && <p className="error" role="alert">{why(karaoke.problem)}</p>}
            {broken && <p className="error" role="alert">{t('This browser couldn’t play the separated parts.')}</p>}
            {noKey && <p className="error" role="alert">{t('This browser can’t change the key.')}</p>}
            {!k && <Spinner />}
            {k && k.state !== 'ready' && k.state !== 'preparing' && <div className="mu-row">
              {noQuick ? <p role="status">{tx(noQuick.reason)}</p> : <>
                {k.message && <p role="status">{tx(k.message)}</p>}
                <Button variant="primary" onClick={() => void karaoke.prepare()}>{t('Make the karaoke version')}</Button>
              </>}
            </div>}
            {quick && <p className="mu-none" role="status">{narrow ? t('This recording is the same on both sides, so the quick version can’t take the voice out.') : t('Quick version: the voice is turned down, not gone.')}</p>}
            {!ready && noGraph && <p className="mu-none">{t('This browser can’t change the sound as it plays, so the voice stays until the karaoke version is made.')}</p>}
            {k?.state === 'ready' && k.canImprove && !k.improving && <Button size="sm" onClick={() => void karaoke.prepare()}>{t('Make a better version')}</Button>}
            <div className="mu-row">
              <IconButton label={t('Previous line')} hideTip disabled={!lines.length} onClick={() => lineStep(-1)}><IconPrev /></IconButton>
              <IconButton label={engine.time.paused ? t('Play') : t('Pause')} hideTip variant="primary" round onClick={engine.toggle}>{engine.time.paused ? <IconPlay /> : <IconPause />}</IconButton>
              <IconButton label={t('Next line')} hideTip disabled={!lines.length} onClick={() => lineStep(1)}><IconNext /></IconButton>
              {shows('voice') && (sounding || quick) && <div className="mu-row" role="group" aria-label={t('Singer')}>
                <Button size="sm" aria-pressed={vocals === 0} onClick={() => level({ voice: 0 })}>{t('Off')}</Button>
                <Button size="sm" aria-pressed={vocals === GUIDE} onClick={() => level({ voice: GUIDE })}>{t('Guide')}</Button>
                <Button size="sm" aria-pressed={vocals === 1} onClick={() => level({ voice: 1 })}>{t('On')}</Button>
              </div>}
              {shows('key') && !noKey && !noGraph && <div className="mu-row" role="group" aria-label={t('Key')}>
                <Button size="sm" aria-label={t('Key down')} disabled={steps <= -KEY_STEPS} onClick={() => key(steps - 1)}>−</Button>
                <span className="mu-num">{t('Key {n}', { n: steps > 0 ? '+' + steps : steps })}</span>
                <Button size="sm" aria-label={t('Key up')} disabled={steps >= KEY_STEPS} onClick={() => key(steps + 1)}>+</Button>
              </div>}
              {shows('timing') && !!lines.length && <div className="mu-row" role="group" aria-label={t('Timing')}>
                <Button size="sm" onClick={() => timing(offset - TIMING_MS, offset - TIMING_MS)}>{t('Sooner')}</Button>
                <Button size="sm" onClick={() => timing(offset + TIMING_MS, offset + TIMING_MS)}>{t('Later')}</Button>
                {offset !== (lyrics?.startMs ?? 0) && <Button size="sm" variant="ghost" onClick={() => timing(lyrics?.startMs ?? 0, undefined)}>{t('Reset')}</Button>}
              </div>}
              {shows('mix') && <Button size="sm" aria-expanded={panel === 'mix'} onClick={() => open('mix')}>{t('Mix')}</Button>}
              {shows('voiceSettings') && !!stage && <Button size="sm" aria-expanded={panel === 'voice'} aria-pressed={!isOff(fx)} onClick={() => open('voice')}>{t('Voice settings')}</Button>}
              <Button size="sm" variant="ghost" aria-expanded={panel === 'shown'} onClick={() => open('shown')}>{t('Controls shown')}</Button>
            </div>
            {panel === 'mix' && <div className="mu-sheet">
              {slider(t('Voice'), 'voice')}
              {(!ready || k!.mix !== 'blend') && slider(t('Background music'), 'music')}
              {slider(t('Track'), 'track')}
              <Button size="sm" variant="ghost" onClick={() => level(LEVELS)}>{t('Reset')}</Button>
            </div>}
            {panel === 'voice' && <div className="mu-sheet"><VoiceFxPanel fx={fx} set={voice} /></div>}
            {panel === 'shown' && <div className="mu-sheet">
              {KAR_PARTS.map(([id, name]) => <label key={id} className="mu-set"><span>{t(name)}</span>
                <input type="checkbox" checked={shows(id)} onChange={(e) => change({ karHide: e.target.checked ? prefs.karHide.filter((x) => x !== id) : [...prefs.karHide, id] })} /></label>)}
              <label className="mu-set"><span>{t('Behind the words')}</span>
                <select className="input" value={prefs.karBehind} onChange={(e) => change({ karBehind: e.target.value as MusicPrefs['karBehind'] })}>
                  {BEHIND.map(([id, name]) => <option key={id} value={id}>{t(name)}</option>)}
                </select></label>
              <label className="mu-set"><span>{t('Cover beside the words')}</span><input type="checkbox" checked={prefs.karArt} onChange={(e) => change({ karArt: e.target.checked })} /></label>
            </div>}
          </div>
        </section>
      )}
    </>
  )
}

function BigWords({ lyrics, failed, offset, media }: { lyrics: Lyrics | null; failed: unknown; offset: number; media: RefObject<HTMLAudioElement | null> }) {
  const [ms, setMs] = useState(0)
  const [reading, setReading] = useState(false)
  const synced = !!lyrics?.synced && !!lyrics.lines.length
  useEffect(() => {
    if (!synced) return
    const timer = window.setInterval(() => { if (!document.hidden && media.current) setMs(Math.round(media.current.currentTime * 10) * 100) }, 100)
    return () => window.clearInterval(timer)
  }, [synced, media])

  if (failed) return <p role="alert">{why(failed)}</p>
  if (!lyrics) return <div className="mu-big"><p className="mu-none" role="status">{t('Looking for the words…')}</p><Spinner /></div>
  if (!synced) return <div className="mu-big">{lyrics.plain ? <><p className="mu-none">{t('These words have no times. A timed .lrc file beside the song makes them follow along.')}</p><pre className="mu-big-plain" tabIndex={0} dir="auto">{lyrics.plain}</pre></> : <p className="mu-none">{t('No lyrics for this song')}</p>}</div>
  const at = ms - offset
  const i = lineAt(lyrics.lines, at)
  const line = lyrics.lines[i]
  const next = lyrics.lines[i + 1]
  const before = line ? (line.endMs ?? line.atMs) : 0
  const count = next && next.atMs - before >= BREAK_MS && next.atMs - at <= COUNT_MS && next.atMs > at ? Math.ceil((next.atMs - at) / 1000) : 0
  const mode = (
    <div className="mu-row mu-fades" role="group" aria-label={t('Words')}>
      <Button size="sm" aria-pressed={!reading} onClick={() => setReading(false)}>{t('Follow along')}</Button>
      <Button size="sm" aria-pressed={reading} onClick={() => setReading(true)}>{t('Read')}</Button>
    </div>
  )
  if (reading) return <div className="mu-big">{mode}<pre className="mu-big-plain" tabIndex={0} dir="auto">{lyrics.plain || lyrics.lines.map((l) => l.text).join('\n')}</pre></div>
  return (
    <div className="mu-big">
      {mode}
      {!!count && <><p className="mu-none">{t('Get ready…')}</p><p className="mu-big-count" aria-hidden="true">{count}</p></>}
      <p className="mu-big-line" dir="auto">
        {!line ? '♪' : line.words.length ? line.words.map((w, n) => <span key={n} className={w.atMs <= at ? 'sung' : undefined}>{w.text}</span>) : <span className="sung">{line.text || '♪'}</span>}
      </p>
      <p className="mu-big-next" dir="auto">{next?.text ?? ''}</p>
    </div>
  )
}
