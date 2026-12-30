// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The server's folders, looked through in the page: places to start from, where you are, what is in it. The server
// lists names only. Used wherever a folder of the server is asked for, above all where no system window can open.

import { useEffect, useRef, useState, type FormEvent, type KeyboardEvent } from 'react'
import { num, t, tn } from '../../i18n'
import { Dialog } from '../../ui/Overlay'
import { IconCheck, IconDisc, IconDrive, IconFilm, IconFolder, IconHome, IconImage, IconLibrary, IconLink, IconLock, IconMore, IconMusic, IconServer } from '../../icons'
import { driveSizeText, fileSizeText } from '../../sizeText'
import { Button, IconButton } from '../../ui/Button'
import { Input, Select } from '../../ui/Field'
import { Menu } from '../../ui/Menu'
import { toast } from '../../ui/Toast'
import { listFolder, makeFolder, type FolderEntry, type FolderListing, type FolderPlace } from '../api/client.generated'
import { CopyByHand } from '../screens/CopyByHand'
import { copyText } from '../screens/files'
import { useSession } from '../session'
import { Spinner } from '../ui/parts'
import { why } from '../words'
import { asShown, byName, crumbs, lastName, matches } from './model'
import './filebrowser.css'

const RECENT = 'wms.folders.recent'

/** The folders chosen lately on this device, newest first. */
export const recentFolders = (): string[] => {
  try { const list: unknown = JSON.parse(localStorage.getItem(RECENT) ?? '[]'); return Array.isArray(list) ? list.filter((p): p is string => typeof p === 'string').slice(0, 5) : [] } catch { return [] }
}
export const rememberFolders = (paths: string[]) => {
  try { localStorage.setItem(RECENT, JSON.stringify([...new Set([...paths, ...recentFolders()])].slice(0, 5))) } catch { /* private window */ }
}

export const discWords = (kind: string) => (kind === 'dvd' ? t('DVD') : kind === 'bluray' ? t('Blu-ray') : t('Disc image'))

// The places, this computer first. Libraries' own folders are folded away: there may be many of them.
const GROUPS: { kinds: string[]; title: () => string; folded?: boolean }[] = [
  { kinds: ['mount'], title: () => t('Folders you gave the server') },
  { kinds: ['home'], title: () => t('This computer') },
  { kinds: ['drive', ''], title: () => t('Drives') },
  { kinds: ['library'], title: () => t('Folders you already use'), folded: true },
  { kinds: ['system'], title: () => t('Inside the container') },
]

/** A home, a drive's top or "/": too much to be a library's folder. */
export const isTop = (path: string, places: FolderPlace[]) => places.some((p) => p.path === path && (p.kind === 'drive' || p.kind === 'system' || (p.kind === 'home' && p.name === 'Home')))

/** Whether looking into the open folder can wait to be asked for: a home or a drive's top holds too much, and a Mac asks
    whoever sits at it before anything looks into its private folders. */
export const lookOnlyWhenAsked = (path: string, places: FolderPlace[]) => isTop(path, places) || places.some((p) => (p.name === 'Home' && ['Desktop', 'Documents', 'Downloads', 'Pictures'].some((n) => path === p.path + '/' + n || path.startsWith(p.path + '/' + n + '/'))))

/** The picture of a place: the usual folders have their own. */
export const placeIcon = (p: FolderPlace, size?: number) => {
  const Icon = p.kind === 'library' ? IconLibrary : p.kind === 'system' ? IconServer : p.kind === 'mount' ? IconFolder : p.kind !== 'home' ? IconDrive
    : p.name === 'Movies' || p.name === 'Videos' ? IconFilm : p.name === 'Music' ? IconMusic : p.name === 'Pictures' ? IconImage : IconHome
  return <Icon size={size} />
}

/** The places that say how much room they have: drives, and in a container each disk's first folder. A folder on a
    drive would only repeat the drive's figure. */
export const placesWithRoom = (places: FolderPlace[]) => {
  const disks = new Set<string>()
  return new Set(places.filter((p) => {
    if (p.free == null || p.readable === false) return false
    if (p.kind === 'drive' || !p.kind) return true
    if (p.kind !== 'mount') return false
    const disk = `${p.size}/${Math.round(p.free / 1e9)}`
    if (disks.has(disk)) return false
    disks.add(disk)
    return true
  }))
}

/** Gives the keyboard its place back when what had it is gone from the page: the row of the folder that was left, when
    going up, or the first row. What still has it, such as the box to search in, keeps it. */
export function keepFocus(box: HTMLElement | null, list: HTMLElement | null, row: string, from: string) {
  const at = document.activeElement
  if (at && at !== document.body && at !== box) return
  const rows = [...(list?.querySelectorAll<HTMLElement>(row) ?? [])]
  ;(rows.find((r) => r.dataset.path === from) ?? rows[0] ?? box)?.focus()
}

/** How many things are in a folder. The server stops counting at a thousand. */
export const countItems = (count: number) => (count >= 1000 ? t('{count} or more', { count: num(count) }) : tn('{count} item', '{count} items', count))

/** The arrows, Home and End go through the rows; down from the box to search in goes to the first. */
export function stepRows(e: KeyboardEvent, list: HTMLElement | null, row: string) {
  const step = { ArrowDown: 1, ArrowUp: -1, PageDown: 10, PageUp: -10, Home: -Infinity, End: Infinity }[e.key]
  if (!step || e.altKey || e.ctrlKey || e.metaKey) return
  const rows = [...(list?.querySelectorAll<HTMLElement>(row) ?? [])]
  const now = rows.indexOf(document.activeElement as HTMLElement)
  const searching = e.key === 'ArrowDown' && (e.target as HTMLElement).matches('[data-find]')
  if (!rows.length || (now < 0 && !searching)) return
  e.preventDefault()
  rows[Math.max(0, Math.min(rows.length - 1, now + step))].focus()
}

const COMPOSE = `services:
  wittymediaserver:
    volumes:
      - /path/to/your/movies:/media/movies:ro
      - /path/to/your/music:/media/music`
const RUN = `docker run -v /path/to/your/movies:/media/movies:ro -v /path/to/your/music:/media/music …`

const OWNER = `services:
  wittymediaserver:
    user: "1000:1000"`

/** What to do in a container, where the system has no prompt for an administrator's rights: what the server may open is
    decided outside it. */
export function ContainerRights({ onClose }: { onClose: () => void }) {
  return (
    <Dialog title={t('Folders in a container')} description={t('This server runs in a container, such as Docker, so there is no administrator prompt to open. What it may open is decided where the container is started.')} onClose={onClose}>
      <h3>{t('A folder that isn’t listed')}</h3>
      <p>{t('Give it to the container. With Docker Compose:')}</p>
      <Example words={COMPOSE} />
      <h3>{t('A folder that can’t be opened')}</h3>
      <p>{t('Run the container as the folder’s owner. On the computer it runs on, ls -ln shows the owner’s user and group numbers. Put them in place of these:')}</p>
      <Example words={OWNER} />
      <p>{t('Then start the container again, and refresh here. The server’s own settings folder must belong to that user too.')}</p>
    </Dialog>
  )
}

function Example({ words }: { words: string }) {
  const [byHand, setByHand] = useState(false)
  const copy = async () => { if (await copyText(words)) toast(t('Copied')); else setByHand(true) }
  return (
    <div className="fb-example">
      <pre><code>{words}</code></pre>
      <Button size="sm" onClick={() => void copy()}>{t('Copy')}</Button>
      {byHand && <CopyByHand text={words} onClose={() => setByHand(false)} />}
    </div>
  )
}

export function FileBrowser({ start, selected, onToggle, onAt, newFolders = true, discs = false, onDisc, chooser = true, prefer }: {
  /** The folder to open first. */
  start?: string
  /** The folders chosen so far, when several can be. */
  selected?: string[]
  /** Chooses a folder or lets it go. Without it, the folder that is open is the choice. */
  onToggle?: (path: string) => void
  /** Told which folder is open, and whether looking into it should wait to be asked for. */
  onAt?: (path: string, ask?: boolean, top?: boolean) => void
  newFolders?: boolean
  /** Shows only folders and disc images, and marks each disc. */
  discs?: boolean
  /** Told the disc that was picked, when discs are looked for. */
  onDisc?: (path: string, name: string) => void
  /** Whether the open folder has its own button to choose it; a page with a button of its own says no. */
  chooser?: boolean
  /** Names of the home's folders to start in, such as Music, where there is one. */
  prefer?: string[]
}) {
  const { http } = useSession()
  const [at, setAt] = useState(start ?? '')
  const [again, setAgain] = useState(0)
  const [listing, setListing] = useState<FolderListing | null>(null)
  const [places, setPlaces] = useState<FolderPlace[]>([])
  const [container, setContainer] = useState(false)
  const [failed, setFailed] = useState('')
  const [everything, setEverything] = useState(false)
  const [find, setFind] = useState('')
  const [sort, setSort] = useState('name')
  const [view, setView] = useState<'list' | 'icons'>('list')
  const [typed, setTyped] = useState('')
  const [typing, setTyping] = useState(false)
  const [making, setMaking] = useState<string | null>(null)
  const list = useRef<HTMLUListElement>(null)
  const box = useRef<HTMLDivElement>(null)
  const from = useRef<string>(undefined)
  const begun = useRef(!!start)

  useEffect(() => {
    let on = true
    setFailed('')
    setListing(null)
    listFolder(http, { ...(at ? { path: at } : {}), ...(discs ? { discs: true } : {}) }).then((l) => {
      if (!on) return
      // Somewhere to look at once, rather than an empty box: in a container what it was given, otherwise home.
      // A folder that was never looked into (a Mac's private one) is not started in.
      const first = !at && !l.path && !begun.current && (l.container ? l.places.find((p) => p.readable !== false && p.kind === 'mount')
        : l.places.find((p) => p.kind === 'home' && p.readable === true && prefer?.includes(p.name)) ?? l.places.find((p) => p.readable !== false && p.kind === 'home'))
      begun.current = true
      if (first) { setPlaces(l.places); setContainer(!!l.container); setAt(first.path); return }
      setListing(l)
      setPlaces(l.places)
      setContainer(!!l.container)
      setTyped(l.path)
      onAt?.(l.path, lookOnlyWhenAsked(l.path, l.places), isTop(l.path, l.places))
    }, (e) => {
      if (!on) return
      setFailed(why(e))
      onAt?.('')
      // The places to start from are still wanted when the folder can't be opened.
      listFolder(http).then((l) => { if (on) { setPlaces(l.places); setContainer(!!l.container) } }, () => undefined)
    })
    return () => { on = false }
  }, [http, at, again]) // eslint-disable-line react-hooks/exhaustive-deps

  // The button that opened this folder is gone with its list. Without this, so is the keyboard's place.
  useEffect(() => { if (from.current !== undefined && (listing || failed)) keepFocus(box.current, list.current, '.fb-open', from.current) }, [listing, failed])

  const open = (path: string) => { from.current = listing?.path ?? ''; setFind(''); setMaking(null); setAt(path); setTyped(path) }
  const go = (e: FormEvent) => { e.preventDefault(); if (typed.trim()) { if (typed.trim() === at) setAgain((n) => n + 1); else open(typed.trim()) } }
  const create = async (e: FormEvent) => {
    e.preventDefault()
    if (!listing?.path || !making?.trim()) return
    try { const made = await makeFolder(http, { path: listing.path, name: making.trim() }); open(made.path) } catch (err) { toast(why(err), { tone: 'danger' }) }
  }
  const keys = (e: KeyboardEvent) => {
    if (e.key === 'Backspace' && listing?.path && !(e.target instanceof HTMLInputElement) && !(e.target instanceof HTMLSelectElement)) { e.preventDefault(); open(listing.parent ?? ''); return }
    stepRows(e, list.current, '.fb-open')
  }

  const chosen = (path: string) => !!selected?.includes(path)
  const folders: FolderEntry[] = (listing?.path ? listing.entries.filter((e) => e.dir || (discs && e.disc)) : [])
    .filter((e) => matches(e.name, find))
    .sort((a, b) => sort === 'items' ? (b.items ?? 0) - (a.items ?? 0) : sort === 'date' ? String(b.modified ?? '').localeCompare(String(a.modified ?? '')) : Number(b.dir) - Number(a.dir) || byName(a, b))
  const mounts = places.filter((p) => p.kind === 'mount')
  const shown = places.filter((p) => everything || (p.kind !== 'system' && !p.aside))
  const room = placesWithRoom(shown)
  const recent = recentFolders()
  // Nothing new can be made while the server's folders are read-only, nor on storage given to be read only.
  const readOnly = listing?.readOnly || !!listing?.path && places.some((p) => p.readOnly && (listing.path === p.path || listing.path.startsWith(p.path + listing.sep)))

  return (
    <div className="fb-box"><div className="fb" ref={box} tabIndex={-1} onKeyDown={keys}>
      {container && (
        <div className="fb-note" role="note">
          <p><b>{t('The server runs in a container and sees only the folders you gave it.')}</b></p>
          {mounts.length === 0 && (
            <>
              <p>{t('None are given yet. Add your folders where the container is started, then start it again. With Docker Compose:')}</p>
              <Example words={COMPOSE} />
              <p>{t('Or with docker run:')}</p>
              <Example words={RUN} />
            </>
          )}
          <div className="fb-note-actions">
            <Button size="sm" onClick={() => { setAt(''); setAgain((n) => n + 1) }}>{t('Check for new folders')}</Button>
            <Button size="sm" variant="ghost" aria-pressed={everything} onClick={() => setEverything(!everything)}>{everything ? t('Show only my folders') : t('Show everything')}</Button>
          </div>
        </div>
      )}
      <nav className="fb-places" aria-label={t('Places')}>
        {GROUPS.map((group) => {
          const inside = shown.filter((p) => group.kinds.includes(p.kind ?? ''))
          if (!inside.length) return null
          const rows = (
            <ul>
              {inside.map((p) => (
                <li key={p.path + p.name}>
                  <button type="button" className={'fb-place' + (listing?.path === p.path ? ' on' : '')} aria-current={listing?.path === p.path || undefined} onClick={() => open(p.path)}>
                    {p.readable === false ? <IconLock /> : placeIcon(p)}
                    <span>
                      <bdi>{asShown(p.name)}</bdi>
                      <small>{[p.readable === false ? t('The server can’t open it') : '', p.readOnly ? t('Read-only') : '', room.has(p) ? t('{size} free', { size: driveSizeText(p.free!) }) : ''].filter(Boolean).join(' · ')}</small>
                    </span>
                  </button>
                </li>
              ))}
            </ul>
          )
          return group.folded
            ? <details key={group.kinds[0]}><summary>{group.title()}</summary>{rows}</details>
            : <section key={group.kinds[0]}><h3>{group.title()}</h3>{rows}</section>
        })}
        {recent.length > 0 && (
          <section>
            <h3>{t('Recent')}</h3>
            <ul>{recent.map((p) => <li key={p}><button type="button" className="fb-place" onClick={() => open(p)}><IconFolder /><span><bdi>{asShown(lastName(p))}</bdi><small><bdi>{p}</bdi></small></span></button></li>)}</ul>
          </section>
        )}
        {!container && places.some((p) => p.aside) && <Button size="sm" variant="ghost" aria-pressed={everything} onClick={() => setEverything(!everything)}>{everything ? t('Show less') : t('Show everything')}</Button>}
      </nav>
      <div className="fb-main">
        {(typing || !listing?.path) && <form className="fb-path" onSubmit={go}>
          <Input aria-label={t('Path on the server')} value={typed} autoFocus={typing} onChange={(e) => setTyped(e.target.value)} onKeyDown={(e) => { if (e.key === 'Escape' && typing) { e.preventDefault(); setTyping(false); box.current?.focus() } }} placeholder={t('Type or paste a path')} spellCheck={false} autoCapitalize="off" autoComplete="off" />
          <Button type="submit">{t('Go')}</Button>
        </form>}
        {listing?.path && (
          <nav className="fb-crumbs" aria-label={t('Where you are')}>
            <ol>{crumbs(listing.path, listing.sep).map((c, i, all) => <li key={c.path}><button type="button" aria-current={i === all.length - 1 ? 'page' : undefined} onClick={() => open(c.path)}><bdi>{asShown(c.name)}</bdi></button></li>)}</ol>
          </nav>
        )}
        <div className="fb-tools">
          <Input data-find="" aria-label={t('Search in this folder')} placeholder={t('Search in this folder')} value={find} onChange={(e) => setFind(e.target.value)} />
          <Select aria-label={t('Sort by')} value={sort} onChange={(e) => setSort(e.target.value)} options={[{ value: 'name', label: t('Name') }, { value: 'date', label: t('Newest first') }, { value: 'items', label: t('Most items first') }]} />
          <Menu label={t('More')} items={[
            { key: 'view', label: view === 'list' ? t('Show as icons') : t('Show as list'), onSelect: () => setView(view === 'list' ? 'icons' : 'list') },
            ...(listing?.path ? [{ key: 'type', label: typing ? t('Hide the path box') : t('Type a path'), onSelect: () => setTyping(!typing) }] : []),
            ...(newFolders && !discs && !!listing?.path && !readOnly ? [{ key: 'new', label: t('New folder'), onSelect: () => setMaking('') }] : []),
          ]} trigger={(props) => <IconButton {...props} label={t('More')} hideTip><IconMore /></IconButton>} />
        </div>
        {making !== null && (
          <form className="fb-path" onSubmit={(e) => void create(e)}>
            <Input aria-label={t('Name of the new folder')} placeholder={t('Name of the new folder')} value={making} autoFocus onChange={(e) => setMaking(e.target.value)} onKeyDown={(e) => { if (e.key === 'Escape') { e.preventDefault(); setMaking(null); box.current?.focus() } }} />
            <Button type="submit" variant="primary">{t('Make folder')}</Button>
            <Button variant="ghost" onClick={() => setMaking(null)}>{t('Cancel')}</Button>
          </form>
        )}
        {failed ? (
          <div className="fb-empty" role="alert">
            <IconLock size={32} />
            <p><bdi>{failed}</bdi></p>
            <Button onClick={() => setAgain((n) => n + 1)}>{t('Try again')}</Button>
          </div>
        ) : !listing ? <Spinner />
          : !listing.path ? <p className="fb-empty">{t('Choose a place to start from.')}</p>
          : folders.length === 0 ? <p className="fb-empty">{find ? t('No folder here has that name.') : tn('No folders in here, {count} file.', 'No folders in here, {count} files.', listing.entries.filter((e) => !e.dir).length)}</p>
          : (
            <ul ref={list} className={'fb-list ' + view} aria-label={t('Folders')}>
              {folders.map((f) => (
                <li key={f.path} className={chosen(f.path) ? 'on' : undefined}>
                  {onToggle && (
                    <button type="button" role="checkbox" aria-checked={chosen(f.path)} className="fb-check" aria-label={t('Choose {name}', { name: f.name })} disabled={f.readable === false} onClick={() => onToggle(f.path)}>
                      {chosen(f.path) && <IconCheck size={16} />}
                    </button>
                  )}
                  <button type="button" className="fb-open" data-path={f.path} onClick={() => (f.dir ? open(f.path) : onDisc?.(f.path, f.name))}>
                    {f.readable === false ? <IconLock /> : f.disc ? <IconDisc /> : f.link ? <IconLink /> : <IconFolder />}
                    <span>
                      <bdi>{asShown(f.name)}</bdi>
                      {(() => {
                        const about = f.readable === false ? t('The server can’t open it') : f.disc ? discWords(f.disc) + (f.size != null ? ' · ' + fileSizeText(f.size) : '') : f.items != null ? countItems(f.items) : ''
                        return <small>{about}{about && f.link ? ' · ' : ''}{f.link && <bdi>{t('Leads to {path}', { path: asShown(f.link) })}</bdi>}</small>
                      })()}
                    </span>
                  </button>
                  {discs && f.disc && f.dir && <Button size="sm" variant="primary" onClick={() => onDisc?.(f.path, f.name)} aria-label={t('Choose {name}', { name: f.name })}>{t('Choose')}</Button>}
                </li>
              ))}
            </ul>
          )}
        {listing?.more && <p className="muted">{t('There are more folders than fit here. Type the path instead.')}</p>}
        {chooser && onToggle && !!listing?.path && (
          <Button variant={chosen(listing.path) ? undefined : 'primary'} icon={chosen(listing.path) ? <IconCheck /> : <IconFolder />} aria-pressed={chosen(listing.path)} onClick={() => onToggle(listing.path)}>
            {chosen(listing.path) ? t('This folder is chosen') : t('Choose this folder')}
          </Button>
        )}
      </div>
    </div></div>
  )
}
