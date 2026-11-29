// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useCallback, useEffect, useRef, useState } from 'react'
import { api, ApiError } from '../api'
import { useApp } from '../state'
import { decodeLevels, defaultLevel, takeOver, encodeLevels, levelOf, routesFor, levelsKey, chooseVoice, LIVE, making, MIX, nextVoice, pollDelay, separated, statusLine, VOICE_CHOICES, voiceChoice, type Hearing, type KaraokeAnswer, type Levels, type VoiceChoice } from './stemMix'
import { LiveCut, StemSet, SWAP_FADE, type StemPlayer } from './stems'
import { decodeFx, encodeFx, FX_OFF, fxKey, type Fx } from './voiceFx'
import type { PlayerView } from './types'
import { klog } from './klog'
import { t, tx } from '../i18n'

// Karaoke's sound. Opening karaoke takes the voice out at once with the quick version, which is made here as the song
// plays (stems.ts, LiveCut): nothing is waited for, and the song never stops or moves. The server is asked once for the
// song's separated parts; it makes them if it can, and they take over from the quick version, with a short fade, when
// they're ready. Nobody has to set anything up or press anything.

// How long a song has been the one playing before the next one's separated version is asked for.
const AHEAD_MS = 4000
// Which of the player's two decks, for the log (klog.ts).
const deckIds = new WeakMap<object, number>()
let decksSeen = 0
const deckId = (el: object) => { if (!deckIds.has(el)) deckIds.set(el, ++decksSeen); return deckIds.get(el) }

const readLevels = (key: string): Levels => { try { return decodeLevels(localStorage.getItem(key)) } catch { return {} } }
const readFx = (key: string): Fx => { try { return decodeFx(localStorage.getItem(key)) } catch { return { ...FX_OFF } } }

export function useKaraokeStems(p: PlayerView) {
  const { user } = useApp()
  const key = levelsKey(user?.id)
  const id = p.mode === 'music' && !p.cdActive && !p.live ? p.current?.id : undefined
  const [answer, setAnswer] = useState<KaraokeAnswer | null>(null)
  const [levels, setLevels] = useState<Levels>(() => readLevels(key))
  const fxStore = fxKey(user?.id)
  const [fx, setFxState] = useState<Fx>(() => readFx(fxStore))
  // Karaoke starts with the singer taken out, every time, in the quick version and the separated one, whatever the
  // Voice slider was left at: the guide voice, or the slider, put them back.
  const [sing, setSing] = useState(true)
  const [active, setActive] = useState(false)
  const [lost, setLost] = useState('')
  // What's being heard, and whether the quick version found nothing between the song's two sides to take out.
  const [hearing, setHearing] = useState<Hearing>('song')
  const [narrow, setNarrow] = useState(false)
  const set = useRef<StemPlayer | null>(null)
  // What the playing set is made of. The levels are worked out from its parts: a newer answer (the separated
  // version, while it's still being loaded) names other parts, and set on the playing quick version it silenced every
  // one of them until the new set took over (#517).
  type Parts = Pick<KaraokeAnswer, 'mix' | 'stems' | 'quality'>
  const opened = useRef<Parts | null>(null)
  const [playing, setPlaying] = useState<Parts | null>(null)
  const drop = useCallback(() => { set.current?.close(); set.current = null; opened.current = null; setPlaying(null); setActive(false); setHearing('song') }, [])
  // A set takes over: at the levels in use now, the one before it fading out under it.
  const swapIn = useCallback((s: StemPlayer, parts: Parts, what: Hearing) => {
    const was = set.current
    takeOver(s, parts, now.current)
    set.current = s
    opened.current = parts
    was?.close(SWAP_FADE)
    setPlaying(parts)
    setHearing(what)
    setActive(true)
  }, [])

  // Ask once for this song, then as often as the server says while something is being made.
  useEffect(() => {
    setAnswer(null)
    setLost('')
    if (!id) return
    let gone = false
    let timer = 0
    let failures = 0
    const ask = (first: boolean) => {
      // quick=0: the quick version is made here, so the server makes only the separated one.
      (first ? api.post<KaraokeAnswer>(`/media/${id}/karaoke/prepare?quick=0`) : api.get<KaraokeAnswer>(`/media/${id}/karaoke`)).then((a) => {
        if (gone) return
        failures = 0
        setAnswer(a)
        const wait = pollDelay(a, 0)
        if (wait) timer = window.setTimeout(() => ask(false), wait)
      }).catch((e: unknown) => {
        if (gone) return
        if (e instanceof ApiError && e.status >= 400 && e.status < 500 && e.status !== 408 && e.status !== 429) { setAnswer(null); return }
        failures++
        timer = window.setTimeout(() => ask(first), pollDelay(null, failures))
      })
    }
    ask(true)
    return () => { gone = true; window.clearTimeout(timer) }
  }, [id])

  // The song after this one is asked for now, so its separated version is ready (or well on its way) when its turn
  // comes: an evening of karaoke is a queue. A few seconds in, so skipping through songs asks for none of them.
  const nextId = id ? p.queue[p.index + 1]?.id : undefined
  useEffect(() => {
    if (!nextId || nextId === id) return
    const timer = window.setTimeout(() => { api.post(`/media/${nextId}/karaoke/prepare?quick=0`).catch(() => { /* it's asked for again when it plays */ }) }, AHEAD_MS)
    return () => window.clearTimeout(timer)
  }, [nextId, id])

  // Load the separated parts whenever there's a new set of them, and take over from the quick version.
  const version = answer && separated(answer) ? answer.version : ''
  const normalSpeed = p.rate === 1
  // The song's own player, which the parts follow. The player has two and moves between them (gapless, crossfade):
  // parts left following the one that has finished would go quiet with it, so they follow whichever is playing.
  const deck = p.media()
  // What a set of parts is told the moment it takes over (below): the effects further down tell it only when something
  // changes, and a set that replaces another (the quick version making way for the separated one) changes nothing they
  // watch, so it was left silent and with no voice settings at all (#517).
  const now = useRef({ levels, sing, fx, volume: p.sound.muted ? 0 : p.sound.volume })
  now.current = { levels, sing, fx, volume: p.sound.muted ? 0 : p.sound.volume }
  // The quick version, the moment there's a song: it needs nothing from the server. It stays through the queue (the
  // next song is on the player's other deck, which it follows) and takes over again from a separated set whose song
  // has ended.
  useEffect(() => {
    const el = deck
    klog('quick effect: song', id, 'deck', el ? deckId(el) : '-')
    setNarrow(false)
    if (!id || !el) { drop(); return }
    const cur = set.current
    if (cur instanceof LiveCut) { cur.follow(el); return }
    setLost('')
    let gone = false
    LiveCut.open(el, (n) => { if (!gone) setNarrow(n) }).then((s) => {
      if (gone) { s.close(); return }
      swapIn(s, LIVE, 'quick')
    }).catch((e: unknown) => {
      if (gone) return
      drop()
      setLost(e instanceof Error && e.name === 'Error' ? e.message : t('The voice can’t be taken out in this browser, so this is the normal track.'))
    })
    return () => { gone = true }
  }, [id, deck]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    const el = deck
    klog('parts effect: version', version || '-', 'song', id, 'normal speed', normalSpeed, 'deck', el ? deckId(el) : '-')
    if (!version || !answer || !separated(answer) || !el) return
    const stop = new AbortController()
    // The quick version carries on until the separated parts are ready, and if they can't be played.
    StemSet.open(el, answer.stems, stop.signal).then((s) => {
      if (stop.signal.aborted) { s.close(); return }
      swapIn(s, answer, 'separated')
    }).catch((e: unknown) => {
      if (stop.signal.aborted) return
      klog('separated parts not played:', e instanceof Error ? e.message : String(e))
      setAnswer((a) => (a && a.version === version ? { ...a, state: 'unavailable', stems: [], pollSec: 0, reason: 'not-played', message: t('The separated version couldn’t be played here.') } : a))
    })
    return () => stop.abort()
  }, [version, id, normalSpeed, deck]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => () => { set.current?.close(); set.current = null }, [])

  useEffect(() => {
    const a = opened.current
    if (active && a) set.current?.setRoutes(routesFor(a, levels, sing), p.sound.muted ? 0 : p.sound.volume)
  }, [active, hearing, levels, sing, p.sound.volume, p.sound.muted])
  useEffect(() => { if (active) set.current?.setFx(fx) }, [active, fx])
  // The same function every time, so Voice settings doesn't draw itself again as the words move along.
  const setFx = useCallback((next: Fx) => {
    setFxState(next)
    try { localStorage.setItem(fxStore, encodeFx(next)) } catch { /* a private window */ }
  }, [fxStore])

  const setLevel = (stem: string, v: number) => {
    if (stem === 'vocals') setSing(false)
    setLevels((old) => {
      const next = { ...old, [stem]: Math.min(1, Math.max(0, v)) }
      try { localStorage.setItem(key, encodeLevels(next)) } catch { /* a private window */ }
      return next
    })
  }
  // Back to how karaoke starts: the voice out, the music and the track full.
  const reset = () => {
    setSing(true)
    setLevels({})
    try { localStorage.removeItem(key) } catch { /* a private window */ }
  }
  // Until the quick version plays (a moment), the Mix holds its place.
  const waiting = !!id && !active && !lost
  // No separator on the server, but one could be installed: the quick version says a cleaner one is an optional install.
  const installable = answer?.separator === 'installable'
  const admin = !!user?.isAdmin
  const toSettings = () => p.goTowards('/settings/metadata#lyrics')
  // The singer: Off, Guide or On, one press from the first screen (V goes round them).
  const voice = voiceChoice(playing, levels, sing)
  const setVoice = (c: VoiceChoice) => {
    const to = chooseVoice(c)
    if (to.sing) setSing(true); else setLevel('vocals', to.level ?? 1)
  }
  const cycleVoice = () => setVoice(nextVoice(voice))
  return { answer, playing, hearing, narrow, making: making(answer), active, waiting, levels, sing, setSing, setLevel, reset, fx, setFx, installable, admin, toSettings, voice, setVoice, cycleVoice, note: statusLine(answer, lost, t, hearing, narrow) }
}

export type KaraokeStemsState = ReturnType<typeof useKaraokeStems>

function Level({ label, value, onChange, disabled }: { label: string; value: number; onChange: (v: number) => void; disabled?: boolean }) {
  const pct = Math.round(value * 100)
  return (
    <label className="kar-level">
      <span>{label}</span>
      <input type="range" min={0} max={100} step={5} value={pct} disabled={disabled} onChange={(e) => onChange(Number(e.target.value) / 100)} aria-valuetext={`${pct}%`} />
      <output className="np-pill">{disabled ? '' : `${pct}%`}</output>
    </label>
  )
}

// The Mix: Voice, Background Music and Track, each with its level as a pill, less any the person has hidden, and
// the shortcuts under them (Voice off and Guide voice go with Voice). Only drawn while the parts are what's playing; until then, the same Mix, still, saying how far along the karaoke version is, so
// nothing on the bar changes shape when it arrives.
const noop = () => {}

// Voice: Off, Guide or On. The same control on karaoke's bar and at the top of the Mix, so the singer is one thing with
// one name, and where they stand shows at a glance. Each choice is a button of its own that OK or a press chooses:
// with the arrows choosing as they moved (as a group of radio buttons does), a remote on its way along the bar to
// Mix changed the voice as it passed.
export function VoiceChoiceControl({ k }: { k: KaraokeStemsState }) {
  return (
    <div className={'kar-voice' + (k.active ? '' : ' waiting')} title={t('The singer’s voice: taken out, kept quietly as a guide, or left in (V)')}>
      <span className="kar-voice-l" aria-hidden="true">{t('Voice')}</span>
      <div className="seg" role="radiogroup" aria-label={t('Voice')}>
        {VOICE_CHOICES.map((c) => (
          <button key={c.value} type="button" role="radio" aria-checked={k.voice === c.value} className={k.voice === c.value ? 'active' : ''} disabled={!k.active} onClick={() => k.setVoice(c.value)}>{tx(c.label)}</button>
        ))}
      </div>
    </div>
  )
}

// Which version is playing, and the separated one on its way: a word and, while it's being made, how far along.
export function VersionBadge({ k }: { k: KaraokeStemsState }) {
  if (k.hearing === 'song') return null
  const sep = k.hearing === 'separated'
  const pct = k.making.percent
  return (
    <span className={'kar-version' + (sep ? ' sep' : '')} role="status">
      <b>{sep ? t('Separated') : t('Quick version')}</b>
      {!sep && k.making.on && <span className="kar-version-making">{pct >= 0 ? t('Separating {percent}%', { percent: pct }) : t('Separating…')}
        <progress max={100} value={pct >= 0 ? pct : undefined} aria-label={t('Making the separated version')} /></span>}
    </span>
  )
}

export function KaraokeStemsControl({ k, hide = [] }: { k: KaraokeStemsState; hide?: readonly string[] }) {
  const a = k.playing
  const rows = MIX.filter((r) => !hide.includes(r.id))
  const voice = rows.some((r) => r.id === 'vocals')
  if (!k.active || !a) {
    // Nothing is playing the parts: for a moment as karaoke opens, or because they can't be played here (the note says why).
    return (
      <div className="kar-stems kar-mix kar-mix-wait" role="group" aria-label={t('Mix')} aria-busy={k.waiting || undefined}>
        {voice && <VoiceChoiceControl k={k} />}
        {rows.length > 0 && <div className="kar-mix-rows">
          {rows.map((r) => <Level key={r.id} label={tx(r.label)} value={1} onChange={noop} disabled />)}
        </div>}
        <p className="kar-mix-note" role="status">{k.note || t('Taking the voice out…')}</p>
      </div>
    )
  }
  const a2 = k.answer
  const pristine = k.sing && MIX.every((r) => levelOf(a, k.levels, r.id) === defaultLevel(a, r.id))
  return (
    <div className="kar-stems kar-mix" role="group" aria-label={t('Mix')}>
      {voice && <VoiceChoiceControl k={k} />}
      {rows.length > 0 && <div className="kar-mix-rows">
        {rows.map((r) => <Level key={r.id} label={tx(r.label)} value={r.id === 'vocals' && k.sing ? 0 : levelOf(a, k.levels, r.id)} onChange={(n) => k.setLevel(r.id, n)} />)}
      </div>}
      <div className="kar-mix-pills">
        <button type="button" className="kar-chip" onClick={k.reset} disabled={pristine}>{t('Reset')}</button>
      </div>
      <p className="kar-mix-note" role="status">
        {k.note}
        {k.installable && k.hearing === 'quick' && !k.making.on && (k.admin
          ? <> {t('A separated version, with the voice taken out cleanly, is an optional install:')} <button type="button" className="np-link" onClick={k.toSettings}>{t('Demucs in Settings')}</button>.</>
          : <> {t('A separated version, with the voice taken out cleanly, is an optional install an administrator can add.')}</>)}
        {a2?.separator === 'unsupported' && k.hearing === 'quick' && a2.separatorNote && <> {tx(a2.separatorNote)}</>}
      </p>
    </div>
  )
}
