// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Files: a window onto the server's folders that only reads. Back, forward, up and a path to type; the drives with how
// full they are; a list with dates and sizes. On a phone, the folders and the names.

import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import { useNavigate, useSearchParams } from 'react-router-dom'
import { t, tn } from '../../i18n'
import {
  IconAudio, IconBook, IconDisc, IconFile, IconFilm, IconFolder, IconImage, IconLeft, IconLink, IconLock,
  IconRefresh, IconRight, IconSubs, IconUp,
} from '../../icons'
import { driveSizeText, fileSizeText } from '../../sizeText'
import { Button, IconButton } from '../../ui/Button'
import { Input, Select, Switch } from '../../ui/Field'
import { Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { listFolder, type FolderEntry, type FolderListing, type FolderPlace } from '../api/client.generated'
import { useSession } from '../session'
import { Spinner } from '../ui/parts'
import { why } from '../words'
import { BROWSER, GetBrowser, useBrowser, useModuleOff } from './Browse'
import { crumbs, placeIcon, placesWithRoom, recentFolders } from './FileBrowser'
import { filesLevel } from './platform'
import './filemanager.css'

type Kind = 'folder' | 'video' | 'audio' | 'picture' | 'book' | 'disc' | 'subtitles' | 'file'
const ENDINGS: Partial<Record<Kind, string>> = {
  video: 'mkv mp4 m4v avi mov wmv ts m2ts webm mpg mpeg vob flv',
  audio: 'mp3 flac m4a m4b aac ogg opus wav wma aiff ape dsf',
  picture: 'jpg jpeg png gif webp heic heif avif tif tiff bmp raw dng',
  book: 'epub pdf cbz cbr cb7 cbt mobi azw3 djvu',
  disc: 'iso img cue',
  subtitles: 'srt ass ssa vtt sub idx sup',
}
const kindOf = (e: FolderEntry): Kind => {
  if (e.dir) return 'folder'
  const ending = e.name.slice(e.name.lastIndexOf('.') + 1).toLowerCase()
  return (Object.keys(ENDINGS) as Kind[]).find((k) => ENDINGS[k]!.split(' ').includes(ending)) ?? 'file'
}
const kindName = (k: Kind) => ({ folder: t('Folder'), video: t('Video'), audio: t('Audio'), picture: t('Picture'), book: t('Book'), disc: t('Disc image'), subtitles: t('Subtitles'), file: t('File') })[k]
const kindIcon = (k: Kind): ReactNode => ({ folder: <IconFolder />, video: <IconFilm />, audio: <IconAudio />, picture: <IconImage />, book: <IconBook />, disc: <IconDisc />, subtitles: <IconSubs />, file: <IconFile /> })[k]
const day = (at?: string) => (at ? new Date(at).toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' }) : '')

type SortBy = 'name' | 'modified' | 'size'

export function FileManager({ onClose }: { onClose: () => void }) {
  const { http } = useSession()
  const full = filesLevel() === 'full'
  const [trail, setTrail] = useState<{ list: string[]; at: number }>({ list: [''], at: 0 })
  const path = trail.list[trail.at]
  const [listing, setListing] = useState<FolderListing | null>(null)
  const [places, setPlaces] = useState<FolderPlace[]>([])
  const [failed, setFailed] = useState('')
  const [again, setAgain] = useState(0)
  const [find, setFind] = useState('')
  const [files, setFiles] = useState(true)
  const [hidden, setHidden] = useState(false)
  const [sort, setSort] = useState<SortBy>('name')
  const [picked, setPicked] = useState<FolderEntry | null>(null)
  const [typed, setTyped] = useState<string | null>(null)
  const list = useRef<HTMLUListElement>(null)

  useEffect(() => {
    let on = true
    setFailed('')
    setListing(null)
    setPicked(null)
    listFolder(http, { ...(path ? { path } : {}), ...(hidden ? { hidden: true } : {}) }).then((l) => { if (on) { setListing(l); setPlaces(l.places) } }, (e) => { if (on) setFailed(why(e)) })
    return () => { on = false }
  }, [http, path, hidden, again])

  const go = (to: string) => {
    setTyped(null)
    setFind('')
    setTrail((h) => (h.list[h.at] === to ? h : { list: [...h.list.slice(0, h.at + 1), to], at: h.at + 1 }))
  }
  const move = (by: number) => { setTyped(null); setFind(''); setTrail((h) => ({ ...h, at: Math.max(0, Math.min(h.list.length - 1, h.at + by)) })) }
  const up = listing?.path ? listing.parent ?? '' : null

  const rows = useMemo(() => {
    const word = find.trim().toLocaleLowerCase()
    const by = (a: FolderEntry, b: FolderEntry) => (sort === 'modified' ? String(b.modified ?? '').localeCompare(String(a.modified ?? '')) : sort === 'size' ? (b.size ?? 0) - (a.size ?? 0) : a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: 'base' }))
    return (listing?.path ? listing.entries : []).filter((e) => (e.dir || files) && e.name.toLocaleLowerCase().includes(word)).sort((a, b) => (a.dir !== b.dir ? (a.dir ? -1 : 1) : by(a, b)))
  }, [listing, find, files, sort])
  const folders = rows.filter((e) => e.dir).length

  const keys = (e: KeyboardEvent) => {
    const typing = e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement
    if (typing) return
    if (e.altKey && e.key === 'ArrowLeft') { e.preventDefault(); move(-1) }
    else if (e.altKey && e.key === 'ArrowRight') { e.preventDefault(); move(1) }
    else if (e.key === 'Backspace' && up !== null) { e.preventDefault(); go(up) }
    else if ((e.ctrlKey || e.metaKey) && e.key === 'l') { e.preventDefault(); setTyped(listing?.path ?? '') }
    else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      const all = [...(list.current?.querySelectorAll<HTMLElement>('button') ?? [])]
      if (!all.length) return
      e.preventDefault()
      const now = all.indexOf(document.activeElement as HTMLElement)
      all[Math.max(0, Math.min(all.length - 1, now + (e.key === 'ArrowDown' ? 1 : -1)))].focus()
    }
  }

  const copy = (text: string) => void navigator.clipboard?.writeText(text).then(() => toast(t('Copied')), () => toast(t('Select the text to copy it')))
  const groups: { kinds: string[]; title: string; folded?: boolean }[] = [
    { kinds: ['mount'], title: t('Folders you gave the server') },
    { kinds: ['home'], title: t('This computer') },
    { kinds: ['drive', ''], title: t('Drives') },
    { kinds: ['library'], title: t('In your libraries'), folded: true },
  ]
  const room = placesWithRoom(places.filter((p) => !p.aside))
  const place = (p: FolderPlace) => (
    <li key={p.kind + p.path + p.name}>
      <button type="button" aria-current={listing?.path === p.path || undefined} onClick={() => go(p.path)} title={p.path}>
        {placeIcon(p)}
        <span>
          <bdi>{p.name}</bdi>
          {full && p.kind === 'drive' && !!p.size && p.free != null && <meter min={0} max={p.size} value={p.size - p.free} aria-label={t('How full {name} is', { name: p.name })} />}
          {full && room.has(p) && <small>{t('{size} free', { size: driveSizeText(p.free!) })}</small>}
        </span>
      </button>
    </li>
  )
  const recent = recentFolders()

  return (
    <Dialog title={t('Files')} description={t('On the server’s computer. Read-only: nothing here can be changed.')} size="wide" className={'fm' + (full ? ' full' : ' simple')} onClose={onClose}>
      <div className="fm-frame" onKeyDown={keys}>
        <div className="fm-bar">
          <IconButton label={t('Back')} size="sm" disabled={trail.at === 0} onClick={() => move(-1)}><IconLeft /></IconButton>
          {full && <IconButton label={t('Forward')} size="sm" disabled={trail.at >= trail.list.length - 1} onClick={() => move(1)}><IconRight /></IconButton>}
          <IconButton label={t('Up one folder')} size="sm" disabled={up === null} onClick={() => go(up ?? '')}><IconUp /></IconButton>
          {full && <IconButton label={t('Refresh')} size="sm" onClick={() => setAgain((n) => n + 1)}><IconRefresh /></IconButton>}
          {typed !== null ? (
            <form className="fm-path" onSubmit={(e) => { e.preventDefault(); if (typed.trim()) go(typed.trim()); else setTyped(null) }}>
              <Input autoFocus aria-label={t('Path on the server')} value={typed} spellCheck={false} autoCapitalize="off" autoComplete="off" onChange={(e) => setTyped(e.target.value)} onBlur={() => setTyped(null)} />
            </form>
          ) : (
            <nav className="fm-path" aria-label={t('Where you are')} onClick={(e) => { if (full && e.target === e.currentTarget) setTyped(listing?.path ?? '') }}>
              <button type="button" autoFocus={full} onClick={() => go('')}>{t('This server')}</button>
              {listing?.path && crumbs(listing.path, listing.sep).map((c) => <button key={c.path} type="button" onClick={() => go(c.path)}><bdi>{c.name}</bdi></button>)}
            </nav>
          )}
          {full && <IconButton label={t('Type a path')} size="sm" onClick={() => setTyped(listing?.path ?? '')}><IconLink /></IconButton>}
          <Input className="fm-find" aria-label={t('Search in this folder')} placeholder={t('Search in this folder')} value={find} onChange={(e) => setFind(e.target.value)} />
        </div>

        <div className="fm-body">
          <nav className="fm-places" aria-label={t('Places')}>
            {groups.map((g) => {
              const inside = places.filter((p) => !p.aside && g.kinds.includes(p.kind ?? '') && (full || p.kind !== 'library'))
              if (!inside.length) return null
              return g.folded ? <details key={g.title} open><summary>{g.title}</summary><ul>{inside.map(place)}</ul></details> : <section key={g.title}><h3>{g.title}</h3><ul>{inside.map(place)}</ul></section>
            })}
            {full && recent.length > 0 && (
              <section><h3>{t('Recent')}</h3><ul>{recent.map((p) => <li key={p}><button type="button" onClick={() => go(p)} title={p}><IconFolder /><span><bdi>{p.split(/[\\/]/).filter(Boolean).pop() ?? p}</bdi></span></button></li>)}</ul></section>
            )}
          </nav>

          <div className="fm-main">
            {full && !!listing?.path && (
              <div className="fm-tools">
                <span role="status">{tn('{count} folder', '{count} folders', folders)} · {tn('{count} file', '{count} files', rows.length - folders)}{listing.more ? ' · ' + t('more than fit here') : ''}</span>
                <span className="fm-switch">{t('Files')}<Switch label={t('Show files')} checked={files} onChange={setFiles} /></span>
                <span className="fm-switch">{t('Hidden')}<Switch label={t('Show hidden files')} checked={hidden} onChange={setHidden} /></span>
                <Select aria-label={t('Sort by')} value={sort} onChange={(e) => setSort(e.target.value as SortBy)} options={[{ value: 'name', label: t('Name') }, { value: 'modified', label: t('Newest first') }, { value: 'size', label: t('Biggest first') }]} />
              </div>
            )}
            {failed ? <div className="fm-empty" role="alert"><IconLock size={32} /><p><bdi>{failed}</bdi></p><Button onClick={() => setAgain((n) => n + 1)}>{t('Try again')}</Button></div>
              : !listing ? <Spinner />
              : !listing.path ? (
                <ul className="fm-tiles" aria-label={t('Drives and folders')}>
                  {places.filter((p) => !p.aside && p.kind !== 'library' && p.kind !== 'system').map((p) => (
                    <li key={p.path}><button type="button" onClick={() => go(p.path)}>
                      {placeIcon(p, 28)}<b><bdi>{p.name}</bdi></b>
                      {!!p.size && room.has(p) && <><meter min={0} max={p.size} value={p.size - p.free!} aria-label={t('How full {name} is', { name: p.name })} /><small>{t('{free} free of {size}', { free: driveSizeText(p.free!), size: driveSizeText(p.size) })}</small></>}
                    </button></li>
                  ))}
                </ul>
              ) : !rows.length ? <p className="fm-empty">{find ? t('Nothing here has that name.') : t('This folder is empty.')}</p>
              : (
                <>
                  {full && <div className="fm-row fm-headings" aria-hidden="true"><span /><span>{t('Name')}</span><span>{t('Kind')}</span><span>{t('Changed')}</span><span>{t('Size')}</span></div>}
                  <ul ref={list} className="fm-list" aria-label={t('Folders and files')}>
                    {rows.map((e) => {
                      const kind = kindOf(e)
                      return (
                        <li key={e.path}>
                          <button type="button" className="fm-row" aria-pressed={picked?.path === e.path} onClick={() => (e.dir ? go(e.path) : setPicked(e))}>
                            {e.readable === false ? <IconLock /> : kindIcon(kind)}
                            <span className="fm-name"><bdi>{e.name}</bdi>{!full && <small>{e.dir ? (e.items != null ? tn('{count} item', '{count} items', e.items) : '') : [fileSizeText(e.size ?? 0), day(e.modified)].filter(Boolean).join(' · ')}</small>}</span>
                            {full && <><span>{kindName(kind)}</span><span>{day(e.modified)}</span><span>{e.dir ? (e.items != null ? tn('{count} item', '{count} items', e.items) : '') : e.size != null ? fileSizeText(e.size) : ''}</span></>}
                          </button>
                        </li>
                      )
                    })}
                  </ul>
                </>
              )}
          </div>
        </div>

        <div className="fm-foot">
          {picked || listing?.path ? (
            <>
              <code><bdi>{picked?.path ?? listing?.path}</bdi></code>
              <Button size="sm" onClick={() => copy(picked?.path ?? listing!.path)}>{t('Copy path')}</Button>
            </>
          ) : <span>{t('Choose a drive or folder to look inside.')}</span>}
          {!full && <p>{t('Sorting, drive space and more are on a computer.')}</p>}
        </div>
      </div>
    </Dialog>
  )
}

/** /settings/files: opens the window. With ?window=1 it is in a window of its own, which closing it closes. */
export function FilesPage() {
  const go = useNavigate()
  const [search] = useSearchParams()
  const own = search.get('window') === '1'
  const [open, setOpen] = useState(true)
  const full = filesLevel() === 'full'
  const has = useBrowser()
  const off = useModuleOff(BROWSER)
  const inWindow = () => {
    if (window.open('/settings/files?window=1', 'witty-files', 'popup,width=1100,height=780')) setOpen(false)
    else toast(t('The browser didn’t let a window open.'), { tone: 'danger' })
  }
  if (filesLevel() === 'none') return <p className="muted">{t('Files is for computers, phones and tablets.')}</p>
  if (has === undefined) return <Spinner />
  if (!has) {
    return (
      <div className="fm-page">
        <h1>{t('Files')}</h1>
        <p className="muted">{off ? t('The file manager comes with a module, WittyIntegratedFileBrowser, which is installed but turned off.') : t('The file manager comes with a module, WittyIntegratedFileBrowser. Install it to look through the folders of the server’s computer.')}</p>
        <div className="fm-page-actions"><GetBrowser /></div>
      </div>
    )
  }
  return (
    <div className="fm-page">
      <h1>{t('Files')}</h1>
      <p className="muted">{t('Look through the folders of the server’s computer. Nothing can be changed, moved or deleted here.')}</p>
      <div className="fm-page-actions">
        <Button variant="primary" icon={<IconFolder />} onClick={() => setOpen(true)}>{t('Open the file manager')}</Button>
        {full && !own && <Button onClick={inWindow}>{t('Open in its own window')}</Button>}
      </div>
      {open && <FileManager onClose={() => { if (own) window.close(); setOpen(false); if (!own && !full) go('/settings') }} />}
    </div>
  )
}
