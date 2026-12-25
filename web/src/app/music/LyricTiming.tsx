// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// "Time the lyrics" (administrators): paste the words, tap along as the song plays, check and adjust the times, and
// save them into the song's .wittyaudio. It plays the song itself, so it works from a song's menu and from the player.
import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent, type RefObject } from 'react'
import { num, t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Segmented } from '../../ui/Choice'
import { Field, Input, Textarea } from '../../ui/Field'
import { ask } from '../../ui/Overlay'
import { Frame } from '../edit/Frame'
import { toast } from '../../ui/Toast'
import '../edit/edit.css'
import { DraftOffer } from '../edit/DraftOffer'
import { keptWords } from '../edit/keptWords.ts'
import { useDraft } from '../edit/useDraft'
import { forgetLyrics, getLyrics, getWittyinfo, putWittyinfo, setLyricsOffset, startPlayback, stopPlayback, useWittyinfoAnyway as forceWittyinfo } from '../api/client.generated'
import type { Http } from '../api/http'
import { thisDevice } from '../player/device'
import { isHls } from '../player/media'
import { Spinner } from '../ui/parts'
import { why } from '../words'
import { allTimed, asText, fromText, lineNow, manifestWith, moveTo, newLine, NUDGE, nudge, parseTime, retext, shiftAll, showTime, starting, tapped, wordsOf, type Line, type Word } from './lyricEdit'
import './lyricTiming.css'

type Step = 'words' | 'tap' | 'check'
/** How long before a line the song is picked up again. */
const LEAD_S = 3

const picture = (lines: readonly Line[]) => JSON.stringify(lines.map((l) => [l.text, l.start, l.end, l.words]))

export function LyricTiming({ http, songId, title, close, saved }: { http: Http; songId: string; title: string; close: () => void; saved?: () => void }) {
  const [lines, setLines] = useState<Line[] | null>(null)
  const [step, setStep] = useState<Step>('words')
  const [draft, setDraft] = useState('')
  const [busy, setBusy] = useState(false)
  const [failed, setFailed] = useState<unknown>(null)
  const [unplayable, setUnplayable] = useState<unknown>(null)
  const [notice, setNotice] = useState('')
  const manifest = useRef<Record<string, unknown> | undefined>(undefined)
  const base = useRef('[]')
  const audio = useRef<HTMLAudioElement>(null)

  const hush = useCallback(() => document.querySelectorAll<HTMLMediaElement>('audio, video').forEach((m) => { if (m !== audio.current) m.pause() }), [])
  useEffect(() => { hush() }, [hush])

  const load = useCallback(() => {
    setFailed(null)
    Promise.all([getLyrics(http, songId), getWittyinfo(http, 'item', songId)]).then(([heard, file]) => {
      manifest.current = file.info
      const got = starting(heard, file.info)
      base.current = picture(got)
      setLines(got)
      setDraft(asText(got))
      setStep(!got.length ? 'words' : allTimed(got) ? 'check' : 'tap')
    }, setFailed)
  }, [http, songId])
  useEffect(load, [load])

  // The song, sent in whatever way this browser can play it.
  useEffect(() => {
    let on = true, playback = '', drop = () => {}
    startPlayback(http, songId, { device: thisDevice(), positionMs: 0 }).then(async (p) => {
      const el = audio.current
      if (!on || !el) { if (p.id) void stopPlayback(http, p.id).catch(() => {}); return }
      playback = p.id
      if (isHls(p) && !el.canPlayType('application/vnd.apple.mpegurl')) {
        const { default: Hls } = await import('hls.js')
        if (!on) return
        const h = new Hls()
        h.loadSource(p.url)
        h.attachMedia(el)
        drop = () => h.destroy()
      } else {
        el.src = p.url
        drop = () => { el.removeAttribute('src'); el.load() }
      }
    }).catch((e) => { if (on) setUnplayable(e) })
    return () => { on = false; drop(); if (playback) void stopPlayback(http, playback).catch(() => {}) }
  }, [http, songId])

  const now = () => (audio.current?.currentTime ?? 0) * 1000
  const playFrom = (ms: number) => {
    const m = audio.current
    if (!m) return
    m.currentTime = Math.max(0, ms / 1000)
    void m.play().catch(() => {})
  }

  const dirty = !!lines && (picture(lines) !== base.current || (step === 'words' && draft !== asText(lines)))
  // Kept on this device as it is made: closing, Back or a dropped connection loses nothing.
  const work = useMemo(() => (lines ? { lines, draft, step } : null), [lines, draft, step])
  const keeper = useDraft(`lyrics.${songId}`, work, dirty)
  const goOn = () => {
    if (!keeper.found) return
    const was = keeper.found.value
    setLines(was.lines); setDraft(was.draft); setStep(was.step)
    keeper.resume()
  }
  const tryClose = async () => {
    if (dirty && !keeper.kept && !await ask({ title: t('Close without saving?'), body: t('This device can’t keep your work, so it is lost.'), confirm: t('Close without saving'), cancel: t('Keep editing'), danger: true })) return
    if (dirty && keeper.kept && !keeper.found) toast(t('Not saved yet. Your work is kept on this device.'))
    close()
  }

  const change = (next: Line[]) => { setLines(next); setNotice('') }
  /** The words as typed, taken into the lines. */
  const takeWords = () => {
    if (!lines || draft === asText(lines)) return lines ?? []
    const next = fromText(draft, lines)
    change(next)
    setDraft(asText(next))
    return next
  }
  const go = (to: Step) => {
    const have = step === 'words' ? takeWords() : lines ?? []
    if (to !== 'words' && !have.length) return
    setDraft(asText(have))
    audio.current?.pause()
    setStep(to)
  }

  const save = async () => {
    const all = step === 'words' ? takeWords() : lines ?? []
    if (!all.some((l) => l.text.trim())) { setFailed(new Error('empty')); return }
    setBusy(true); setFailed(null); setNotice('')
    try {
      const put = await putWittyinfo(http, 'item', songId, { info: manifestWith(manifest.current, all) })
      manifest.current = put.info
      // Timed against this very song, so a file first made for another copy of it is used all the same.
      if (put.match && !put.match.usable) await forceWittyinfo(http, 'item', songId, { use: true })
      // Whatever was corrected or moved on the server was for the old words: the file's are the ones now.
      await forgetLyrics(http, songId)
      await setLyricsOffset(http, songId, { shared: true })
      await setLyricsOffset(http, songId, {})
      base.current = picture(all)
      const kept = keptWords(put.keptBecause, 'song') ?? t('Saved. The server keeps it: it was not written beside the song.')
      setNotice(put.origin === 'file' && put.path ? t('Saved beside the song: {path}', { path: put.path }) : kept)
      saved?.()
    } catch (e) { setFailed(e) }
    setBusy(false)
  }

  const steps: [Step, string][] = [['words', t('1. Words')], ['tap', t('2. Tap along')], ['check', t('3. Check')]]

  return (
    <Frame title={t('Time the lyrics')} description={<bdi>{title}</bdi>} onClose={() => void tryClose()} size="wide" className="lt">
      {!keeper.found && <Segmented<Step> className="lt-steps" label={t('Steps')} value={step} onChange={go}
        options={steps.map(([id, label]) => ({ value: id, label, disabled: !lines || (id !== 'words' && !lines.length && !draft.trim()) }))} />}
      <audio ref={audio} className="lt-audio" controls preload="auto" hidden={step === 'words' || !!keeper.found} onPlay={hush} aria-label={t('The song')} />
      {!!unplayable && step !== 'words' && <p className="error" role="alert">{why(unplayable)}</p>}
      {!lines ? (failed ? <div><p className="error" role="alert">{why(failed)}</p><Button onClick={load}>{t('Try again')}</Button></div> : <Spinner />) : keeper.found ? <DraftOffer at={keeper.found.at} goOn={goOn} startOver={keeper.discard} /> : <>
        {step === 'words' && <>
          <Field label={lines.length ? t('Words') : t('Paste words')} hint={t('One line of the song on each line.')}>
            <Textarea rows={12} dir="auto" value={draft} onChange={(e) => { setDraft(e.target.value); setNotice('') }} />
          </Field>
          <Button variant="primary" disabled={!draft.trim()} onClick={() => go(allTimed(fromText(draft, lines)) ? 'check' : 'tap')}>{t('Next')}</Button>
        </>}
        {step === 'tap' && <Tap lines={lines} change={change} audio={audio} done={() => go('check')} />}
        {step === 'check' && <Check lines={lines} change={change} audio={audio} now={now} playFrom={playFrom} />}
        {!!failed && <p className="error" role="alert">{failed instanceof Error && failed.message === 'empty' ? t('There are no words to save.') : why(failed)}</p>}
        {!allTimed(lines) && step !== 'words' && <p className="lt-note">{t('Until every line has a time, the words show without following the song.')}</p>}
        <p className="lt-saved" role="status">{notice}</p>
        <div className="actions">
          <Button variant="ghost" onClick={() => void tryClose()}>{t('Close')}</Button>
          <Button variant="primary" busy={busy} disabled={!dirty && !!notice} onClick={() => void save()}>{t('Save')}</Button>
        </div>
      </>}
    </Frame>
  )
}

/** Space and Enter press the big button from anywhere in its step, except where they have a job of their own. */
function useMarkKeys(press: () => void) {
  const big = useRef<HTMLButtonElement>(null)
  const ours = (e: KeyboardEvent) => (e.key === ' ' || e.key === 'Enter') && (e.target === big.current || !(e.target as Element).closest('button, input, textarea, select, summary, a'))
  return {
    big,
    keys: {
      onKeyDown: (e: KeyboardEvent) => { if (!ours(e)) return; e.preventDefault(); e.stopPropagation(); if (!e.repeat) press() },
      onKeyUp: (e: KeyboardEvent) => { if (ours(e)) e.preventDefault() },
    },
  }
}

function usePlaying(audio: RefObject<HTMLAudioElement | null>) {
  const [playing, setPlaying] = useState(false)
  useEffect(() => {
    const m = audio.current
    if (!m) return
    const look = () => setPlaying(!m.paused)
    look()
    m.addEventListener('play', look); m.addEventListener('pause', look)
    return () => { m.removeEventListener('play', look); m.removeEventListener('pause', look) }
  }, [audio])
  return playing
}

function Tap({ lines, change, audio, done }: { lines: Line[]; change: (l: Line[]) => void; audio: RefObject<HTMLAudioElement | null>; done: () => void }) {
  // The first line still without a time is where to go on from.
  const [next, setNext] = useState(() => Math.max(0, lines.findIndex((l) => l.start === null)))
  const [undo, setUndo] = useState<{ i: number; before: Line; at: number }[]>([])
  const playing = usePlaying(audio)
  const all = next >= lines.length

  const seek = (s: number) => { if (audio.current) audio.current.currentTime = Math.max(0, s) }
  const started = useRef(false)
  const press = () => {
    if (all) { done(); return }
    const m = audio.current
    if (!m) return
    if (m.paused) {
      // The first Play begins at the top, or just before where the marking left off.
      if (!started.current) seek(next ? (lines[next - 1].start ?? 0) / 1000 - LEAD_S : 0)
      started.current = true
      void m.play().catch(() => {})
      return
    }
    const ms = m.currentTime * 1000
    setUndo([...undo, { i: next, before: lines[next], at: ms }])
    change(tapped(lines, next, ms))
    setNext(next + 1)
  }
  const { big, keys } = useMarkKeys(press)
  useEffect(() => { big.current?.focus() }, [big])
  const back = () => {
    const last = undo[undo.length - 1]
    if (!last) return
    setUndo(undo.slice(0, -1))
    change(lines.map((l, i) => (i === last.i ? last.before : l)))
    setNext(last.i)
    seek(last.at / 1000 - LEAD_S)
    big.current?.focus()
  }
  const from = (i: number) => {
    setNext(i)
    setUndo([])
    started.current = true
    const at = lines[i].start ?? lines[i - 1]?.start ?? 0
    seek(at / 1000 - LEAD_S)
    void audio.current?.play().catch(() => {})
    big.current?.focus()
  }

  return (
    <div className="lt-tap" {...keys}>
      <p className="lt-note">{t('Play the song and press the big button, Space or Enter as each line begins.')}</p>
      <div aria-live="polite">
        {next > 0 && <p className="lt-current" dir="auto">{lines[next - 1]?.text}</p>}
        {!all && <p className="lt-next" dir="auto"><span className="lt-label">{t('Next line')}</span>{lines[next].text}</p>}
        <p className="lt-note">{all ? t('Every line has its time.') : t('Line {n} of {count}', { n: num(next + 1), count: num(lines.length) })}</p>
      </div>
      <button ref={big} type="button" className="btn primary lt-big" onClick={press}>
        {all ? t('Done') : playing ? t('This line begins') : t('Play')}
      </button>
      <div className="lt-row-tools">
        <Button disabled={!undo.length} onClick={back}>{t('Undo')}</Button>
        <Button disabled={!next} onClick={() => from(0)}>{t('Start again')}</Button>
        <Button variant={all ? 'primary' : 'default'} onClick={done}>{t('Check the times')}</Button>
      </div>
      <details className="lt-from">
        <summary>{t('Start again from a line')}</summary>
        <ol>{lines.map((l, i) => <li key={l.key}><Button variant="ghost" size="sm" aria-current={i === next ? 'step' : undefined} onClick={() => from(i)}>
          <span className="lt-time">{l.start === null ? '–' : showTime(l.start)}</span> <bdi>{l.text}</bdi>
        </Button></li>)}</ol>
      </details>
    </div>
  )
}

function TimeBox({ ms, label, set }: { ms: number | null; label: string; set: (ms: number) => void }) {
  const [typed, setTyped] = useState<string | null>(null)
  const wrong = typed !== null && typed.trim() !== '' && parseTime(typed) === null
  const keep = () => {
    if (typed === null) return
    const got = parseTime(typed)
    if (got !== null && (ms === null || typed !== showTime(ms))) set(got)
    setTyped(null)
  }
  return (
    <span className="lt-timebox">
      <Input inputSize="sm" inputMode="decimal" aria-label={label} aria-invalid={wrong || undefined} placeholder={t('m:ss.s')} dir="ltr"
        value={typed ?? (ms === null ? '' : showTime(ms))} onChange={(e) => setTyped(e.target.value)} onBlur={keep}
        onKeyDown={(e) => { if (e.key === 'Enter') { e.preventDefault(); keep() } }} />
      {wrong && <span className="error" role="alert">{t('Type a time like 1:02.5')}</span>}
    </span>
  )
}

function Check({ lines, change, audio, now, playFrom }: { lines: Line[]; change: (l: Line[]) => void; audio: RefObject<HTMLAudioElement | null>; now: () => number; playFrom: (ms: number) => void }) {
  const [current, setCurrent] = useState(-1)
  const [wordsFor, setWordsFor] = useState<number | null>(null)
  const list = useRef<HTMLOListElement>(null)
  const latest = useRef(lines)
  latest.current = lines
  useEffect(() => {
    const timer = window.setInterval(() => { if (audio.current) setCurrent(lineNow(latest.current, audio.current.currentTime * 1000)) }, 100)
    return () => window.clearInterval(timer)
  }, [audio])
  // The line being sung is kept in sight, but not from under someone's hands.
  useEffect(() => {
    if (audio.current?.paused || list.current?.contains(document.activeElement)) return
    list.current?.children[current]?.scrollIntoView({ block: 'nearest' })
  }, [current, audio])

  // What a press changed can be taken back; typing has the field's own undo.
  const [before, setBefore] = useState<Line[][]>([])
  const step = (next: Line[]) => { setBefore([...before.slice(-30), lines]); change(next) }
  const undo = () => { const last = before[before.length - 1]; if (last) { setBefore(before.slice(0, -1)); change(last) } }
  const put = (i: number, line: Line) => step(lines.map((l, n) => (n === i ? line : l)))
  const type = (i: number, line: Line) => change(lines.map((l, n) => (n === i ? line : l)))
  const add = (at: number) => step([...lines.slice(0, at), newLine(''), ...lines.slice(at)])
  // Only the line being worked on shows its buttons: two stops a line for a keyboard or a remote, not eight.
  const [open, setOpen] = useState<number | null>(() => lines[0]?.key ?? null)

  const worded = lines.findIndex((l) => l.key === wordsFor)
  if (worded >= 0) return <WordTimes line={lines[worded]} audio={audio} playFrom={playFrom} keep={(l) => put(worded, l)} done={() => setWordsFor(null)} />

  return (
    <>
      <div className="lt-row-tools" role="group" aria-label={t('All lines')}>
        <Button size="sm" onClick={() => step(shiftAll(lines, -NUDGE))}>{t('All lines 0.2 s earlier')}</Button>
        <Button size="sm" onClick={() => step(shiftAll(lines, NUDGE))}>{t('All lines 0.2 s later')}</Button>
        <Button size="sm" disabled={!before.length} onClick={undo}>{t('Undo')}</Button>
      </div>
      <ol className="lt-lines" ref={list}>
        {lines.map((l, i) => {
          const n = num(i + 1)
          return (
            <li key={l.key} className={i === current ? 'lt-now' : undefined} aria-current={i === current ? 'true' : undefined} onFocus={() => setOpen(l.key)}>
              <Input className="lt-text" dir="auto" maxLength={1000} aria-label={t('Words of line {n}', { n })} value={l.text} onChange={(e) => type(i, retext(l, e.target.value))} />
              <div className="lt-row-tools">
                <TimeBox ms={l.start} label={t('Time of line {n}', { n })} set={(ms) => put(i, moveTo(l, ms))} />
                {open === l.key && <>
                <Button size="sm" disabled={l.start === null} aria-label={t('Line {n} 0.2 s earlier', { n })} onClick={() => put(i, nudge(l, -NUDGE))}>−0.2</Button>
                <Button size="sm" disabled={l.start === null} aria-label={t('Line {n} 0.2 s later', { n })} onClick={() => put(i, nudge(l, NUDGE))}>+0.2</Button>
                <Button size="sm" onClick={() => put(i, moveTo(l, now()))}>{t('Set to now')}</Button>
                <Button size="sm" disabled={l.start === null} onClick={() => playFrom(l.start!)}>{t('Play from here')}</Button>
                <Button size="sm" variant="ghost" disabled={!wordsOf(l.text).length} onClick={() => setWordsFor(l.key)}>{t('Word times')}</Button>
                <Button size="sm" variant="ghost" onClick={() => add(i + 1)}>{t('Add a line below')}</Button>
                <Button size="sm" variant="ghost" aria-label={t('Remove line {n}', { n })} onClick={() => step(lines.filter((_, k) => k !== i))}>{t('Remove')}</Button>
                </>}
              </div>
            </li>
          )
        })}
      </ol>
      <Button size="sm" onClick={() => add(lines.length)}>{t('Add a line')}</Button>
    </>
  )
}

/** Optional: each word of one line, tapped as it is sung. */
function WordTimes({ line, audio, playFrom, keep, done }: { line: Line; audio: RefObject<HTMLAudioElement | null>; playFrom: (ms: number) => void; keep: (l: Line) => void; done: () => void }) {
  const words = wordsOf(line.text)
  const [marked, setMarked] = useState<Word[] | null>(null)
  const playing = usePlaying(audio)
  const shown = marked ?? line.words
  const begin = () => { setMarked([]); playFrom((line.start ?? (audio.current?.currentTime ?? 0) * 1000) - 2000); big.current?.focus() }
  const press = () => {
    const m = audio.current
    if (!m) return
    if (!marked) { begin(); return }
    if (marked.length >= words.length) { done(); return }
    if (m.paused) { void m.play().catch(() => {}); return }
    const next = [...marked, { at: Math.round(m.currentTime * 1000), text: words[marked.length] }]
    setMarked(next)
    if (next.length < words.length) return
    const last = next[next.length - 1].at
    keep({ ...line, text: words.join(''), words: next, start: next[0].at, end: line.end !== null && line.end > last ? line.end : null })
  }
  const { big, keys } = useMarkKeys(press)
  useEffect(() => { big.current?.focus() }, [big])
  const all = !!marked && marked.length >= words.length

  return (
    <div className="lt-tap" {...keys}>
      <p className="lt-note">{t('Press as each word begins.')}</p>
      <p className="lt-words" dir="auto">
        {words.map((w, i) => <span key={i} className={marked && i === marked.length ? 'lt-word lt-now' : 'lt-word'}>
          <bdi>{w.trim()}</bdi><span className="lt-time">{(marked ? marked[i] : shown[i]) ? showTime((marked ? marked[i] : shown[i]).at) : '–'}</span>
        </span>)}
      </p>
      <button ref={big} type="button" className="btn primary lt-big" onClick={press}>
        {!marked ? t('Start') : all ? t('Done') : playing ? t('This word begins') : t('Play')}
      </button>
      <div className="lt-row-tools">
        <Button onClick={begin}>{t('Start again')}</Button>
        <Button disabled={!line.words.length} onClick={() => { setMarked(null); keep({ ...line, words: [] }) }}>{t('Remove word times')}</Button>
        <Button onClick={done}>{t('Back to the lines')}</Button>
      </div>
    </div>
  )
}
