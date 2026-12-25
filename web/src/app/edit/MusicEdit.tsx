// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The details and the picture of a song, several songs, an album or an artist. Only what is changed is sent; a field the
// songs don't share says Mixed and stays as it is on each until something is typed. The music files are never touched:
// the server keeps what is typed here, and each field can be put back to what the file says.

import { useEffect, useRef, useState, type FormEvent, type KeyboardEvent, type ReactNode } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import { t, tn } from '../../i18n'
import { IconRefresh } from '../../icons'
import { asOfNow, picturesChanged } from '../../sdui/host'
import { Button } from '../../ui/Button'
import { Field, Input } from '../../ui/Field'
import { ask, Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import {
  editMusicDetails, getMusicDetails, listMusicSongs, stageMusicPicture,
  type MusicDetails, type MusicEdited, type MusicField, type MusicSong,
} from '../api/client.generated'
import { BASE } from '../api/http'
import { useReload } from '../forms'
import { useSession } from '../session'
import { LoadFailed, Spinner, Tick } from '../ui/parts'
import { why } from '../words'
import { AdminOnly, picture, Tokens, undoBatches, Waiting } from './common'
import { Frame } from './Frame'
import {
  EMPTY, empty, leaveAlone, MOST_SONGS, movedTo, musicEdit, musicProblem, nothingToSave, putBack, shown, typeIn,
  type Draft, type MusicKind,
} from './musicRules.ts'
import { joinOf, listOf } from './rules.ts'
import './edit.css'

const TYPES = ['image/png', 'image/jpeg', 'image/gif', 'image/webp'] as const

type Props = {
  kind: MusicKind
  ids: string[]
  /** Only one part of it, inside a song's editor. */
  part?: 'details' | 'pictures'
  close: () => void
  onChanged?: () => void
  /** Set by the list of songs this was opened from: back to it, and what was saved. */
  back?: () => void
}

const heading = (kind: MusicKind, many: number) => (many > 1 ? tn('Edit {count} song', 'Edit {count} songs', many) : kind === 'album' ? t('Edit album') : kind === 'artist' ? t('Edit artist') : t('Edit song'))

export function MusicEdit(props: Props) {
  return <AdminOnly heading={heading(props.kind, props.ids.length)} close={props.close}><Loaded {...props} /></AdminOnly>
}

function Loaded(props: Props) {
  const { http } = useSession()
  const { kind, ids } = props
  const { value, failed, reload } = useReload(() => getMusicDetails(http, kind, { ids: ids.join(',') }))
  if (value) return <Form {...props} d={value} />
  // Inside a song's editor there is a dialog already.
  if (props.part) return failed ? <LoadFailed what={t('Details')} why={why(failed)} retry={reload} /> : <Spinner />
  return <Waiting heading={heading(kind, ids.length)} failed={failed} retry={reload} close={props.close} />
}

const label = (kind: MusicKind, name: string): string => {
  switch (name) {
    case 'title': return kind === 'song' ? t('Title') : t('Name')
    case 'sortTitle': return t('Sorted as')
    case 'artist': return t('Artist')
    case 'albumArtist': return t('Album artist')
    case 'album': return t('Album')
    case 'track': return t('Track number')
    case 'disc': return t('Disc number')
    case 'year': return t('Year')
    case 'genres': return t('Genres')
    case 'composer': return t('Composer')
    default: return name
  }
}

const help = (kind: MusicKind, name: string): string | undefined => {
  if (name === 'genres') return t('Type one and press Enter. With several, do the same for each.')
  if (name === 'albumArtist') return t('Who the album is by. Songs with the same album and album artist are one album.')
  if (name === 'sortTitle') return t('Where it goes in lists by name.')
  if (name === 'artist') return kind === 'album' ? t('Who performs the songs. With several, put ; between them.') : t('Who performs it. With several, put ; between them.')
  if (name === 'title' && kind !== 'song') return kind === 'album' ? t('With the name of another album by the same artist, the two become one.') : t('With the name of another artist, the two become one.')
  return undefined
}

const problemWords = (p: ReturnType<typeof musicProblem>) => (p === 'name' ? t('A name is needed.') : p === 'year' ? t('A year has four digits.') : p === 'number' ? t('Type a whole number.') : undefined)

function Form({ kind, ids, part, d, close, onChanged, back }: Props & { d: MusicDetails }) {
  const { http } = useSession()
  const navigate = useNavigate()
  const here = useLocation()
  const [draft, setDraft] = useState<Draft>(EMPTY)
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  const edit = musicEdit(ids, d.fields, draft)
  const dirty = !nothingToSave(edit)
  const problems = Object.fromEntries(d.fields.flatMap((f) => {
    const now = shown(f, draft)
    const p = now.changed && !draft.back.includes(f.name) ? musicProblem(f.name, now.value) : null
    return p ? [[f.name, problemWords(p)]] : []
  }))
  const blocked = Object.keys(problems).length > 0

  const saved = (r: MusicEdited) => {
    // A renamed album or artist is at another address: go there, and back again when it is undone.
    const to = movedTo(kind, r, here)
    const pictured = !!draft.picture || draft.back.includes('picture')
    if (pictured) picturesChanged()
    close()
    if (to) void navigate(to, { replace: true })
    else onChanged?.()
    const undone = () => {
      if (pictured) picturesChanged()
      if (to && window.location.href.endsWith(to)) void navigate(here.pathname + here.search, { replace: true })
      else onChanged?.()
    }
    toast(r.songs > 1 ? tn('{count} song changed', '{count} songs changed', r.songs) : t('Saved'), { action: { label: t('Undo'), run: () => void undoBatches(http, r.batch, undone) } })
  }
  const save = async () => {
    if (busy || !dirty || blocked) return
    setBusy(true); setErr('')
    try { saved(await editMusicDetails(http, kind, edit)) } catch (e) { setErr(why(e)); setBusy(false) }
  }
  const leave = async (go: () => void) => {
    if (!dirty || await ask({ title: t('Discard your changes?'), body: t('You have changes that aren’t saved.'), confirm: t('Discard them'), cancel: t('Keep editing'), danger: true })) go()
  }
  const keys = (e: KeyboardEvent) => { if ((e.ctrlKey || e.metaKey) && (e.key === 's' || e.key === 'Enter')) { e.preventDefault(); void save() } }

  const many = ids.length > 1
  const reach = kind !== 'song' ? tn('This changes {count} song.', 'This changes all {count} songs.', d.songs) : many ? t('Only what you change here changes. The rest stays as it is on each song.') : ''
  return (
    <Frame title={heading(kind, ids.length)} description={d.name ? <bdi>{kind === 'artist' || !d.artist ? d.name : t('{title} by {artist}', { title: d.name, artist: d.artist })}</bdi> : undefined} size="wide" onClose={() => void leave(close)}
      actions={<>
        <Button variant="ghost" onClick={() => void leave(back ?? close)}>{back ? t('Back') : t('Cancel')}</Button>
        <Button variant="primary" busy={busy} disabled={!dirty || blocked} onClick={() => void save()}>{t('Save')}</Button>
      </>}>
      <div className="te-stack" onKeyDown={keys}>
        {part !== 'pictures' && (
          <section className="te-section" aria-label={t('Details')}>
            {!part && <h3>{t('Details')}</h3>}
            <p className="muted">{reach && reach + ' '}{t('The music files stay as they are, and scans keep what you type.')}</p>
            <div className="me-fields">
              {d.fields.map((f) => <Detail key={f.name} kind={kind} f={f} draft={draft} setDraft={setDraft} error={problems[f.name]} />)}
            </div>
          </section>
        )}
        {part !== 'details' && <Pictures kind={kind} many={many} d={d} draft={draft} setDraft={setDraft} titled={!part} />}
        {err && <p className="error" role="alert">{err}</p>}
      </div>
    </Frame>
  )
}

type Drafted = { draft: Draft; setDraft: (change: (d: Draft) => Draft) => void }

function Detail({ kind, f, draft, setDraft, error }: Drafted & { kind: MusicKind; f: MusicField; error: ReactNode }) {
  const now = shown(f, draft)
  const name = label(kind, f.name)
  const isBack = draft.back.includes(f.name)
  const says = isBack ? t('Goes back to what the file says.')
    : draft.emptied.includes(f.name) ? t('Will be empty on every song.')
      : now.changed ? t('Not saved yet')
        : f.mixed ? t('The songs differ. What you type here goes on all of them.')
          : f.yours ? t('You typed this') : help(kind, f.name)
  const put = (value: string) => setDraft((x) => typeIn(x, f.name, value))
  const hint = now.mixed ? t('Mixed') : undefined
  const narrow = ['track', 'disc', 'year'].includes(f.name)
  return (
    <div className={'te-field' + (narrow ? ' me-short' : '')}>
      <Field label={name} hint={says} error={error}>
        {f.name === 'genres'
          ? <Tokens value={listOf(now.value)} onChange={(v) => put(joinOf(v))} label={now.mixed ? t('{field}, mixed', { field: name }) : name} placeholder={hint} />
          : <Input dir="auto" value={now.value} placeholder={hint} maxLength={narrow ? 4 : 500} inputMode={narrow ? 'numeric' : undefined} onChange={(e) => put(e.target.value)} />}
      </Field>
      <div className="te-tools">
        {now.changed ? <Button size="sm" variant="ghost" onClick={() => setDraft((x) => leaveAlone(x, f.name))} aria-label={t('Leave {field} as it was', { field: name })}>{t('Leave it')}</Button> : <>
          {f.yours && <Button size="sm" variant="ghost" icon={<IconRefresh size={14} />} onClick={() => setDraft((x) => putBack(x, f.name))} aria-label={t('Put {field} back to what the file says', { field: name })}>{t('Put back')}</Button>}
          {f.mixed && f.name !== 'albumArtist' && <Button size="sm" variant="ghost" onClick={() => setDraft((x) => empty(x, f.name))} aria-label={t('Empty {field} on every song', { field: name })}>{t('Empty all')}</Button>}
        </>}
      </div>
    </div>
  )
}

function Pictures({ kind, many, d, draft, setDraft, titled }: Drafted & { kind: MusicKind; many: boolean; d: MusicDetails; titled: boolean }) {
  const { http } = useSession()
  const file = useRef<HTMLInputElement>(null)
  const [address, setAddress] = useState('')
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  const [broken, setBroken] = useState(false)
  const [over, setOver] = useState(false)
  const name = kind === 'artist' ? t('Artist picture') : kind === 'album' ? t('Album cover') : t('Song picture')
  const isBack = draft.back.includes('picture')
  const src = draft.picture ? picture(draft.picture) : !isBack && d.picture ? asOfNow(BASE.replace(/\/api\/v2$/, '') + d.picture) : ''
  useEffect(() => setBroken(false), [src])
  const choose = (url: string) => { setDraft((x) => ({ ...x, picture: url, back: x.back.filter((n) => n !== 'picture') })); setErr('') }
  const upload = async (f: File) => {
    const type = TYPES.find((x) => x === f.type)
    if (!type || f.size > 20 * 1024 * 1024) { setErr(t('Choose a PNG, JPEG, GIF or WebP picture of at most 20 MB.')); return }
    setBusy(true); setErr('')
    try { choose((await stageMusicPicture(http, f, type)).url) } catch (e) { setErr(why(e)) } finally { setBusy(false) }
  }
  const paste = (e: FormEvent) => {
    e.preventDefault()
    const url = address.trim()
    if (!/^(https?:\/\/\S+|\/\S.*|[a-zA-Z]:\\.+|\\\\.+)$/.test(url)) { setErr(t('That isn’t a picture’s address. It starts with https://, or is a file in one of your libraries.')); return }
    choose(url); setAddress('')
  }
  const says = isBack ? t('Goes back to the picture it had.') : draft.picture ? (broken ? '' : t('Not saved yet')) : d.pictureYours ? t('You chose this picture') : !d.picture && many ? t('The songs differ, or have no picture.') : ''
  const songs = kind === 'song' ? t('This picture is only for what you chose here. The album’s cover is changed on the album.') : ''
  return (
    <section className="te-section" aria-label={name}>
      {titled && <h3>{name}</h3>}
      {songs && <p className="muted">{songs}</p>}
      <div className="me-picture">
        <div className={'me-art' + (kind === 'artist' ? ' round' : '') + (over ? ' over' : '')}
          onDragOver={(e) => { if (e.dataTransfer.types.includes('Files')) { e.preventDefault(); setOver(true) } }}
          onDragLeave={() => setOver(false)}
          onDrop={(e) => { e.preventDefault(); setOver(false); const f = e.dataTransfer.files[0]; if (f && !busy) void upload(f) }}>
          {src && !broken ? <img src={src} alt={draft.picture ? t('The new picture') : t('The picture now')} onError={() => setBroken(true)} /> : <span className="muted">{isBack ? '' : t('No picture. Drop one here.')}</span>}
        </div>
        <div className="te-stack te-grow">
          {says && <p className="muted" role="status">{says}</p>}
          {draft.picture && broken && <p className="error" role="alert">{t('That picture can’t be shown. Choose another.')}</p>}
          <div className="te-row">
            <Button size="sm" busy={busy} onClick={() => file.current?.click()}>{t('Upload a file')}</Button>
            <input ref={file} type="file" hidden accept={TYPES.join(',')} aria-label={t('Upload a picture')} onChange={(e) => { const f = e.target.files?.[0]; e.target.value = ''; if (f) void upload(f) }} />
            {draft.picture || isBack ? <Button size="sm" variant="ghost" onClick={() => { setDraft((x) => ({ ...leaveAlone(x, 'picture'), picture: '' })); setErr('') }}>{t('Leave it as it was')}</Button>
              : d.pictureYours && <Button size="sm" variant="ghost" icon={<IconRefresh size={14} />} onClick={() => setDraft((x) => putBack(x, 'picture'))}>{t('Back to the picture it had')}</Button>}
          </div>
          <form className="te-row" onSubmit={paste}>
            <Input aria-label={t('A picture’s address')} placeholder={t('Or paste a picture’s address')} value={address} onChange={(e) => setAddress(e.target.value)} />
            <Button size="sm" type="submit" disabled={!address.trim()}>{t('Preview')}</Button>
          </form>
          {err && <p className="error" role="alert">{err}</p>}
        </div>
      </div>
    </section>
  )
}

const PAGE = 200

/** Songs of an album, an artist or a whole library, ticked to be edited together. */
export function MusicSongs(props: { kind: 'album' | 'artist'; id: string; close: () => void; onChanged?: () => void }) {
  return <AdminOnly heading={t('Edit songs')} close={props.close}><Choose {...props} /></AdminOnly>
}

function Choose({ kind, id, close, onChanged }: { kind: 'album' | 'artist'; id: string; close: () => void; onChanged?: () => void }) {
  const { http } = useSession()
  const [find, setFind] = useState('')
  const [wide, setWide] = useState(false)
  const [songs, setSongs] = useState<MusicSong[] | null>(null)
  const [next, setNext] = useState<string | undefined>()
  const [library, setLibrary] = useState('')
  const [failed, setFailed] = useState<unknown>(null)
  const [n, setN] = useState(0)
  const [chosen, setChosen] = useState<ReadonlySet<string>>(new Set())
  const [editing, setEditing] = useState(false)
  const search = find.trim()
  const asked = useRef(0)
  const read = async (cursor?: string) => {
    const mine = ++asked.current
    const of = wide && library ? { library } : kind === 'album' ? { album: id } : { artist: id }
    try {
      const page = await listMusicSongs(http, { ...of, limit: PAGE, ...(search ? { search } : {}), ...(cursor ? { cursor } : {}) })
      if (mine !== asked.current) return
      setSongs((was) => (cursor && was ? [...was, ...page.items] : page.items)); setNext(page.nextCursor); setFailed(null)
    } catch (e) { if (mine === asked.current) setFailed(e) }
  }
  useEffect(() => {
    let live = true
    getMusicDetails(http, kind, { ids: id }).then((d) => { if (live) setLibrary(d.libraryId) }, () => { /* only its own songs are offered */ })
    return () => { live = false }
  }, [http, kind, id])
  useEffect(() => {
    // Asked a moment after the typing stops.
    const wait = setTimeout(() => void read(), search ? 250 : 0)
    return () => { clearTimeout(wait); asked.current++ }
  }, [search, wide, n]) // eslint-disable-line react-hooks/exhaustive-deps
  if (editing) return <MusicEdit kind="song" ids={[...chosen]} close={close} back={() => setEditing(false)} onChanged={onChanged} />
  const list = songs ?? []
  const all = list.length > 0 && list.every((s) => chosen.has(s.id))
  const flip = (which: MusicSong[], on: boolean) => setChosen((was) => {
    const out = new Set(was)
    for (const s of which) { if (!on) out.delete(s.id); else if (out.size < MOST_SONGS) out.add(s.id) }
    return out
  })
  return (
    <Dialog title={t('Choose songs to edit together')} size="wide" onClose={close}
      actions={<><Button variant="ghost" onClick={close}>{t('Cancel')}</Button>
        <Button variant="primary" disabled={!chosen.size} onClick={() => setEditing(true)}>{chosen.size ? tn('Edit {count} song', 'Edit {count} songs', chosen.size) : t('Edit together')}</Button></>}>
      <div className="te-stack">
        <Input type="search" aria-label={t('Find a song')} placeholder={t('Find a song')} value={find} onChange={(e) => setFind(e.target.value)} />
        {library && <Tick checked={wide} onChange={setWide} title={t('Look in the whole library')} />}
        {!songs ? (failed ? <LoadFailed what={t('Songs')} why={why(failed)} retry={() => setN(n + 1)} /> : <Spinner />) : list.length === 0 ? <p className="muted" role="status">{t('No songs found.')}</p> : <>
          <Tick checked={all} onChange={(on) => flip(list, on)} title={t('All shown')} />
          <ul className="te-list te-pick" aria-label={t('Songs')}>
            {list.map((s) => (
              <li key={s.id}><label className="me-song"><input type="checkbox" checked={chosen.has(s.id)} onChange={(e) => flip([s], e.target.checked)} />
                <span><bdi>{s.title}</bdi><span className="muted">{[s.artist, s.album].filter(Boolean).map((w) => ' · ' + w).join('')}</span></span></label></li>
            ))}
          </ul>
          {next && <div className="te-row"><Button size="sm" onClick={() => void read(next)}>{t('Show more')}</Button></div>}
          <p role="status" className="muted">{tn('{count} song chosen', '{count} songs chosen', chosen.size)}</p>
          {chosen.size >= MOST_SONGS && <p className="muted">{t('At most {count} songs can be changed at once.', { count: MOST_SONGS })}</p>}
        </>}
      </div>
    </Dialog>
  )
}
