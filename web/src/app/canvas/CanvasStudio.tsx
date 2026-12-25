// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The Canvas studio (administrators): the looping video there is, the part of it that loops, and making a new one
// from a clip on this device, from a video on the server or from the title's own video. The server cuts it.
import { useEffect, useRef, useState, type FormEvent } from 'react'
import { useParams } from 'react-router-dom'
import { num, t, tx } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input, Select } from '../../ui/Field'
import { ask, Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { useMedia } from '../../ui/useMedia'
import { TvPart } from '../tv/OnAComputer'
import {
  cancelTask, clearCanvasLoop, deleteCanvas, getItem, getMusicLinks, getTask, listItems, makeCanvas, setCanvasLoop, uploadCanvas,
  type Canvas, type Item, type Task,
} from '../api/client.generated'
import type { Http } from '../api/http'
import { useMe, useSession } from '../session'
import { Bar, LoadFailed, PageHead, Spinner } from '../ui/parts'
import { why } from '../words'
import { thisDevice } from '../player/device'
import { startPlayback, stopPlayback } from '../api/client.generated'
import { canvasSrc } from './CanvasVideo'
import { sendClip } from './sendClip'
import { LoopEditor } from './LoopEditor'
import { GEN_MAX_SEC, GEN_MIN_SEC, MAX_CLIP, MAX_UPLOAD, parseClock, type Range } from './rules'
import { noteCanvasChanged, useCanvas } from './useCanvas'
import './canvas.css'

/** What the simple way offers: the seconds a moving cover is. */
const SIMPLE_MIN = 3, SIMPLE_MAX = 8

type Picked = { kind: 'current' } | { kind: 'self' } | { kind: 'server'; item: Item } | { kind: 'device'; file: File; url: string; duration: number }

const SOURCES: Record<string, string> = {
  made: 'Cut from a video by the server.', uploaded: 'Uploaded here, and kept in the server’s own folder.',
  beside: 'A file beside the media.', folder: 'A file in the metadata folder.',
}
const REFUSED: Record<string, string> = {
  tooBig: 'There is a canvas file beside this, but it is over 64 MB, so it isn’t used.',
  tooLong: 'There is a canvas file beside this, but it is longer than a minute, so it isn’t used.',
  notVideo: 'There is a canvas file beside this, but it isn’t an MP4 or a WebM, so it isn’t used.',
}

/** A task watched until it ends. */
function useTask(http: Http, done: (task: Task) => void) {
  const [task, setTask] = useState<Task | null>(null)
  const after = useRef(done)
  after.current = done
  const id = task && !task.endedAt ? task.id : ''
  useEffect(() => {
    if (!id) return
    const timer = window.setInterval(() => {
      if (document.hidden) return
      getTask(http, id).then((now) => { setTask(now); if (now.endedAt) after.current(now) }, () => {})
    }, 1500)
    return () => window.clearInterval(timer)
  }, [http, id])
  return [task, setTask] as const
}

/**
 * The address of a video on the server that this browser can play as it is, for the loop editor's pictures. Undefined
 * where the server would have to convert it: then the times are typed.
 */
function useServerVideo(http: Http, id: string) {
  const [got, setGot] = useState<{ id: string; url: string } | null>(null)
  useEffect(() => {
    if (!id) return
    let on = true, playback = ''
    const stop = (one: string) => void stopPlayback(http, one).catch(() => {})
    startPlayback(http, id, { device: thisDevice(), positionMs: 0 }).then((p) => {
      if (!on) { if (p.id) stop(p.id); return }
      playback = p.id
      if (p.method === 'direct' && p.url) setGot({ id, url: p.url })
    }, () => {})
    return () => { on = false; if (playback) stop(playback) }
  }, [http, id])
  return got && got.id === id ? got.url : undefined
}

/** The studio for one title, or an album with a song to choose first. */
export function CanvasStudio({ itemId }: { itemId: string }) {
  const { http } = useSession()
  const [item, setItem] = useState<Item | null>(null)
  const [songs, setSongs] = useState<Item[]>([])
  const [song, setSong] = useState('')
  const [failed, setFailed] = useState<unknown>(null)
  useEffect(() => {
    let on = true
    setItem(null); setSong(''); setSongs([]); setFailed(null)
    void (async () => {
      const got = await getItem(http, itemId)
      const inside = got.kind === 'album' ? (await listItems(http, { parent: itemId, kind: 'track', limit: 200 })).items.slice().sort((a, b) => (a.index ?? 0) - (b.index ?? 0)) : []
      if (!on) return
      setItem(got); setSongs(inside); setSong(inside[0]?.id ?? '')
    })().catch((e) => { if (on) setFailed(e) })
    return () => { on = false }
  }, [http, itemId])
  if (failed) return <LoadFailed what={t('Canvas studio')} why={why(failed)} />
  if (!item) return <Spinner />
  if (item.kind !== 'album') return <One key={item.id} title={item} />
  const chosen = songs.find((s) => s.id === song)
  return (
    <div className="cv-studio">
      <label className="cv-pick"><span>{t('Song')}</span><Select value={song} onChange={(e) => setSong(e.target.value)} options={songs.map((s) => ({ value: s.id, label: s.title }))} /></label>
      {chosen && <One key={chosen.id} title={chosen} />}
    </div>
  )
}

function One({ title }: { title: Item }) {
  const { http } = useSession()
  const c = useCanvas(http, title.id, true)
  const info = c.info
  const [picked, setPicked] = useState<Picked | null>(null)
  const [range, setRange] = useState<Range>({ start: 0, end: 6 })
  const [fade, setFade] = useState(true)
  const [busy, setBusy] = useState(false)
  // The first way is: choose a clip, drag over the seconds wanted, done. All the rest is behind Advanced.
  const [advanced, setAdvanced] = useState(false)
  const [task, setTask] = useTask(http, (now) => {
    if (now.state === 'done') { toast(t('The canvas is ready.'), { tone: 'ok' }); setPicked(null) }
    noteCanvasChanged(title.id)
  })
  useEffect(() => () => { if (picked?.kind === 'device') URL.revokeObjectURL(picked.url) }, [picked])
  const seen = useServerVideo(http, picked?.kind === 'self' ? title.id : picked?.kind === 'server' ? picked.item.id : '')
  const [sent, setSent] = useState<number>()

  const length = (p: Picked) => (p.kind === 'device' ? p.duration : p.kind === 'server' ? (p.item.runtimeMs ?? 0) / 1000 : p.kind === 'self' ? (title.runtimeMs ?? 0) / 1000 : (info?.durationMs ?? 0) / 1000)
  const choose = (p: Picked) => {
    setPicked(p)
    const len = length(p)
    if (p.kind === 'current') setRange({ start: (info?.loopStartMs ?? 0) / 1000, end: (info?.loopEndMs ?? info?.durationMs ?? 0) / 1000 })
    else { const s = len > 30 ? Math.round(len * 2.5) / 10 : 0; setRange({ start: s, end: Math.min(len, s + 6) }) }
  }
  const run = async (work: () => Promise<void>) => {
    setBusy(true)
    try { await work() } catch (e) { toast(why(e), { tone: 'danger' }) }
    setBusy(false)
  }
  const make = () => run(async () => {
    if (!picked) return
    if (picked.kind === 'current') {
      await setCanvasLoop(http, title.id, { startMs: Math.round(range.start * 1000), endMs: Math.round(range.end * 1000) })
      toast(t('Loop saved'), { tone: 'ok' }); noteCanvasChanged(title.id); setPicked(null)
      return
    }
    const startMs = Math.round(range.start * 1000), durationMs = Math.round((range.end - range.start) * 1000)
    if (picked.kind === 'device') {
      try { setTask(await sendClip(title.id, picked.file, { startMs, durationMs, crossfade: fade }, setSent)) } finally { setSent(undefined) }
    } else setTask(await makeCanvas(http, title.id, { startMs, durationMs, crossfade: fade, ...(picked.kind === 'server' ? { fromId: picked.item.id } : {}) }))
  })
  const whole = () => run(async () => { await clearCanvasLoop(http, title.id); noteCanvasChanged(title.id) })
  const remove = async () => {
    if (!await ask({ title: t('Remove this canvas?'), body: t('The still cover shows again. A canvas file beside the media, if there is one, takes its place.'), confirm: t('Remove'), danger: true })) return
    await run(async () => { await deleteCanvas(http, title.id); toast(t('Canvas removed'), { tone: 'ok' }); noteCanvasChanged(title.id) })
  }
  const own = info?.source === 'made' || info?.source === 'uploaded'
  const running = !!task && !task.endedAt
  const len = picked ? length(picked) : 0
  const tooShort = !!picked && len > 0 && len < (picked.kind === 'current' ? 0.5 : GEN_MIN_SEC)

  return (
    <div className="cv-studio">
      <p>{t('A short, silent video that loops with “{title}”.', { title: title.title })}</p>
      {c.failed ? <p role="alert">{why(c.failed)}</p> : !info && <Spinner />}
      {running && <div className="cv-task" role="status"><span>{t('Canvas cutting')}{task.percent !== undefined && ' · ' + t('{n}%', { n: Math.round(task.percent) })}</span>
        <Bar value={task.percent} label={t('Canvas cutting')} /><Button size="sm" variant="ghost" onClick={() => void cancelTask(http, task.id).catch(() => {})}>{t('Cancel')}</Button></div>}
      {task?.endedAt && task.state === 'failed' && <p className="error" role="alert">{t('The canvas couldn’t be made.')} {task.detail}</p>}
      {info && !picked && <>
        {info.refused && <p role="status">{t(REFUSED[info.refused] ?? '')}</p>}
        {info.available ? <Current id={title.id} info={info} stamp={c.stamp}>
          {advanced && info.canMake && <Button size="sm" disabled={running} onClick={() => choose({ kind: 'current' })}>{t('Set its loop')}</Button>}
          {advanced && !!info.loopEndMs && <Button size="sm" variant="ghost" disabled={busy} onClick={() => void whole()}>{t('Loop all of it')}</Button>}
          {own && <Button size="sm" variant="danger" disabled={busy} onClick={() => void remove()}>{t('Remove')}</Button>}
        </Current> : <p>{t('No canvas yet.')}</p>}
        {!info.canMake && <p>{t('This server can’t cut a canvas: its FFmpeg has no H.264 encoder.')}</p>}
        <Sources title={title} simple={!advanced && !!info.canMake} canMake={!!info.canMake} disabled={running || busy} pick={choose} uploaded={() => noteCanvasChanged(title.id)} />
        {!!info.canMake && <Button size="sm" variant="ghost" aria-expanded={advanced} onClick={() => setAdvanced((a) => !a)}>{t('Advanced')}</Button>}
      </>}
      {picked && info && <section aria-label={t('Choose the loop')}>
        <h3>{picked.kind === 'current' ? t('The part that loops') : picked.kind === 'device' ? picked.file.name : picked.kind === 'server' ? picked.item.title : t('This title’s own video')}</h3>
        {tooShort ? <p role="alert">{t('That video is too short to loop.')}</p> : len > 0 ? <>
          <LoopEditor duration={len} value={range} onChange={setRange} min={picked.kind === 'current' ? 0.5 : advanced ? GEN_MIN_SEC : Math.min(SIMPLE_MIN, len)} max={picked.kind === 'current' ? len : Math.min(advanced ? GEN_MAX_SEC : SIMPLE_MAX, len)}
            url={picked.kind === 'device' ? picked.url : picked.kind === 'current' ? canvasSrc(title.id, c.stamp) : seen}
            frames={picked.kind === 'self' ? title.id : picked.kind === 'server' ? picked.item.id : undefined} />
          {(advanced || !seen) && (picked.kind === 'self' || picked.kind === 'server') && <Times key={picked.kind} range={range} set={setRange} duration={len} />}
        </> : <p role="status">{t('How long this video is isn’t known.')}</p>}
        {advanced && picked.kind !== 'current' && <label className="cv-check"><input type="checkbox" checked={fade} onChange={(e) => setFade(e.target.checked)} /> {t('Blend the end into the start, so the loop has no jump')}</label>}
        {picked.kind === 'device' && <p>{t('The clip is sent to the server, the part between the handles is cut from it, and the clip is deleted.')}</p>}
        {sent !== undefined && <div className="cv-task" role="status"><span>{t('Sending the clip…')} {t('{n}%', { n: sent })}</span><Bar value={sent} label={t('Sending the clip…')} /></div>}
        <div className="cv-row">
          <Button variant="ghost" disabled={busy} onClick={() => setPicked(null)}>{t('Back')}</Button>
          <Button variant="primary" busy={busy} disabled={busy || running || tooShort || !len} onClick={() => void make()}>{picked.kind === 'current' ? t('Save the loop') : t('Make the canvas')}</Button>
        </div>
      </section>}
    </div>
  )
}

function Current({ id, info, stamp, children }: { id: string; info: Canvas; stamp: number; children: React.ReactNode }) {
  const s = (ms: number) => num(ms / 1000, { minimumFractionDigits: 1, maximumFractionDigits: 1 })
  // Still until pressed: the one playing decoder is the player's.
  return (
    <section className="cv-now" aria-label={t('The canvas now')}>
      <video key={stamp} src={canvasSrc(id, stamp)} muted loop playsInline controls preload="metadata" crossOrigin="use-credentials" aria-label={t('The canvas now')} />
      <div>
        <h3>{t('The canvas now')}</h3>
        <p>{tx(SOURCES[info.source ?? ''] ?? '')} {info.width && info.height ? `${info.width}×${info.height}` : ''}{info.durationMs ? ' · ' + t('{n} s', { n: s(info.durationMs) }) : ''}</p>
        {!!info.loopEndMs && <p>{t('Loops {start} to {end} s.', { start: s(info.loopStartMs ?? 0), end: s(info.loopEndMs) })}</p>}
        <div className="cv-row">{children}</div>
      </div>
    </section>
  )
}

/** The start and length typed, for a video the browser doesn't hold. */
function Times({ range, set, duration }: { range: Range; set: (r: Range) => void; duration: number }) {
  const [start, setStart] = useState(String(range.start))
  const [long, setLong] = useState(String(Math.round((range.end - range.start) * 10) / 10))
  const [error, setError] = useState('')
  const apply = (e: FormEvent) => {
    e.preventDefault()
    const s = parseClock(start), d = Number(long)
    if (s === null) return setError(t('Give the start as seconds, or as minutes:seconds.'))
    if (s >= duration) return setError(t('That start is after the end of the video.'))
    if (!Number.isFinite(d) || d < GEN_MIN_SEC || d > GEN_MAX_SEC) return setError(t('A canvas is {min} to {max} seconds long.', { min: GEN_MIN_SEC, max: GEN_MAX_SEC }))
    setError('')
    set({ start: s, end: Math.min(duration, s + d) })
  }
  return (
    <form className="cv-row" onSubmit={apply}>
      <Field label={t('Start')}><Input value={start} onChange={(e) => setStart(e.target.value)} /></Field>
      <Field label={t('Length in seconds')}><Input value={long} inputMode="decimal" onChange={(e) => setLong(e.target.value)} /></Field>
      <Button type="submit">{t('Use these times')}</Button>
      {error && <p className="error" role="alert">{error}</p>}
    </form>
  )
}

function Sources({ title, simple, canMake, disabled, pick, uploaded }: { title: Item; simple: boolean; canMake: boolean; disabled: boolean; pick: (p: Picked) => void; uploaded: () => void }) {
  const { http } = useSession()
  const [error, setError] = useState('')
  const [sending, setSending] = useState(false)
  const [q, setQ] = useState('')
  const [found, setFound] = useState<Item[] | null>(null)
  const [suggested, setSuggested] = useState<Item[]>([])
  // A song's own music videos, tied or thought to be its, are offered first.
  useEffect(() => {
    if (!canMake || title.kind !== 'track') return
    let on = true
    getMusicLinks(http, title.id)
      .then((l) => Promise.all([...new Set([...l.tied, ...l.suggested].map((x) => x.videoId))].slice(0, 8).map((id) => getItem(http, id))))
      .then((items) => { if (on) setSuggested(items) }, () => {})
    return () => { on = false }
  }, [http, title.id, title.kind, canMake])
  useEffect(() => {
    if (!canMake) return
    let on = true
    listItems(http, { kind: 'video', limit: 24, search: title.title }).then((p) => { if (on) setFound(p.items) }, () => {})
    return () => { on = false }
  }, [http, title.title, canMake])
  const search = (e: FormEvent) => {
    e.preventDefault()
    listItems(http, { kind: 'video', limit: 24, search: q.trim() }).then((p) => setFound(p.items), (x) => setError(why(x)))
  }
  const file = (f: File | undefined) => {
    if (!f) return
    setError('')
    if (f.size > MAX_CLIP) return setError(t('That video is over 512 MB.'))
    const url = URL.createObjectURL(f)
    const v = document.createElement('video')
    v.preload = 'metadata'
    v.onloadedmetadata = () => pick({ kind: 'device', file: f, url, duration: v.duration })
    v.onerror = () => { URL.revokeObjectURL(url); setError(t('This browser can’t read that video.')) }
    v.src = url
  }
  const own = async (f: File | undefined) => {
    if (!f) return
    setError('')
    if (f.size > MAX_UPLOAD) return setError(t('A canvas of your own is at most 30 MB.'))
    setSending(true)
    try { await uploadCanvas(http, title.id, f, 'application/octet-stream'); uploaded() } catch (x) { setError(why(x)) }
    setSending(false)
  }
  return (
    <>
      {canMake && <section className="cv-drop" aria-label={t('From a video on this device')} onDragOver={(e) => e.preventDefault()} onDrop={(e) => { e.preventDefault(); if (!disabled) file(e.dataTransfer.files[0]) }}>
        <h3>{t('From a video on this device')}</h3>
        <div className="cv-choose"><span>{t('Drop or choose a video (MP4, MOV or WebM, up to 512 MB)')}</span><Button disabled={disabled} onClick={(e) => (e.currentTarget.nextElementSibling as HTMLInputElement).click()}>{t('Choose a video')}</Button><input type="file" hidden aria-label={t('Drop or choose a video (MP4, MOV or WebM, up to 512 MB)')} accept="video/mp4,video/quicktime,video/webm" disabled={disabled} onChange={(e) => { file(e.target.files?.[0]); e.target.value = '' }} /></div>
      </section>}
      {simple && suggested.slice(0, 1).map((v) => <Button key={v.id} disabled={disabled} onClick={() => pick({ kind: 'server', item: v })}>{t('Use its music video')}</Button>)}
      {canMake && title.kind !== 'track' && <Button disabled={disabled} onClick={() => pick({ kind: 'self' })}>{t('Cut from this title’s own video')}</Button>}
      {canMake && !simple && <section aria-label={t('From a video on the server')}>
        <h3>{t('From a video on the server')}</h3>
        {!!suggested.length && <><h4>{t('This song’s music videos')}</h4>
          <ul className="cv-list">{suggested.map((v) => <li key={v.id}><Button variant="ghost" disabled={disabled} onClick={() => pick({ kind: 'server', item: v })}><bdi>{v.title}</bdi></Button></li>)}</ul></>}
        <form className="cv-row" onSubmit={search}>
          <Field label={t('Search videos')}><Input value={q} onChange={(e) => setQ(e.target.value)} /></Field>
          <Button type="submit">{t('Search')}</Button>
        </form>
        {found && (found.length ? <ul className="cv-list">{found.map((v) => <li key={v.id}><Button variant="ghost" disabled={disabled} onClick={() => pick({ kind: 'server', item: v })}><bdi>{v.title}</bdi></Button></li>)}</ul>
          : <p role="status">{t('Nothing was found.')}</p>)}
      </section>}
      {!simple && <section aria-label={t('A canvas of your own')}>
        <h3>{t('A canvas of your own')}</h3>
        <div className="cv-choose"><span>{t('An MP4 or WebM of at most 30 MB and 60 seconds, used as it is')}</span><Button disabled={disabled || sending} onClick={(e) => (e.currentTarget.nextElementSibling as HTMLInputElement).click()}>{t('Choose a video')}</Button><input type="file" hidden aria-label={t('An MP4 or WebM of at most 30 MB and 60 seconds, used as it is')} accept="video/mp4,video/webm" disabled={disabled || sending} onChange={(e) => { void own(e.target.files?.[0]); e.target.value = '' }} /></div>
        {sending && <p role="status">{t('Sending the clip…')}</p>}
      </section>}
      {error && <p className="error" role="alert">{error}</p>}
    </>
  )
}

/** The studio over a page or the player. On a phone it says to use a computer; TV mode has its own note. */
export function CanvasManager({ itemId, close }: { itemId: string; close: () => void }) {
  const small = useMedia('(max-width: 700px), (pointer: coarse)')
  return (
    <Dialog title={t('Add a moving cover')} onClose={close} size="wide">
      <TvPart id="music.canvas-studio">{small ? <p>{t('Use a computer to make or change a canvas.')}</p> : <CanvasStudio itemId={itemId} />}</TvPart>
    </Dialog>
  )
}

/** /canvas/:item, for administrators. */
export function CanvasStudioPage() {
  const { item = '' } = useParams()
  const me = useMe()
  const small = useMedia('(max-width: 700px), (pointer: coarse)')
  if (me.role !== 'admin') return <p role="alert">{t('Only an administrator can change a canvas.')}</p>
  return (
    <>
      <div className="cv-page">
        <PageHead title={t('Canvas studio')} />
        <TvPart id="music.canvas-studio">{small ? <p>{t('Use a computer to make or change a canvas.')}</p> : <CanvasStudio key={item} itemId={item} />}</TvPart>
      </div>
    </>
  )
}
