// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// "Edit scenes and skips" for a film or an episode: the parts to skip, the scenes and the content marks of its
// .wittyinfo, on a timeline and by typed times, with the video to find them in. Everything else in the file is kept.
// For a home video (rules.ts, isHomeVideo) it is "Chapters": the scenes alone, under that name. The sums are timelineModel.ts.

import { useCallback, useEffect, useRef, useState, type KeyboardEvent } from 'react'
import { num, t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Segmented } from '../../ui/Choice'
import { Field, Input, Select } from '../../ui/Field'
import { Notice } from '../../ui/Notice'
import { ask } from '../../ui/Overlay'
import { Frame } from './Frame'
import { IconWarning } from '../../icons'
import { toast } from '../../ui/Toast'
import { getItemFramePath, getMarkers, getWittyinfo, putWittyinfo, resetMarkers, useWittyinfoAnyway as forceWittyinfo, type ItemMarkers, type PlaybackSegment, type WittyInfo } from '../api/client.generated'
import { BASE } from '../api/http'
import { CATEGORIES } from '../settings/server/skip.fields'
import { useSession } from '../session'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import type { Title, TitleProps } from './common'
import { DraftOffer } from './DraftOffer'
import { keptWords } from './keptWords.ts'
import { Preview, type PreviewHandle } from './Preview'
import { clock, isHomeVideo, secondsOf } from './rules.ts'
import { TimelineBar, type BarLane } from './TimelineBar'
import { ABSENT_KINDS, anyChanged, back, byStart, changed, handRows, keep, newKey, newSkip, noHistory, placed, problems, read, SKIP_KINDS, twice, usualAction, view, write, type Action, type Grip, type Lane, type MarkRow, type Problem, type SceneRow, type Sections, type SkipRow, type Work } from './timelineModel.ts'
import { useDraft } from './useDraft'
import './timeline.css'

const kindName = (kind: string) => {
  switch (kind) {
    case 'intro': return t('Intro')
    case 'recap': return t('Recap')
    case 'credits': return t('Credits')
    case 'preview': return t('Preview of what comes next')
    case 'commercial': return t('Advert break')
    case 'postcredits': return t('Scene after the credits')
    case 'custom': return t('Something else')
    default: return kind
  }
}

const absentName = (kind: string) => {
  switch (kind) {
    case 'intro': return t('No intro')
    case 'recap': return t('No recap')
    case 'credits': return t('No credits')
    case 'preview': return t('No preview of what comes next')
    case 'postcredits': return t('No scene after the credits')
    default: return t('No advert breaks')
  }
}

const sourceName = (source: string | undefined) => {
  switch (source) {
    case 'wittyinfo': return t('From this title’s .wittyinfo')
    case 'manual': return t('Set by hand on the server')
    case 'skip.json': return t('From a skip file beside the video')
    case 'edl': return t('From an EDL file beside the video')
    case 'wittyinfo-season': return t('From the season’s defaults')
    case 'wittyinfo-show': return t('From the show’s defaults')
    case 'chapters': return t('From the video’s chapter names')
    case 'detected': return t('Found by comparing the episodes’ sound')
    case 'show': return t('From the show’s usual intro')
    default: return source ?? ''
  }
}

const categoryName = (c: string) => CATEGORIES.find((x) => x.key === c)?.title() ?? (c === 'blood' ? t('Blood') : c === 'self-harm' ? t('Self-harm') : c)
const categoryIds = () => [...CATEGORIES.map((c) => c.key as string).filter((k) => k !== 'flashing'), 'blood', 'self-harm']

const tenth = (s: number) => Math.round(s * 10) / 10
const shownTime = (s: number) => clock(tenth(s))

type Loaded = { info: WittyInfo; markers: ItemMarkers }

export function TimelineEditor(props: TitleProps & { title: Title }) {
  const { http } = useSession()
  const { title, close, onChanged } = props
  const home = isHomeVideo(title.libraryKind)
  const [loaded, setLoaded] = useState<Loaded | null>(null)
  const [saved, setSaved] = useState<Work | null>(null)
  const [work, setWork] = useState<Work | null>(null)
  const [history, setHistory] = useState(() => noHistory<Work>())
  const [failed, setFailed] = useState<unknown>(null)
  const [error, setError] = useState<unknown>(null)
  const [notice, setNotice] = useState('')
  const [busy, setBusy] = useState(false)
  const [lane, setLane] = useState<Lane>(home ? 'scenes' : 'skips')
  const [selected, setSelected] = useState<number | null>(null)
  const [adding, setAdding] = useState('intro')
  const [zoom, setZoom] = useState('0')
  const [middle, setMiddle] = useState(0)
  // The moment in the preview, and the one last asked for by hand.
  const [at, setAt] = useState(0)
  const [wish, setWish] = useState<number | null>(null)
  const [still, setStill] = useState<number | null>(null)
  const [open, setOpen] = useState(false)
  const [videoLength, setVideoLength] = useState(0)
  const [frame, setFrame] = useState(0)
  const player = useRef<PreviewHandle>(null)
  const toPlay = useRef<{ from: number; until?: number; still?: boolean } | null>(null)

  const load = useCallback(async () => {
    setFailed(null)
    try {
      const [info, markers] = await Promise.all([getWittyinfo(http, 'item', title.id), getMarkers(http, title.id)])
      const file = read(info.info)
      const all = { ...file, skips: byStart([...file.skips, ...(markers.manual ? handRows(file, markers.segments) : [])]) }
      setLoaded({ info, markers })
      setSaved(all)
      setWork(all)
      setHistory(noHistory<Work>())
    } catch (e) { setFailed(e) }
  }, [http, title.id])
  useEffect(() => { void load() }, [load])

  const sections: Sections = saved && work ? changed(saved, work) : {}
  const dirty = anyChanged(sections)
  const keeper = useDraft<Work>('timeline.' + title.id, work, dirty)

  const marks = work ? [...work.skips, ...work.scenes, ...work.marks] : []
  const duration = loaded?.info.durationSec || videoLength || Math.max(600, ...marks.map((r) => ('end' in r && r.end !== null ? r.end : r.start) + 60))

  // The preview follows what was asked for, once the hand rests: the video where it is open, else a still picture.
  useEffect(() => {
    if (wish === null) return
    const timer = window.setTimeout(() => { if (player.current) player.current.seek(wish); else setStill(wish) }, player.current?.cheap() ? 80 : 350)
    return () => window.clearTimeout(timer)
  }, [wish])
  useEffect(() => {
    const w = toPlay.current
    if (!open || !w || !player.current) return
    toPlay.current = null
    if (w.still) player.current.seek(w.from); else player.current.playFrom(w.from, w.until)
  }, [open])

  const look = (s: number) => { const v = tenth(Math.min(duration, Math.max(0, s))); setAt(v); setWish(v) }
  const playFrom = (from: number, until?: number) => {
    setWish(null)
    if (player.current) player.current.playFrom(Math.max(0, from), until)
    else { toPlay.current = { from: Math.max(0, from), until }; setOpen(true) }
  }

  const change = (next: Work, tag = '') => {
    if (!work) return
    setHistory((h) => keep(h, work, tag, Date.now()))
    setWork(next)
    setNotice('')
    setError(null)
  }
  const undo = () => {
    const step = back(history)
    if (!step.to) return
    setHistory(step.history)
    setWork(step.to)
    setNotice('')
  }

  const put = <K extends Lane>(which: K, key: number, part: Partial<Work[K][number]>, tag = '') => {
    if (work) change({ ...work, [which]: work[which].map((r) => (r.key === key ? { ...r, ...part } : r)) }, tag)
  }
  const remove = (which: Lane, key: number) => { if (work) change({ ...work, [which]: work[which].filter((r) => r.key !== key) }); setSelected(null) }

  const select = (which: Lane, key: number) => { setLane(which); setSelected(key) }
  const place = (which: Lane, key: number, grip: Grip, time: number, tag: string) => {
    const row = work?.[which].find((r) => r.key === key)
    if (!row || !work) return
    const next = placed(row, grip, time, duration)
    change({ ...work, [which]: work[which].map((r) => (r.key === key ? next : r)) }, tag)
    look(grip === 'end' ? ('end' in next && next.end !== null ? next.end! : duration) : next.start)
  }

  const added = (which: Lane, row: SkipRow | SceneRow | MarkRow) => {
    if (!work) return
    const kind = which === 'skips' ? (row as SkipRow).kind : ''
    change({ ...work, [which]: [...work[which], row], absent: work.absent.filter((k) => k !== kind) })
    select(which, row.key)
    setMiddle(row.start)
  }
  const addSkip = () => added('skips', newSkip(adding, at, duration))
  const sceneName = (n: number) => (home ? t('Chapter {n}', { n }) : t('Scene {n}', { n }))
  const addScene = () => added('scenes', { key: newKey(), title: sceneName((work?.scenes.length ?? 0) + 1), start: tenth(at) })
  const addMark = () => {
    const start = tenth(Math.min(at, Math.max(0, duration - 1)))
    added('marks', { key: newKey(), category: 'violence', level: 0, action: '', label: '', start, end: tenth(Math.min(duration, start + 10)) })
  }
  const copyChapters = async () => {
    const chapters = loaded?.info.chapters
    if (!work || !chapters?.length) return
    if (work.scenes.length && !await ask({ title: home ? t('Replace the chapters?') : t('Replace the scenes?'), body: home ? t('The chapters listed here are replaced by the video’s own chapters.') : t('The scenes listed here are replaced by the video’s own chapters.'), confirm: t('Replace them'), cancel: t('Keep them') })) return
    change({ ...work, scenes: chapters.map((c, i) => ({ key: newKey(), title: c.title || sceneName(i + 1), start: c.start })) })
    setSelected(null)
  }

  // What isn't shown here can't be put right here, and isn't written.
  const wrong = work ? problems(work, duration).filter((p) => !home || p.lane === 'scenes') : []

  const save = async () => {
    if (!work || !loaded || !saved || busy) return
    if (wrong.length) { select(wrong[0].lane, wrong[0].key); return }
    setBusy(true); setError(null); setNotice('')
    try {
      const fresh = await getWittyinfo(http, 'item', title.id)
      const done = await putWittyinfo(http, 'item', title.id, { info: write(fresh.info, work, sections, fresh.version) })
      // The file says it now: what was set by hand on the server before would only come back under it.
      const markers = sections.skips && loaded.markers.manual ? await resetMarkers(http, title.id) : await getMarkers(http, title.id)
      setLoaded({ info: done, markers })
      setSaved(work)
      setNotice(done.match && !done.match.usable ? t('Saved, but the file was made for another cut of this video, so it is not used yet.')
        : keptWords(done.keptBecause, 'video') ?? (done.origin === 'file' ? t('Saved beside the video.') : t('Saved. The server keeps it.')))
      onChanged?.()
    } catch (e) { setError(e) }
    setBusy(false)
  }

  const byFiles = async () => {
    if (!loaded || !work || !saved) return
    if (!await ask({ title: t('Forget the skips set by hand?'), body: t('The skips are taken out of this title’s .wittyinfo, and times set by hand before are forgotten. What the other files say and what the server found is used again. Scenes and content marks stay.'), confirm: t('Forget them'), cancel: t('Keep them'), danger: true })) return
    setBusy(true); setError(null); setNotice('')
    try {
      const fresh = await getWittyinfo(http, 'item', title.id)
      const none: Work = { skips: [], scenes: [], marks: [], absent: [] }
      const done = fresh.info && (fresh.info.segments || fresh.info.absent)
        ? await putWittyinfo(http, 'item', title.id, { info: write(fresh.info, none, { skips: true }, fresh.version) })
        : fresh
      const markers = loaded.markers.manual ? await resetMarkers(http, title.id) : await getMarkers(http, title.id)
      setLoaded({ info: done, markers })
      setSaved({ ...saved, skips: [], absent: [] })
      setWork({ ...work, skips: [], absent: [] })
      setHistory(noHistory<Work>())
      setSelected(null)
      setNotice(keptWords(done.keptBecause, 'video') ?? t('The skips go by the files again.'))
      onChanged?.()
    } catch (e) { setError(e) }
    setBusy(false)
  }

  const anyway = async () => {
    setBusy(true); setError(null)
    try { await forceWittyinfo(http, 'item', title.id, { use: true }); await load(); onChanged?.() } catch (e) { setError(e) }
    setBusy(false)
  }

  const tryClose = async () => {
    if (dirty && !keeper.kept && !await ask({ title: t('Close without saving?'), body: t('This device can’t keep your work, so it is lost.'), confirm: t('Close without saving'), cancel: t('Keep editing'), danger: true })) return
    if (dirty && keeper.kept && !keeper.found) toast(t('Not saved yet. Your work is kept on this device.'))
    close()
  }

  const goOn = () => {
    if (!keeper.found) return
    setWork(keeper.found.value)
    keeper.resume()
  }

  const onKeys = (e: KeyboardEvent) => {
    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === 'z' && !(e.target as Element).closest('input, textarea')) { e.preventDefault(); undo() }
  }

  const heading = home ? t('Chapters') : t('Edit scenes and skips')
  const draw = () => {
    if (keeper.found && work) return <DraftOffer at={keeper.found.at} goOn={goOn} startOver={keeper.discard} />
    if (!work || !loaded || !saved) return failed ? <LoadFailed what={heading} why={why(failed)} retry={() => void load()} /> : <Spinner />
    const { info, markers } = loaded
    const [from, to] = view(duration, Number(zoom), middle)
    const has = (kind: string) => work.skips.some((r) => r.kind === kind)
    // What is in force from somewhere else than the parts listed here.
    const elsewhere = markers.segments.filter((s) => s.source !== 'wittyinfo' && s.source !== 'manual' && !has(s.kind) && !work.absent.includes(s.kind))
    const skipName = (r: SkipRow) => (r.kind === 'custom' && r.label.trim() ? r.label.trim() : kindName(r.kind))
    const bad = (key: number) => wrong.some((p) => p.key === key)
    const lanes: BarLane[] = [
      {
        id: 'skips', label: t('Skips'),
        blocks: work.skips.map((r) => ({ key: r.key, name: skipName(r), start: r.start, end: r.end ?? duration, grips: ['start', 'end', 'move'], wrong: bad(r.key) })),
        ghosts: elsewhere.map((s) => ({ name: kindName(s.kind), start: s.startMs / 1000, end: s.endMs > s.startMs ? s.endMs / 1000 : duration })),
      },
      {
        id: 'scenes', label: t('Scenes'),
        blocks: byStart(work.scenes).map((r, i, all) => ({ key: r.key, name: r.title, start: r.start, end: all[i + 1]?.start ?? duration, grips: ['start', 'move'], wrong: bad(r.key) })),
      },
      { id: 'marks', label: t('Content'), blocks: work.marks.map((r) => ({ key: r.key, name: categoryName(r.category), start: r.start, end: r.end, grips: ['start', 'end', 'move'], wrong: bad(r.key) })) },
    ]
    const rows: (SkipRow | SceneRow | MarkRow)[] = byStart<SkipRow | SceneRow | MarkRow>(work[lane])
    const nameOf = (r: SkipRow | SceneRow | MarkRow) => (lane === 'skips' ? skipName(r as SkipRow) : lane === 'scenes' ? (r as SceneRow).title || t('No name') : categoryName((r as MarkRow).category))
    const noName = home ? t('Give the chapter a name.') : t('Give the scene a name.')
    const problemWords = (p: Problem | undefined) => (!p ? undefined : p.what === 'name' ? noName : p.what === 'past' ? t('This is after the end of the video.') : t('It has to end after it starts.'))

    const pastEnd = wrong.filter((p) => p.lane === lane && p.what === 'past').length
    const pastLine = lane !== 'scenes' ? (pastEnd === 1 ? t('1 part starts after the end of the video.') : t('{count} parts start after the end of the video.', { count: num(pastEnd) }))
      : home ? (pastEnd === 1 ? t('1 chapter starts after the end of the video.') : t('{count} chapters start after the end of the video.', { count: num(pastEnd) }))
        : (pastEnd === 1 ? t('1 scene starts after the end of the video.') : t('{count} scenes start after the end of the video.', { count: num(pastEnd) }))

    const times = (r: SkipRow | SceneRow | MarkRow) => {
      const end = 'end' in r ? r.end : undefined
      const finish = end ?? duration
      return (
        <>
          <div className="tl-times">
            <TimeBox label={t('Starts')} value={r.start} set={(v) => { if (v !== null) { put(lane, r.key, { start: v }, `type${r.key}s`); look(v) } }} />
            <Button size="sm" onClick={() => put(lane, r.key, { start: tenth(at) })}>{t('Set start to now')}</Button>
            {end !== undefined && <>
              <TimeBox label={t('Ends')} value={end} optional={lane === 'skips'} placeholder={lane === 'skips' ? t('End of the video') : undefined}
                set={(v) => { if (v !== null || lane === 'skips') { put(lane, r.key, { end: v }, `type${r.key}e`); if (v !== null) look(v) } }} />
              <Button size="sm" onClick={() => put(lane, r.key, { end: tenth(at) })}>{t('Set end to now')}</Button>
            </>}
          </div>
          <div className="te-row">
            <Button size="sm" onClick={() => playFrom(r.start, lane === 'scenes' ? undefined : finish)}>{t('Play from here')}</Button>
            {end !== undefined && <Button size="sm" onClick={() => playFrom(finish - 3, finish + 3)}>{t('Play around the end')}</Button>}
            <Button size="sm" variant="ghost" aria-label={t('Remove {part}', { part: nameOf(r) })} onClick={() => remove(lane, r.key)}>{t('Remove')}</Button>
          </div>
        </>
      )
    }

    const fields = (r: SkipRow | SceneRow | MarkRow) => {
      const problem = problemWords(wrong.find((p) => p.key === r.key))
      if (lane === 'skips') {
        const s = r as SkipRow
        return (
          <div className="tl-form">
            <div className="tl-pair">
              <Field label={t('What it is')}>
                <Select value={s.kind} onChange={(e) => {
                  const kind = e.target.value
                  change({ ...work, absent: work.absent.filter((k) => k !== kind), skips: work.skips.map((x) => (x.key === s.key ? { ...x, kind, action: x.action === usualAction(x.kind) ? usualAction(kind) : x.action } : x)) })
                }} options={SKIP_KINDS.map((k) => ({ value: k, label: kindName(k) }))} />
              </Field>
              <Field label={t('While it plays')}>
                <Select value={s.action} onChange={(e) => put('skips', s.key, { action: e.target.value as Action })}
                  options={[{ value: 'button', label: t('Skip button') }, { value: 'auto', label: t('Skip by itself') }, { value: 'mark', label: t('Only mark it') }]} />
              </Field>
              <Field label={t('Name')} hint={s.kind === 'custom' ? t('Shown on the skip button.') : t('Optional.')}>
                <Input value={s.label} maxLength={200} onChange={(e) => put('skips', s.key, { label: e.target.value }, `label${s.key}`)} />
              </Field>
            </div>
            {s.action === 'auto' && <p className="muted">{t('It is skipped by itself for people whose settings allow that. Others get the button.')}</p>}
            {times(r)}
            {problem && <p className="error" role="alert">{problem}</p>}
          </div>
        )
      }
      if (lane === 'scenes') {
        const s = r as SceneRow
        return (
          <div className="tl-form">
            <Field label={home ? t('Name of the chapter') : t('Title of the scene')} error={!s.title.trim() ? noName : undefined}>
              <Input value={s.title} maxLength={500} onChange={(e) => put('scenes', s.key, { title: e.target.value }, `title${s.key}`)} />
            </Field>
            {times(r)}
            {problem && s.title.trim() && <p className="error" role="alert">{problem}</p>}
          </div>
        )
      }
      const m = r as MarkRow
      return (
        <div className="tl-form">
          <div className="tl-pair">
            <Field label={t('What it is')}>
              <Select value={m.category} onChange={(e) => put('marks', m.key, { category: e.target.value })} options={[...new Set([...categoryIds(), m.category])].map((k) => ({ value: k, label: categoryName(k) }))} />
            </Field>
            <Field label={t('How strong')}>
              <Select value={String(m.level)} onChange={(e) => put('marks', m.key, { level: Number(e.target.value) })}
                options={[{ value: '0', label: t('Not set') }, { value: '1', label: t('Mild') }, { value: '2', label: t('Moderate') }, { value: '3', label: t('Strong') }]} />
            </Field>
            <Field label={t('Suggestion')}>
              <Select value={m.action} onChange={(e) => put('marks', m.key, { action: e.target.value })}
                options={[{ value: '', label: t('None') }, { value: 'skip', label: t('Skip') }, { value: 'mute', label: t('Mute') }, { value: 'warn', label: t('Warn') }, ...(m.action === 'blur' ? [{ value: 'blur', label: t('Blur') }] : [])]} />
            </Field>
            <Field label={t('Name')} hint={t('Optional.')}>
              <Input value={m.label} maxLength={200} onChange={(e) => put('marks', m.key, { label: e.target.value }, `label${m.key}`)} />
            </Field>
          </div>
          {times(r)}
          {problem && <p className="error" role="alert">{problem}</p>}
        </div>
      )
    }

    return (
      <div className="te-stack">
        {info.fileError && <Notice tone="warn">{t('The .wittyinfo beside the video can’t be used: {why}', { why: info.fileError })}</Notice>}
        {info.match && !info.match.usable && (
          <Notice tone="warn" action={<Button size="sm" disabled={busy || dirty} onClick={() => void anyway()}>{t('Use it anyway')}</Button>}>
            {t('This title’s .wittyinfo was made for another cut of this video, so it is not used while playing.')}
          </Notice>
        )}

        <div className="tl-stage">
          {open ? <Preview itemId={title.id} handle={player} onDuration={setVideoLength} onFrame={setFrame} onTime={(s) => setAt(tenth(s))} />
            : <>
              <div className="tl-poster">
                {still !== null && <img src={BASE + getItemFramePath(title.id, { at: still, width: 480 })} alt={t('The picture at {time}', { time: shownTime(still) })}
                  onError={(e) => { e.currentTarget.hidden = true }} onLoad={(e) => { e.currentTarget.hidden = false }} />}
                <Button variant="primary" onClick={() => { toPlay.current = { from: at, still: true }; setOpen(true) }}>{t('Open the video')}</Button>
              </div>
            </>}
        </div>

        <p className="muted">{t('Drag a block to move it, or its ends to make it longer or shorter. With the keyboard, the arrows move 1 second, and 10 with Shift.')}</p>
        <div className="te-row tl-tools">
          <Segmented label={t('Zoom')} value={zoom} onChange={(v) => { setZoom(v); setMiddle(work[lane].find((r) => r.key === selected)?.start ?? at) }}
            options={[{ value: '0', label: t('All') }, { value: '600', label: t('10 minutes') }, { value: '120', label: t('2 minutes') }]} />
          {to - from < duration && <>
            <Button size="sm" disabled={from <= 0} onClick={() => setMiddle((from + to) / 2 - (to - from) / 2)}>{t('Earlier')}</Button>
            <Button size="sm" disabled={to >= duration} onClick={() => setMiddle((from + to) / 2 + (to - from) / 2)}>{t('Later')}</Button>
          </>}
          <Button size="sm" disabled={!history.past.length} onClick={undo}>{t('Undo')}</Button>
        </div>
        <TimelineBar lanes={home ? lanes.filter((l) => l.id === 'scenes').map((l) => ({ ...l, label: t('Chapters') })) : lanes} from={from} to={to} duration={duration} at={at} frame={frame} selected={selected} onSelect={select} onPlace={place} />
        <div className="tl-scrub" dir="ltr">
          <input type="range" min={from} max={to} step={0.1} value={Math.min(to, Math.max(from, at))} aria-label={t('Moment in the video')} aria-valuetext={shownTime(at)} onChange={(e) => look(Number(e.target.value))} />
          <div className="tl-ruler"><span>{shownTime(from)}</span><span>{shownTime(to)}</span></div>
        </div>
        <div className="te-row tl-now">
          <output aria-label={t('Moment in the video')}>{shownTime(at)}</output>
          <Button size="sm" onClick={() => look(at - 1)}>{t('−1 s')}</Button>
          <Button size="sm" onClick={() => look(at + 1)}>{t('+1 s')}</Button>
          {frame > 0 && <>
            <Button size="sm" onClick={() => look(at - frame)}>{t('Back a frame')}</Button>
            <Button size="sm" onClick={() => look(at + frame)}>{t('On a frame')}</Button>
          </>}
        </div>

        {!home && <Segmented<Lane> label={t('What to edit')} value={lane} onChange={(v) => { setLane(v); setSelected(null) }}
          options={[{ value: 'skips', label: t('Skips') }, { value: 'scenes', label: t('Scenes') }, { value: 'marks', label: t('Content') }]} />}

        <p className="muted">
          {lane === 'skips' ? t('Parts people can skip, such as the intro or the credits.')
            : lane === 'scenes' ? t('Named moments to jump to. With any here, they take the place of the video’s own chapters.')
              : t('Parts some people may not want to see or hear. Each person’s settings decide what happens.')}
        </p>
        {pastEnd > 0 ? <p className="tl-warn" role="status"><IconWarning />{pastLine}</p>
          : rows.some((r) => bad(r.key)) && <p className="tl-warn" role="status"><IconWarning />{t('Some of these need fixing. Open a marked one to see why.')}</p>}
        <ul className="te-list tl-parts">
          {rows.map((r) => (
            <li key={r.key}>
              <button type="button" className={'tl-row' + (r.key === selected ? ' on' : '') + (bad(r.key) ? ' wrong' : '')} aria-expanded={r.key === selected} onClick={() => { setSelected(r.key === selected ? null : r.key); setMiddle(r.start); look(r.start) }}>
                {bad(r.key) && <span className="tl-warn" role="img" aria-label={t('Needs fixing')}><IconWarning /></span>}
                <bdi className="te-grow">{nameOf(r)}</bdi>
                <span className="muted" dir="ltr">{shownTime(r.start)}{'end' in r ? ' – ' + (r.end === null ? t('End') : shownTime(r.end)) : ''}</span>
              </button>
              {r.key === selected && fields(r)}
            </li>
          ))}
        </ul>
        {!rows.length && <p className="muted">{home ? t('No chapters yet. Move to the moment, then add one.') : t('Nothing is marked yet. Move to the moment, then add a part.')}</p>}

        {lane === 'skips' && <>
          <div className="te-row">
            <Field label={t('New part')}><Select value={adding} onChange={(e) => setAdding(e.target.value)} options={SKIP_KINDS.map((k) => ({ value: k, label: kindName(k) }))} /></Field>
            <Button variant="primary" disabled={work.skips.length >= 200} onClick={addSkip}>{t('Add at {time}', { time: shownTime(at) })}</Button>
          </div>
          {twice(work.skips).map((k) => <Notice key={k} tone="warn">{k === 'credits' ? t('There is more than one of “{kind}”. Only the last one counts.', { kind: kindName(k) }) : t('There is more than one of “{kind}”. Only the first one counts.', { kind: kindName(k) })}</Notice>)}
          <fieldset className="app-fieldset">
            <legend>{t('This video has no…')}</legend>
            <p className="muted">{t('Tick what it does not have, so that nothing else guesses one.')}</p>
            <div className="tl-checks">
              {ABSENT_KINDS.map((k) => (
                <label key={k}>
                  <input type="checkbox" checked={work.absent.includes(k)} disabled={has(k)}
                    onChange={(e) => change({ ...work, absent: e.target.checked ? [...work.absent, k] : work.absent.filter((x) => x !== k) })} />
                  <span>{absentName(k)}</span>
                </label>
              ))}
            </div>
          </fieldset>
          <details className="tl-force">
            <summary>{t('What plays now')}</summary>
            {!markers.segments.length && <p className="muted">{t('Nothing is skipped in this video.')}</p>}
            <ul className="te-list">
              {markers.segments.map((s: PlaybackSegment, i) => (
                <li key={i}>
                  <span className="te-grow"><b>{s.label || kindName(s.kind)}</b> <span dir="ltr">{shownTime(s.startMs / 1000)} – {shownTime(s.endMs / 1000)}</span> <span className="muted">{sourceName(s.source)}</span></span>
                  {elsewhere.includes(s) && <Button size="sm" onClick={() => added('skips', { key: newKey(), kind: s.kind, start: s.startMs / 1000, end: s.endMs > s.startMs ? s.endMs / 1000 : null, action: (s.action ?? usualAction(s.kind)) as Action, label: s.label ?? '' })}>{t('Change it here')}</Button>}
                </li>
              ))}
            </ul>
            <p className="muted">{t('This shows what is saved.')}</p>
          </details>
        </>}
        {lane === 'scenes' && (
          <div className="te-row">
            <Button variant="primary" onClick={addScene}>{home ? t('Add a chapter at {time}', { time: shownTime(at) }) : t('Add a scene at {time}', { time: shownTime(at) })}</Button>
            {!!info.chapters?.length && <Button onClick={() => void copyChapters()}>{t('Copy the video’s chapters')}</Button>}
          </div>
        )}
        {lane === 'marks' && <div className="te-row"><Button variant="primary" onClick={addMark}>{t('Add a content mark at {time}', { time: shownTime(at) })}</Button></div>}

        {!!error && <p className="error" role="alert">{why(error)}</p>}
        {!!wrong.length && <p className="error" role="alert">{t('Put right what is marked in red before saving.')}</p>}
        <p className="tl-saved" role="status">{notice}</p>
      </div>
    )
  }

  const handSet = !!saved && !!loaded && (saved.skips.length > 0 || saved.absent.length > 0 || loaded.markers.manual)
  const editing = !!work && !keeper.found
  return (
    <Frame title={heading} description={<bdi>{title.name}</bdi>} size="wide" className="tl" onClose={() => void tryClose()}
      actions={<>
        {editing && handSet && !home && <Button variant="ghost" disabled={busy} onClick={() => void byFiles()}>{t('Go by the files again')}</Button>}
        <Button variant="ghost" onClick={() => void tryClose()}>{t('Close')}</Button>
        {editing && <Button variant="primary" busy={busy} disabled={!dirty} onClick={() => void save()}>{t('Save')}</Button>}
      </>}>
      <div onKeyDown={onKeys}>{draw()}</div>
    </Frame>
  )
}

/** A time typed as minutes and seconds; taken on Enter or on leaving. */
function TimeBox({ label, value, set, optional, placeholder }: { label: string; value: number | null; set: (v: number | null) => void; optional?: boolean; placeholder?: string }) {
  const [typed, setTyped] = useState<string | null>(null)
  const got = typed === null ? null : secondsOf(typed)
  const wrong = typed !== null && (Number.isNaN(got) || (got === null && !optional))
  const take = () => {
    if (typed === null || wrong) return
    if (typed !== (value === null ? '' : clock(value))) set(got)
    setTyped(null)
  }
  return (
    <Field label={label} error={wrong ? t('Type a time as minutes and seconds, such as 1:05.') : undefined}>
      <Input inputMode="numeric" dir="ltr" placeholder={placeholder ?? '0:00'} value={typed ?? (value === null ? '' : clock(value))}
        onChange={(e) => setTyped(e.target.value)} onBlur={take} onKeyDown={(e) => { if (e.key === 'Enter') { e.preventDefault(); take() } }} />
    </Field>
  )
}
