// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Files: a window onto the server's folders that only reads. Back, forward, up and a path to type; the drives with how
// full they are; a list with dates and sizes. On a phone, the folders and the names. FileSelector is the same window,
// filling the screen, to choose one file or disc in. Neither has anything that makes, changes or removes a file.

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
import { askFolderAdmin, changeSettings, endFolderAdmin, getSettings, listFolder, type FolderAdminRights, type FolderEntry, type FolderListing, type FolderPlace } from '../api/client.generated'
import { Failed } from '../api/http'
import { useReload } from '../forms'
import { CopyByHand } from '../screens/CopyByHand'
import { copyText } from '../screens/files'
import { useSession } from '../session'
import { Row, Spinner } from '../ui/parts'
import { why } from '../words'
import { BROWSER, GetBrowser, useBrowser, useModuleOff } from './Browse'
import { ContainerRights, countItems, discWords, keepFocus, placeIcon, placesWithRoom, recentFolders, stepRows } from './FileBrowser'
import { asShown, byName, crumbs, kindOf, lastName, matches, sepOf, type Kind } from './model'
import { filesLevel } from './platform'
import './filemanager.css'

const kindName = (k: Kind) => ({ folder: t('Folder'), video: t('Video'), audio: t('Audio'), picture: t('Picture'), book: t('Book'), disc: t('Disc image'), subtitles: t('Subtitles'), file: t('File') })[k]
const kindIcon = (k: Kind): ReactNode => ({ folder: <IconFolder />, video: <IconFilm />, audio: <IconAudio />, picture: <IconImage />, book: <IconBook />, disc: <IconDisc />, subtitles: <IconSubs />, file: <IconFile /> })[k]
const day = (at?: string) => (at ? new Date(at).toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' }) : '')

type SortBy = 'name' | 'modified' | 'size'

/** What the window is for when something is chosen in it: a file, or a disc (an image, or a folder that holds one). */
export type Choosing = { what: 'file' | 'disc'; onPick: (path: string, name: string, kind: string) => void }

/** After this long, someone waiting is told that it's the folder that is slow. */
const SLOW = 4000

export function FileManager({ onClose, choosing, filled }: { onClose: () => void; choosing?: Choosing; /** Fills the browser's window. */ filled?: boolean }) {
  const { http } = useSession()
  const full = filesLevel() === 'full'
  const discs = choosing?.what === 'disc'
  const [trail, setTrail] = useState<{ list: string[]; at: number }>({ list: [''], at: 0 })
  const path = trail.list[trail.at]
  const [listing, setListing] = useState<FolderListing | null>(null)
  const [places, setPlaces] = useState<FolderPlace[]>([])
  const [failed, setFailed] = useState<{ words: string; code?: string } | null>(null)
  const [slow, setSlow] = useState(false)
  const [again, setAgain] = useState(0)
  const [find, setFind] = useState('')
  const [files, setFiles] = useState(true)
  const [hidden, setHidden] = useState(false)
  const [sort, setSort] = useState<SortBy>('name')
  const [picked, setPicked] = useState<FolderEntry | null>(null)
  const [typed, setTyped] = useState<string | null>(null)
  const [byHand, setByHand] = useState('')
  // An administrator's rights, which the system on the server's own screen can be asked for.
  const [rights, setRights] = useState<FolderAdminRights>()
  const [asking, setAsking] = useState(false)
  // In a container there is no such prompt: what to do there is said instead.
  const [container, setContainer] = useState(false)
  const [explained, setExplained] = useState(false)
  const asAdmin = rights === 'on'
  const list = useRef<HTMLUListElement>(null)
  const frame = useRef<HTMLDivElement>(null)
  const from = useRef<string>(undefined)
  const pathBar = useRef<HTMLElement>(null)

  useEffect(() => {
    let on = true
    setFailed(null)
    setListing(null)
    setPicked(null)
    setSlow(false)
    const late = setTimeout(() => setSlow(true), SLOW)
    listFolder(http, { ...(path ? { path } : {}), ...(hidden ? { hidden } : {}), ...(discs ? { discs } : {}), ...(asAdmin && path ? { asAdmin } : {}) })
      .then((l) => { if (on) { setListing(l); setPlaces(l.places); setRights(l.adminRights); setContainer(l.container) } }, (e) => {
        if (!on) return
        const code = e instanceof Failed ? e.code : undefined
        setFailed({ words: why(e), code })
        if (code === 'rights_ended') setRights('offered')
      })
      .finally(() => clearTimeout(late))
    return () => { on = false; clearTimeout(late) }
  }, [http, path, hidden, again]) // eslint-disable-line react-hooks/exhaustive-deps

  // The row that opened this folder is gone with its list. Without this, so is the keyboard's place.
  useEffect(() => { if (from.current !== undefined && (listing || failed)) keepFocus(frame.current, list.current, 'button', from.current) }, [listing, failed])
  // A long path shows its end: where this is.
  useEffect(() => { pathBar.current?.lastElementChild?.scrollIntoView({ block: 'nearest', inline: 'end' }) }, [listing, typed])
  // The rights are given up with the window. The server also ends them by itself.
  const held = useRef(false)
  held.current = asAdmin
  useEffect(() => () => { if (held.current) void endFolderAdmin(http).catch(() => undefined) }, [http])

  const askRights = async () => {
    setAsking(true)
    try { await askFolderAdmin(http); setRights('on'); setAgain((n) => n + 1) } catch (e) { toast(why(e), { tone: 'danger' }) }
    setAsking(false)
  }
  const dropRights = async () => {
    try { await endFolderAdmin(http); setRights('offered'); setAgain((n) => n + 1) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const leave = () => { from.current = listing?.path ?? '' }

  const go = (to: string) => {
    leave()
    setTyped(null)
    setFind('')
    setTrail((h) => (h.list[h.at] === to ? h : { list: [...h.list.slice(0, h.at + 1), to], at: h.at + 1 }))
  }
  const move = (by: number) => { leave(); setTyped(null); setFind(''); setTrail((h) => ({ ...h, at: Math.max(0, Math.min(h.list.length - 1, h.at + by)) })) }
  // Where this is, also while it's waited for and when it can't be opened, so that there is a way up from it.
  const here = listing ? listing.path : path
  const way = here ? crumbs(here, listing?.sep ?? sepOf(here)) : []
  const up = !here ? null : listing ? listing.parent ?? '' : way.at(-2)?.path ?? ''

  const rows = useMemo(() => {
    const by = (a: FolderEntry, b: FolderEntry) => (sort === 'modified' ? String(b.modified ?? '').localeCompare(String(a.modified ?? '')) : sort === 'size' ? (b.size ?? 0) - (a.size ?? 0) : byName(a, b))
    return (listing?.path ? listing.entries : []).filter((e) => (e.dir || files) && matches(e.name, find)).sort((a, b) => (a.dir !== b.dir ? (a.dir ? -1 : 1) : by(a, b)))
  }, [listing, find, files, sort])
  const folders = rows.filter((e) => e.dir).length

  const keys = (e: KeyboardEvent) => {
    const typing = e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement
    if (typing) { stepRows(e, list.current, 'button'); return }
    if (e.altKey && e.key === 'ArrowLeft') { e.preventDefault(); move(-1) }
    else if (e.altKey && e.key === 'ArrowRight') { e.preventDefault(); move(1) }
    else if (e.key === 'Backspace' && up !== null) { e.preventDefault(); go(up) }
    else if ((e.ctrlKey || e.metaKey) && e.key === 'l') { e.preventDefault(); setTyped(here) }
    else stepRows(e, list.current, 'button')
  }

  // What can be chosen: a file, or where a disc is looked for, a disc's own folder too, which isn't gone into then.
  const chooses = (e: FolderEntry) => !e.dir || (discs && !!e.disc)
  const choose = (e: FolderEntry | null) => { if (e && choosing) choosing.onPick(e.path, e.name, e.disc ?? '') }
  const about = (e: FolderEntry) => (e.readable === false ? (full ? t('Can’t be opened') : t('The server can’t open it')) : e.dir ? (e.items != null ? countItems(e.items) : '') : e.size != null ? fileSizeText(e.size) : '')
  const copy = async (text: string) => { if (await copyText(text)) toast(t('Copied')); else setByHand(text) }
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
          <bdi>{asShown(p.name)}</bdi>
          {full && p.kind === 'drive' && !!p.size && p.free != null && <meter min={0} max={p.size} value={p.size - p.free} aria-label={t('How full {name} is', { name: p.name })} />}
          {full && room.has(p) && <small>{t('{size} free', { size: driveSizeText(p.free!) })}</small>}
        </span>
      </button>
    </li>
  )
  const recent = recentFolders()

  const title = !choosing ? t('Files') : discs ? t('Choose a disc') : t('Choose a file')
  return (
    <>
    <Dialog title={title} description={t('On the server’s computer. Read-only: nothing here can be changed.')} size="wide" className={'fm' + (full ? ' full' : ' simple') + (choosing || filled ? ' filled' : '')} onClose={onClose}>
      <div className="fm-frame" ref={frame} tabIndex={-1} onKeyDown={keys}>
        <div className="fm-bar">
          <IconButton label={t('Back')} size="sm" disabled={trail.at === 0} onClick={() => move(-1)}><IconLeft /></IconButton>
          {full && <IconButton label={t('Forward')} size="sm" disabled={trail.at >= trail.list.length - 1} onClick={() => move(1)}><IconRight /></IconButton>}
          <IconButton label={t('Up one folder')} size="sm" disabled={up === null} onClick={() => go(up ?? '')}><IconUp /></IconButton>
          {full && <IconButton label={t('Refresh')} size="sm" onClick={() => setAgain((n) => n + 1)}><IconRefresh /></IconButton>}
          {typed !== null ? (
            <form className="fm-path" onSubmit={(e) => { e.preventDefault(); frame.current?.focus(); if (typed.trim()) go(typed.trim()); else setTyped(null) }}>
              <Input autoFocus aria-label={t('Path on the server')} value={typed} spellCheck={false} autoCapitalize="off" autoComplete="off" onChange={(e) => setTyped(e.target.value)} onBlur={() => setTyped(null)} onKeyDown={(e) => { if (e.key === 'Escape') { e.preventDefault(); setTyped(null); frame.current?.focus() } }} />
            </form>
          ) : (
            <nav className="fm-path" ref={pathBar} aria-label={t('Where you are')} onClick={(e) => { if (full && e.target === e.currentTarget) setTyped(here) }}>
              <button type="button" autoFocus={full && from.current === undefined} onClick={() => go('')}>{t('This server')}</button>
              {way.map((c, i) => <button key={c.path} type="button" aria-current={i === way.length - 1 ? 'page' : undefined} onClick={() => go(c.path)}><bdi>{asShown(c.name)}</bdi></button>)}
            </nav>
          )}
          {full && <IconButton label={t('Type a path')} size="sm" onClick={() => setTyped(here)}><IconLink /></IconButton>}
          {full && rights && <Button size="sm" variant="ghost" icon={<IconLock />} aria-pressed={asAdmin} busy={asking} onClick={() => void (asAdmin ? dropRights() : askRights())}>{asking ? t('Answer on the server’s screen…') : t('Administrator rights')}</Button>}
          {full && container && <Button size="sm" variant="ghost" icon={<IconLock />} onClick={() => setExplained(true)}>{t('Folder access')}</Button>}
          <Input data-find="" className="fm-find" aria-label={t('Search in this folder')} placeholder={t('Search in this folder')} value={find} onChange={(e) => setFind(e.target.value)} />
        </div>

        {asAdmin && <p className="fm-rights" role="status">{t('Looking with administrator rights, and only looking. The server itself still can’t open what it couldn’t before, so it can’t play or add it.')}</p>}

        <div className="fm-body">
          <nav className="fm-places" aria-label={t('Places')}>
            {groups.map((g) => {
              const inside = places.filter((p) => !p.aside && g.kinds.includes(p.kind ?? '') && (full || p.kind !== 'library'))
              if (!inside.length) return null
              return g.folded ? <details key={g.title} open><summary>{g.title}</summary><ul>{inside.map(place)}</ul></details> : <section key={g.title}><h3>{g.title}</h3><ul>{inside.map(place)}</ul></section>
            })}
            {full && recent.length > 0 && (
              <section><h3>{t('Recent')}</h3><ul>{recent.map((p) => <li key={p}><button type="button" onClick={() => go(p)} title={p}><IconFolder /><span><bdi>{asShown(lastName(p))}</bdi></span></button></li>)}</ul></section>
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
            {!full && listing?.more && <p className="fm-more" role="status">{t('There is more in here than fits. Search only looks through what is shown.')}</p>}
            {failed ? (
              <div className="fm-empty" role="alert">
                <IconLock size={32} /><p><bdi>{failed.words}</bdi></p>
                <Button onClick={() => setAgain((n) => n + 1)}>{t('Try again')}</Button>
                {full && rights === 'offered' && (failed.code === 'not_allowed' || failed.code === 'rights_ended') && <Button busy={asking} icon={<IconLock />} onClick={() => void askRights()}>{t('Open with administrator rights')}</Button>}
                {container && failed.code === 'not_allowed' && <Button icon={<IconLock />} onClick={() => setExplained(true)}>{t('What to do in a container')}</Button>}
              </div>
            )
              : !listing ? <><Spinner />{slow && <p className="fm-empty" role="status">{t('This folder is taking a while. Its drive may be waking up, or be on the network.')}</p>}</>
              : !listing.path ? (
                <ul className="fm-tiles" aria-label={t('Drives and folders')}>
                  {places.filter((p) => !p.aside && p.kind !== 'library' && p.kind !== 'system').map((p) => (
                    <li key={p.path}><button type="button" onClick={() => go(p.path)}>
                      {placeIcon(p, 28)}<b><bdi>{asShown(p.name)}</bdi></b>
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
                          <button type="button" className="fm-row" data-path={e.path} aria-pressed={chooses(e) ? picked?.path === e.path : undefined}
                            onClick={() => (chooses(e) ? setPicked(e) : go(e.path))} onDoubleClick={() => { if (chooses(e)) choose(e) }}>
                            {e.readable === false ? <IconLock /> : e.disc ? <IconDisc /> : kindIcon(kind)}
                            <span className="fm-name"><bdi>{asShown(e.name)}</bdi>{!full && <small>{[e.disc && e.dir ? discWords(e.disc) : '', about(e), e.dir ? '' : day(e.modified)].filter(Boolean).join(' · ')}</small>}</span>
                            {full && <><span>{e.disc ? discWords(e.disc) : kindName(kind)}</span><span>{day(e.modified)}</span><span>{about(e)}</span></>}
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
              <code><bdi>{asShown(picked?.path ?? listing?.path ?? '')}</bdi></code>
              <Button size="sm" onClick={() => void copy(picked?.path ?? listing!.path)}>{t('Copy path')}</Button>
            </>
          ) : <span>{t('Choose a drive or folder to look inside.')}</span>}
          {choosing && (
            <span className="fm-choose">
              <Button variant="ghost" onClick={onClose}>{t('Cancel')}</Button>
              <Button variant="primary" disabled={!picked} onClick={() => choose(picked)}>{discs ? t('Choose this disc') : t('Choose this file')}</Button>
            </span>
          )}
          {!full && !choosing && <p>{t('Sorting, drive space and more are on a computer.')}</p>}
        </div>
      </div>
    </Dialog>
    {explained && <ContainerRights onClose={() => setExplained(false)} />}
    {byHand && <CopyByHand text={byHand} onClose={() => setByHand('')} />}
    </>
  )
}

/** Choosing one file or disc of the server's computer in a window that fills the browser's. It only looks, whatever the
    setting for new folders says. */
export function FileSelector({ onClose, ...choosing }: Choosing & { onClose: () => void }) {
  return <FileManager choosing={choosing} onClose={onClose} />
}

/** The switch that keeps the server's folders read-only: on until an administrator turns it off. */
function ReadOnly() {
  const { http } = useSession()
  const { value, set } = useReload(() => getSettings(http).then((s) => s.values.foldersReadOnly !== false))
  if (value == null) return null
  const change = async (foldersReadOnly: boolean) => {
    try { await changeSettings(http, { values: { foldersReadOnly } }); set(foldersReadOnly) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <Row label={t('Read-only')} desc={t('No new folder can be made where you choose a folder for a library. Files itself never changes anything, on or off.')}>
      <Switch label={t('Read-only')} checked={value} onChange={(v) => void change(v)} />
    </Row>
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
      <ReadOnly />
      {open && <FileManager filled={own} onClose={() => { if (own) window.close(); setOpen(false); if (!own && !full) go('/settings') }} />}
    </div>
  )
}
