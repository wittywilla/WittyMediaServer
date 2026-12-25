// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Choosing a title's poster, backdrop, banner or logo (WEB-656, 664): what the sources have, a file of your own, an
// address, a frame from the video or a poster made of words; or taking the picture away, or going back to the source's.
// Nothing changes until Apply, which can be undone.

import { useEffect, useRef, useState, type FormEvent } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Tabs } from '../../ui/Choice'
import { Field, Input } from '../../ui/Field'
import { Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import {
  editTitle, getItem, getItemFrame, getTitleEditor, grabTitleFrame, listTitleArtwork, makeTitlePoster, revertTitleField, stageTitleArt,
  type ArtChoices, type EditorResult, type TitleEditor,
} from '../api/client.generated'
import { useReload } from '../forms'
import { useSession } from '../session'
import { Spinner, Tick } from '../ui/parts'
import { why } from '../words'
import { clock } from '../player/media'
import { useFrame } from '../player/useFrame'
import { AdminOnly, picture, undoBatches, useTitleTarget, Waiting, type Title, type TitleProps } from './common'
import { ART_KINDS, isArtField } from './rules.ts'
import { Note } from './Note'

// series: one of several titles taken one after another. close stops the run, next goes to the one after.
type Props = TitleProps & { start?: string; series?: { at: number; of: number; next: () => void } }

const kindName = (kind: string) => (kind === 'poster' ? t('Poster') : kind === 'backdrop' ? t('Backdrop') : kind === 'banner' ? t('Banner') : t('Title logo'))
const TYPES = ['image/png', 'image/jpeg', 'image/gif', 'image/webp'] as const

export function ArtworkPicker(props: Props) {
  return <AdminOnly heading={t('Change artwork')} close={props.close}><Loaded {...props} /></AdminOnly>
}

function Loaded(props: Props) {
  const target = useTitleTarget(props.itemId)
  if (!target.title) return <Waiting heading={t('Change artwork')} failed={target.failed} retry={target.retry} close={props.close} />
  return <Editor {...props} title={target.title} />
}

function Editor(props: Props & { title: Title }) {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => getTitleEditor(http, props.title.target, props.title.id))
  if (!value) return <Waiting heading={t('Change artwork')} failed={failed} retry={reload} close={props.close} />
  return <Picker {...props} ed={value} />
}

function Picker({ title, ed, start, close, onChanged, series }: Props & { title: Title; ed: TitleEditor }) {
  const { http } = useSession()
  const kinds = ED_ORDER(ed)
  const [kind, setKind] = useState(start && kinds.includes(start) ? start : kinds[0] ?? 'poster')
  const [found, setFound] = useState<Record<string, ArtChoices>>({})
  // Brought in by hand, per kind, shown first.
  const [own, setOwn] = useState<Record<string, { url: string; sourceLabel: string }[]>>({})
  const [chosen, setChosen] = useState<Record<string, string>>({})
  const [address, setAddress] = useState('')
  const [words, setWords] = useState(ed.fields.find((f) => f.name === 'title')?.value || ed.name)
  const [line, setLine] = useState(ed.fields.find((f) => f.name === 'year')?.value ?? '')
  const [overFrame, setOverFrame] = useState(false)
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  const file = useRef<HTMLInputElement>(null)
  const field = ed.fields.find((f) => f.name === kind)
  const now = field?.value ?? ''
  const picked = chosen[kind] ?? now

  useEffect(() => {
    if (found[kind]) return
    let live = true
    listTitleArtwork(http, title.target, title.id, { kind }).then(
      (r) => { if (live) setFound((f) => ({ ...f, [kind]: r })) },
      (e) => { if (live) setFound((f) => ({ ...f, [kind]: { candidates: [], warnings: [why(e)] } })) },
    )
    return () => { live = false }
  }, [http, title, kind, found])

  const list = [...(own[kind] ?? []), ...(found[kind]?.candidates ?? [])].filter((c, i, all) => c.url && all.findIndex((o) => o.url === c.url) === i)
  const changes = Object.entries(chosen).filter(([k, url]) => url !== (ed.fields.find((f) => f.name === k)?.value ?? ''))

  const run = async (what: () => Promise<void>) => {
    setBusy(true); setErr('')
    try { await what() } catch (e) { setErr(why(e)) } finally { setBusy(false) }
  }
  const bring = (url: string, sourceLabel: string) => {
    setOwn((o) => ({ ...o, [kind]: [{ url, sourceLabel }, ...(o[kind] ?? []).filter((x) => x.url !== url)] }))
    setChosen((c) => ({ ...c, [kind]: url }))
  }
  const upload = (f: File) => run(async () => {
    const type = TYPES.find((x) => x === f.type)
    if (!type) throw new Error('type')
    bring((await stageTitleArt(http, title.target, title.id, kind, f, type)).url, t('Your file'))
  })
  const frame = () => run(async () => bring((await grabTitleFrame(http, title.target, title.id)).url, t('A frame from the video')))
  const frameAt = (at: number) => run(async () => {
    const picture = await (await getItemFrame(http, title.id, { at, width: 1920 }, { headers: { Accept: 'image/jpeg' } })).blob()
    bring((await stageTitleArt(http, title.target, title.id, kind, picture, 'image/jpeg')).url, t('A frame from the video'))
  })
  const make = (e: FormEvent) => {
    e.preventDefault()
    void run(async () => bring((await makeTitlePoster(http, title.target, title.id, { title: words.trim(), line: line.trim(), frame: overFrame })).url, t('Made from its title')))
  }
  const paste = (e: FormEvent) => {
    e.preventDefault()
    const url = address.trim()
    if (!/^(https?:\/\/\S+|\/\S.*|[a-zA-Z]:\\.+|\\\\.+)$/.test(url)) { setErr(t('That isn’t a picture’s address. It starts with https://, or is a file in one of your libraries.')); return }
    bring(url, t('From an address')); setAddress(''); setErr('')
  }
  const done = (r: EditorResult, said: string) => {
    onChanged?.()
    toast(said, { action: { label: t('Undo'), run: () => void undoBatches(http, r.batch, onChanged) }, ms: 10_000, now: true })
    ;(series?.next ?? close)()
  }
  const apply = () => run(async () => done(await editTitle(http, title.target, title.id, { fields: changes.map(([name, value]) => ({ name, value })) }), t('Artwork changed.')))
  const remove = () => run(async () => done(await editTitle(http, title.target, title.id, { fields: [{ name: kind, value: '' }] }), t('Picture taken away.')))
  const revert = () => run(async () => done(await revertTitleField(http, title.target, title.id, { field: kind }), t('The source’s picture is back.')))

  return (
    <Dialog title={t('Artwork for {name}', { name: ed.name })} size="wide" onClose={close}
      description={series ? t('Title {at} of {total}', { at: series.at, total: series.of }) : undefined}
      actions={<>
        <Button variant="ghost" onClick={close}>{series ? t('Stop') : t('Cancel')}</Button>
        {series && <Button variant="ghost" onClick={series.next}>{t('Skip')}</Button>}
        <Button variant="primary" busy={busy} disabled={!changes.length} onClick={() => void apply()}>{t('Apply')}</Button>
      </>}>
      <div className="te-stack">
        {kinds.length > 1 && <Tabs label={t('Kind of picture')} value={kind} onChange={(k) => { setKind(k); setErr('') }} items={kinds.map((k) => ({ value: k, label: kindName(k) }))} />}
        {found[kind]?.warnings.map((w) => <p key={w} className="muted">{w}</p>)}
        {!found[kind] ? <Spinner /> : list.length === 0 ? <p className="muted">{t('No pictures were found for this. Bring your own below.')}</p> : (
          <ul className="te-grid" aria-label={t('{kind} choices', { kind: kindName(kind) })}>
            {list.map((c, i) => (
              <li key={c.url}>
                <button type="button" aria-pressed={c.url === picked} onClick={() => setChosen((x) => ({ ...x, [kind]: c.url }))}
                  aria-label={t('{kind} {n} of {total}, from {source}', { kind: kindName(kind), n: i + 1, total: list.length, source: c.sourceLabel })}>
                  <img src={picture(c.url)} alt="" loading="lazy" />
                  <span className="muted">{c.url === now ? t('In use') : c.sourceLabel}</span>
                </button>
              </li>
            ))}
          </ul>
        )}
        <div className="te-row" role="group" aria-label={t('Bring your own')}>
          <Button size="sm" disabled={busy} onClick={() => file.current?.click()}>{t('Upload a file')}</Button>
          <input ref={file} type="file" hidden accept={TYPES.join(',')} aria-label={t('Upload a picture')}
            onChange={(e) => { const f = e.target.files?.[0]; e.target.value = ''; if (!f) return; if (!TYPES.some((x) => x === f.type) || f.size > 20 * 1024 * 1024) setErr(t('Choose a PNG, JPEG, GIF or WebP picture of at most 20 MB.')); else void upload(f) }} />
          {title.target === 'item' && (kind === 'poster' || kind === 'backdrop') && <Button size="sm" disabled={busy} onClick={() => void frame()}>{t('Use a frame from the video')}</Button>}
          {now && <Button size="sm" variant="ghost" disabled={busy} onClick={() => void remove()}>{t('Remove the picture')}</Button>}
          {field?.canRevert && <Button size="sm" variant="ghost" disabled={busy} onClick={() => void revert()}>{t('Back to the source’s picture')}</Button>}
        </div>
        {title.target === 'item' && (kind === 'poster' || kind === 'backdrop') && <FramePick itemId={title.id} busy={busy} use={(at) => void frameAt(at)} />}
        <form className="te-row" onSubmit={paste}>
          <Input aria-label={t('A picture’s address')} placeholder={t('Or paste a picture’s address')} value={address} onChange={(e) => setAddress(e.target.value)} />
          <Button size="sm" type="submit" disabled={!address.trim()}>{t('Preview')}</Button>
        </form>
        {kind === 'poster' && (
          <details>
            <summary>{t('Make a title poster')}</summary>
            <form className="te-stack" onSubmit={make}>
              <Field label={t('Words')}><Input value={words} maxLength={120} onChange={(e) => setWords(e.target.value)} /></Field>
              <Field label={t('Second line')}><Input value={line} maxLength={60} onChange={(e) => setLine(e.target.value)} /></Field>
              {title.target === 'item' && <Tick checked={overFrame} onChange={setOverFrame} title={t('Over a frame from the video')} />}
              <div className="te-row"><Button size="sm" type="submit" disabled={busy || !words.trim()}>{t('Preview it')}</Button></div>
            </form>
          </details>
        )}
        {err && <p className="error" role="alert">{err}</p>}
        <Note kind="webResults" />
      </div>
    </Dialog>
  )
}

// A moment of the video chosen by hand, seen before it is taken.
function FramePick({ itemId, busy, use }: { itemId: string; busy: boolean; use: (at: number) => void }) {
  const { http } = useSession()
  const [open, setOpen] = useState(false)
  const [length, setLength] = useState(0)
  const [at, setAt] = useState<number | null>(null)
  useEffect(() => {
    if (!open || length) return
    let on = true
    getItem(http, itemId).then((i) => { const s = Math.floor((i.runtimeMs ?? 0) / 1000); if (on && s > 0) { setLength(s); setAt(Math.round(s / 10)) } }, () => {})
    return () => { on = false }
  }, [http, itemId, open, length])
  const frame = useFrame(http, open ? itemId : null, at, 640)
  return (
    <details onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>{t('Choose a frame yourself')}</summary>
      {frame.missing ? <p className="muted" role="status">{t('No picture can be taken from this video.')}</p> : at !== null && (
        <div className="te-stack">
          <Field label={t('Moment in the video')} hint={clock(at)}><Input type="range" min={0} max={length} step={1} value={at} aria-valuetext={clock(at)} onChange={(e) => setAt(Number(e.target.value))} /></Field>
          {frame.url ? <img src={frame.url} alt={t('The picture at {time}', { time: clock(at) })} style={{ maxInlineSize: '100%', maxBlockSize: '14rem' }} /> : <Spinner />}
          <div className="te-row"><Button size="sm" disabled={busy || !frame.url} onClick={() => use(at)}>{t('Use this frame')}</Button></div>
        </div>
      )}
    </details>
  )
}

const ED_ORDER = (ed: TitleEditor): string[] => ed.fields.filter((f) => isArtField(f.name)).map((f) => f.name).sort((a, b) => ART_KINDS.indexOf(a) - ART_KINDS.indexOf(b))
