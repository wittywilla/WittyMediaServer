// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// /specials/:item, for administrators: a title's special features, and adding them by hand from the server's folders,
// from this device or from the library; and finding them on free sources. A television finds, and says to add on a phone.

import { useRef, useState, type DragEvent } from 'react'
import { Link, useParams } from 'react-router-dom'
import { num, t } from '../../i18n'
import { useTvMode } from '../../tvmode/mode'
import { Button } from '../../ui/Button'
import { Field, Input, Select } from '../../ui/Field'
import { ask, Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import {
  addSpecials, changeSpecial, getItem, guessSpecials, listItems, listSpecialFiles, listSpecials, removeSpecial,
  type FolderListing, type Item, type Special, type SpecialAddition,
} from '../api/client.generated'
import { BASE } from '../api/http.ts'
import { sendFile } from '../api/upload.ts'
import { useReload } from '../forms'
import { useMe, useSession } from '../session'
import { Bar, LoadFailed, PageHead, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import { FindSpecials } from './FindSpecials'
import './specials.css'

const KINDS = ['trailer', 'featurette', 'behind-the-scenes', 'interview', 'deleted-scene', 'commentary', 'short', 'gallery', 'other'] as const
const kindName = (kind: string) => {
  switch (kind) {
    case 'trailer': return t('Trailer')
    case 'featurette': return t('Featurette')
    case 'behind-the-scenes': return t('Behind the scenes')
    case 'interview': return t('Interview')
    case 'deleted-scene': return t('Deleted scene')
    case 'commentary': return t('Commentary')
    case 'short': return t('Short')
    case 'gallery': return t('Gallery')
    default: return t('Other')
  }
}
const kindOptions = () => KINDS.map((value) => ({ value, label: kindName(value) }))
const ACCEPT = 'video/*,audio/*,image/*,.mkv,.m2ts,.ts,.flac'

/** What a special can belong to: the title, and of a series its seasons and their episodes. */
type Target = { id: string; label: string }

export function SpecialsPage() {
  const { item = '' } = useParams()
  const me = useMe()
  const tv = useTvMode()
  if (me.role !== 'admin') return <p role="alert">{t('Only an administrator can add special features.')}</p>
  if (tv) {
    return (
      <div className="sp-page">
        <PageHead title={t('Add special features')} desc={t('Do this on your phone or computer: open this title there.')} />
        <FindSpecials key={item} itemId={item} kindName={kindName} done={() => {}} />
      </div>
    )
  }
  return <Specials key={item} itemId={item} />
}

function Specials({ itemId }: { itemId: string }) {
  const { http } = useSession()
  const about = useReload(async () => {
    const title = await getItem(http, itemId)
    const targets: Target[] = [{ id: title.id, label: title.title }]
    if (title.kind === 'show' || title.kind === 'season') {
      const inside = async (parent: string) => (await listItems(http, { parent, limit: 200 })).items
      const seasons = title.kind === 'show' ? await inside(title.id) : [title]
      for (const season of seasons) {
        const name = season.title || t('Season {number}', { number: season.index ?? 0 })
        if (season.id !== title.id) targets.push({ id: season.id, label: name })
        for (const e of await inside(season.id)) targets.push({ id: e.id, label: `${name} · ${e.index ?? ''}. ${e.title}` })
      }
    }
    return { title, targets }
  })
  const list = useReload(() => listSpecials(http, itemId))
  const back = about.value?.title
  if (!about.value) return about.failed ? <LoadFailed what={t('Special features')} why={why(about.failed)} retry={about.reload} /> : <Spinner />
  const { targets } = about.value
  return (
    <div className="sp-page">
      <PageHead title={t('Special features')} desc={back?.title} actions={<Link className="btn" to={back?.kind === 'show' ? '/show/' + encodeURIComponent(itemId) : '/item/' + encodeURIComponent(itemId)}>{t('Back to the title')}</Link>} />
      <Add itemId={itemId} targets={targets} done={list.reload} />
      <FindSpecials itemId={itemId} kindName={kindName} done={list.reload} />
      <Section id="specials-here" title={t('On this title')}>
        {!list.value ? (list.failed ? <LoadFailed what={t('Special features')} why={why(list.failed)} retry={list.reload} /> : <Spinner />)
          : list.value.specials.length === 0 ? <p className="muted">{t('No special features yet.')}</p>
          : <ul className="sp-rows">{list.value.specials.map((s) => <Row key={s.id} special={s} targets={targets} changed={list.reload} />)}</ul>}
      </Section>
    </div>
  )
}

// What taking one off does, said before it is done.
const undone = (how: string) => {
  switch (how) {
    case 'linked': return t('It becomes a title of its own again. No file is changed.')
    case 'leave': return t('It is taken off this title. The file stays where it is.')
    case 'move': return t('It is taken off this title, and the file goes back where it was.')
    default: return t('It is taken off this title, and the copy on the server is deleted.')
  }
}

function Row({ special, targets, changed }: { special: Special; targets: Target[]; changed: () => void }) {
  const { http } = useSession()
  const [editing, setEditing] = useState(false)
  const [kind, setKind] = useState(special.extraType)
  const [on, setOn] = useState(special.onId)
  const [title, setTitle] = useState(special.title)
  const [busy, setBusy] = useState(false)
  const run = async (work: () => Promise<unknown>, said: string) => {
    setBusy(true)
    try { await work(); toast(said); setEditing(false) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false); changed() }
  }
  const remove = async () => {
    if (!await ask({ title: t('Remove {title}?', { title: special.title }), body: undone(special.how), confirm: t('Remove') })) return
    await run(() => removeSpecial(http, special.id), t('Removed'))
  }
  const found = special.how === 'folder'
  return (
    <li>
      <div className="sp-row">
        <div className="sp-what">
          <b><bdi>{special.title}</bdi></b>
          <span className="muted">{[kindName(special.extraType), special.onTitle, special.runtimeMs ? t('{count} min', { count: Math.max(1, Math.round(special.runtimeMs / 60000)) }) : ''].filter(Boolean).join(' · ')}</span>
          {found && <span className="muted">{t('Found in the title’s own folder. Move or rename the file to change it.')}</span>}
          {special.source && <From special={special} />}
        </div>
        {!found && (
          <div className="sp-actions">
            <Button size="sm" aria-expanded={editing} aria-label={t('{action}: {title}', { action: t('Change'), title: special.title })} onClick={() => setEditing(!editing)}>{t('Change')}</Button>
            <Button size="sm" busy={busy} aria-label={t('{action}: {title}', { action: t('Remove'), title: special.title })} onClick={() => void remove()}>{t('Remove')}</Button>
          </div>
        )}
      </div>
      {editing && (
        <form className="sp-form" onSubmit={(e) => { e.preventDefault(); void run(() => changeSpecial(http, special.id, { onId: on, extraType: kind, title }), t('Saved')) }}>
          <Field label={t('Title')}><Input value={title} maxLength={200} onChange={(e) => setTitle(e.target.value)} /></Field>
          <Field label={t('What it is')}><Select value={kind} options={kindOptions()} onChange={(e) => setKind(e.target.value)} /></Field>
          <Field label={t('Belongs to')}><Select value={on} options={targets.map((x) => ({ value: x.id, label: x.label }))} onChange={(e) => setOn(e.target.value)} /></Field>
          <Button type="submit" variant="primary" busy={busy}>{t('Save')}</Button>
        </form>
      )}
    </li>
  )
}

/** Where a downloaded one came from, its license and who made it. */
function From({ special }: { special: Special }) {
  const source = special.source === 'internet-archive' ? 'Internet Archive' : special.source === 'wikimedia-commons' ? 'Wikimedia Commons' : special.source
  const license = special.license === 'public-domain' ? t('Public domain') : (special.license ?? '').toUpperCase().replace('CC-', 'CC ')
  return (
    <span className="muted">
      {special.credit && <><bdi>{special.credit}</bdi>{' · '}</>}
      {special.licenseUrl ? <a href={special.licenseUrl} target="_blank" rel="noopener noreferrer">{license}</a> : license}
      {' · '}
      {special.pageUrl ? <a href={special.pageUrl} target="_blank" rel="noopener noreferrer">{source}</a> : source}
    </span>
  )
}

/** One file or title about to be added, with what can be corrected. */
type Draft = { key: string; name: string; path?: string; itemId?: string; file?: File; title: string; kind: string; on: string; sent?: number }

const guessed = (name: string) => {
  const n = name.toLowerCase().replace(/[._-]+/g, ' ')
  if (/trailer|teaser/.test(n)) return 'trailer'
  if (/commentary/.test(n)) return 'commentary'
  if (/interview/.test(n)) return 'interview'
  if (/deleted/.test(n)) return 'deleted-scene'
  if (/behind the scenes/.test(n)) return 'behind-the-scenes'
  if (/making of|featurette/.test(n)) return 'featurette'
  return /\.(jpe?g|png|gif|webp|heic)$/i.test(name) ? 'gallery' : 'other'
}

function Add({ itemId, targets, done }: { itemId: string; targets: Target[]; done: () => void }) {
  const { http } = useSession()
  const [drafts, setDrafts] = useState<Draft[]>([])
  const [how, setHow] = useState('leave')
  const [busy, setBusy] = useState(false)
  const [picking, setPicking] = useState<'server' | 'library' | ''>('')
  const [over, setOver] = useState(false)
  const chooser = useRef<HTMLInputElement>(null)
  const count = useRef(0)
  const add = (more: Omit<Draft, 'key'>[]) => setDrafts((d) => [...d, ...more.map((m) => ({ ...m, key: String(++count.current) }))])
  const change = (key: string, what: Partial<Draft>) => setDrafts((d) => d.map((x) => (x.key === key ? { ...x, ...what } : x)))
  const fromDevice = (files: FileList | null) => {
    add(Array.from(files ?? []).map((file) => ({ name: file.name, file, title: file.name.replace(/\.[^.]*$/, '').replace(/[._]+/g, ' '), kind: guessed(file.name), on: itemId })))
  }
  const fromServer = async (paths: string[]) => {
    setPicking('')
    try {
      const { files } = await guessSpecials(http, itemId, { paths })
      if (!files.length) toast(t('No videos, sounds or pictures there.'))
      add(files.map((f) => ({ name: f.name, path: f.path, title: f.title, kind: f.extraType, on: f.onId })))
    } catch (e) {
      toast(why(e), { tone: 'danger' })
    }
  }
  const drop = (e: DragEvent) => {
    e.preventDefault()
    setOver(false)
    fromDevice(e.dataTransfer.files)
  }
  const send = async () => {
    setBusy(true)
    const failed: string[] = []
    const added: string[] = []
    const chosen: SpecialAddition[] = drafts.filter((d) => !d.file).map((d) => ({ path: d.path, itemId: d.itemId, onId: d.on, extraType: d.kind, title: d.title, how }))
    try {
      if (chosen.length) {
        const said = await addSpecials(http, itemId, { files: chosen })
        added.push(...said.added)
        failed.push(...said.failed.map((f) => `${f.name}: ${f.detail}`))
      }
      // One after another, so a phone's connection isn't split.
      for (const d of drafts) {
        if (!d.file) continue
        const query = new URLSearchParams({ name: d.file.name, extraType: d.kind, title: d.title })
        try {
          added.push(await sendFile(`${BASE}/items/${encodeURIComponent(d.on)}/specials/uploads?${query}`, d.file, { progress: (sent) => change(d.key, { sent }) }))
        } catch (e) {
          failed.push(`${d.name}: ${why(e)}`)
        }
      }
      setDrafts([])
    } catch (e) {
      failed.push(why(e))
    } finally {
      setBusy(false)
      done()
    }
    if (added.length) toast(t('Added: {count}', { count: num(added.length) }))
    for (const f of failed) toast(f, { tone: 'danger' })
  }
  return (
    <Section id="specials-add" title={t('Add')}>
      <div className={'sp-drop' + (over ? ' over' : '')} onDragOver={(e) => { e.preventDefault(); setOver(true) }} onDragLeave={() => setOver(false)} onDrop={drop}>
        <p>{t('Drop files here, or choose where they come from.')}</p>
        <div className="sp-actions">
          <Button variant="primary" onClick={() => chooser.current?.click()}>{t('From this device')}</Button>
          <Button onClick={() => setPicking('server')}>{t('From the server')}</Button>
          <Button onClick={() => setPicking('library')}>{t('From the library')}</Button>
        </div>
        <input ref={chooser} type="file" multiple accept={ACCEPT} hidden onChange={(e) => { fromDevice(e.target.files); e.target.value = '' }} />
      </div>
      {drafts.length > 0 && (
        <form className="sp-drafts" onSubmit={(e) => { e.preventDefault(); void send() }}>
          <p role="status">{t('Check each one before adding it.')}</p>
          <ul className="sp-rows">
            {drafts.map((d) => (
              <li key={d.key}>
                <bdi className="sp-name">{d.name}</bdi>
                <div className="sp-form">
                  <Field label={t('Title')}><Input value={d.title} maxLength={200} onChange={(e) => change(d.key, { title: e.target.value })} /></Field>
                  <Field label={t('What it is')}><Select value={d.kind} options={kindOptions()} onChange={(e) => change(d.key, { kind: e.target.value })} /></Field>
                  <Field label={t('Belongs to')}><Select value={d.on} options={targets.map((x) => ({ value: x.id, label: x.label }))} onChange={(e) => change(d.key, { on: e.target.value })} /></Field>
                  <Button size="sm" disabled={busy} aria-label={t('{action}: {title}', { action: t('Leave out'), title: d.name })} onClick={() => setDrafts((all) => all.filter((x) => x.key !== d.key))}>{t('Leave out')}</Button>
                </div>
                {d.sent !== undefined && <Bar value={d.sent} label={t('Sending {name}', { name: d.name })} />}
              </li>
            ))}
          </ul>
          {drafts.some((d) => d.path) && (
            <Field label={t('Files on the server')} hint={t('A read-only library is never written into.')}>
              <Select value={how} onChange={(e) => setHow(e.target.value)} options={[{ value: 'leave', label: t('Leave them where they are') }, { value: 'copy', label: t('Copy them to the title') }, { value: 'move', label: t('Move them to the title') }]} />
            </Field>
          )}
          <Button type="submit" variant="primary" busy={busy}>{t('Add')}</Button>
        </form>
      )}
      {picking === 'server' && <ServerFiles onPick={(paths) => void fromServer(paths)} onClose={() => setPicking('')} />}
      {picking === 'library' && <FromLibrary onPick={(found) => { setPicking(''); add([{ name: found.title, itemId: found.id, title: found.title, kind: guessed(found.title), on: itemId }]) }} onClose={() => setPicking('')} />}
    </Section>
  )
}

function ServerFiles({ onPick, onClose }: { onPick: (paths: string[]) => void; onClose: () => void }) {
  const { http } = useSession()
  const [at, setAt] = useState('')
  const [chosen, setChosen] = useState<string[]>([])
  const listing = useReloadAt<FolderListing>(at, () => listSpecialFiles(http, at ? { path: at } : undefined))
  const value = listing.value
  const rows = !value ? [] : value.path ? value.entries : value.places.map((p) => ({ ...p, dir: true }))
  return (
    <Dialog title={t('Choose files or a folder')} size="md" onClose={onClose} description={t('On the server’s computer.')} actions={<>
      <Button variant="ghost" onClick={onClose}>{t('Cancel')}</Button>
      <Button disabled={!value?.path} onClick={() => value && onPick([value.path])}>{t('Choose this folder')}</Button>
      <Button variant="primary" disabled={!chosen.length} onClick={() => onPick(chosen)}>{t('Choose {count} files', { count: num(chosen.length) })}</Button>
    </>}>
      <p className="mono" role="status">{value?.path ? <bdi>{value.path}</bdi> : t('Where to start')}</p>
      {!!value?.path && <Button size="sm" onClick={() => setAt(value.parent ?? '')}>{value.parent ? t('Up one folder') : t('Where to start')}</Button>}
      {listing.failed ? <LoadFailed what={t('That folder')} why={why(listing.failed)} retry={() => setAt('')} />
        : !value ? <Spinner />
        : rows.length === 0 ? <p className="muted">{t('Nothing to choose here.')}</p>
        : <ul className="sp-files" aria-label={t('Files')}>
          {rows.map((r) => (
            <li key={r.path}>
              {r.dir
                ? <button type="button" className="sp-file" onClick={() => setAt(r.path)}><bdi>{r.name}/</bdi></button>
                : <label className="sp-file"><input type="checkbox" checked={chosen.includes(r.path)} onChange={(e) => setChosen((c) => (e.target.checked ? [...c, r.path] : c.filter((x) => x !== r.path)))} /><bdi>{r.name}</bdi></label>}
            </li>
          ))}
        </ul>}
    </Dialog>
  )
}

// useReload keeps what it loaded; this asks again when the key changes.
function useReloadAt<V>(key: string, load: () => Promise<V>) {
  const [state, setState] = useState<{ key: string; value: V | null; failed: unknown }>({ key: '\0', value: null, failed: null })
  const asked = useRef<string | null>(null)
  if (asked.current !== key) {
    asked.current = key
    void load().then(
      (value) => { if (asked.current === key) setState({ key, value, failed: null }) },
      (failed: unknown) => { if (asked.current === key) setState({ key, value: null, failed }) },
    )
  }
  return state.key === key ? state : { key, value: null, failed: null }
}

function FromLibrary({ onPick, onClose }: { onPick: (item: Item) => void; onClose: () => void }) {
  const { http } = useSession()
  const [words, setWords] = useState('')
  const [found, setFound] = useState<Item[] | null>(null)
  const find = async () => {
    try {
      const page = await listItems(http, { search: words, limit: 30 })
      setFound(page.items.filter((i) => i.kind === 'movie' || i.kind === 'video' || i.kind === 'episode'))
    } catch (e) {
      toast(why(e), { tone: 'danger' })
    }
  }
  return (
    <Dialog title={t('Choose from the library')} size="md" onClose={onClose} actions={<Button variant="ghost" onClick={onClose}>{t('Cancel')}</Button>}>
      <form className="sp-form" role="search" onSubmit={(e) => { e.preventDefault(); void find() }}>
        <Field label={t('Title')}><Input value={words} maxLength={200} onChange={(e) => setWords(e.target.value)} /></Field>
        <Button type="submit" variant="primary">{t('Search')}</Button>
      </form>
      {found && (found.length === 0 ? <p className="muted">{t('Nothing found.')}</p>
        : <ul className="sp-files">{found.map((i) => <li key={i.id}><button type="button" className="sp-file" onClick={() => onPick(i)}><bdi>{i.title}{i.year ? ` (${i.year})` : ''}</bdi></button></li>)}</ul>)}
    </Dialog>
  )
}
