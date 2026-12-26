// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Adding a library, the same in Settings, on Home and in first-time setup: what to add, where it is, and a last look
// before it is made. It is always a new library unless the person says it goes into one they have.

import { useCallback, useEffect, useRef, useState, type FormEvent, type ReactNode } from 'react'
import { t, tn } from '../i18n'
import { IconBack, IconBook, IconCalendar, IconCamera, IconChannels, IconCheck, IconClose, IconDisc, IconFilm, IconFolder, IconGamepad, IconHeadphones, IconImage, IconLibrary, IconMic, IconMusic, IconPlug, IconRadio, IconShorts, IconSparkles, IconStar, IconTv } from '../icons'
import { Button, IconButton, LinkButton } from '../ui/Button'
import { Field, Input, Select, Switch } from '../ui/Field'
import { toast } from '../ui/Toast'
import {
  addLibraryFolders, createLibrary, getScan, getStore, installFromStore, LIMITS, listModuleKinds, lookFolder, setLibraryMain, setLibraryNfo, setLibraryReadOnly, setLibraryWatch, startScan,
  type FolderLook, type Library, type LibraryKind, type ModuleKind, type StoreModule,
} from './api/client.generated'
import { askBeside } from './beside'
import { useChanges } from './events'
import { ServerBrowser, useBrowser } from './files/Browse'
import { rememberFolders } from './files/FileBrowser'
import { focusInvalid, useReload, wrongField } from './forms'
import { kindName, LIBRARY_KINDS } from './roles'
import { useSession } from './session'
import { why } from './words'
import './addlibrary.css'

// Kinds that can do without a folder of their own: the server says so too (crates/wms-core/src/libraries.rs).
export const NO_FOLDER: LibraryKind[] = ['anime', 'podcasts', 'radio']
const NFO_KINDS = new Set<LibraryKind>(['movies', 'shows', 'anime', 'discs', 'videos', 'commercials'])
const COMMON: LibraryKind[] = ['movies', 'shows', 'music', 'photos', 'books', 'games', 'videos']

/** One plain line for each kind, to choose by. */
export const KIND_LINES = (): Record<string, string> => ({
  movies: t('Movies you keep as files or disc images.'),
  shows: t('Series, in a folder for each season.'),
  music: t('Albums and songs.'),
  photos: t('Your pictures, on a timeline and in albums.'),
  books: t('Books and comics to read.'),
  games: t('Your own game files, by console.'),
  videos: t('Your own recordings. Nothing is looked up online.'),
  anime: t('Series with anime information.'),
  discs: t('Disc images with their menus, and audio CDs.'),
  audiobooks: t('Books to listen to, by chapter.'),
  podcasts: t('Feeds you follow. A folder holds downloads.'),
  musicvideos: t('Music videos and concerts, by artist.'),
  commercials: t('Your own adverts and bumpers for TV channels.'),
  shorts: t('A feed of short upright videos.'),
  channels: t('An archive of creators’ videos, by channel.'),
  radio: t('Internet radio stations. No folder is needed.'),
})

export const kindIcon = (kind: string): ReactNode => {
  const Icon = ({
    movies: IconFilm, shows: IconTv, music: IconMusic, photos: IconImage, books: IconBook, games: IconGamepad, videos: IconCamera,
    anime: IconSparkles, discs: IconDisc, audiobooks: IconHeadphones, podcasts: IconMic, musicvideos: IconStar, commercials: IconCalendar,
    shorts: IconShorts, channels: IconChannels, radio: IconRadio,
  } as Record<string, typeof IconFilm>)[kind] ?? IconLibrary
  return <Icon size={28} />
}

const lastName = (path: string) => path.replace(/[\\/]+$/, '').split(/[\\/]/).at(-1) ?? path
const capital = (words: string) => words.charAt(0).toLocaleUpperCase() + words.slice(1)

/** What a look found, in one line: "about 420 videos, 12 other files". */
const found = (look: FolderLook, kind: LibraryKind): string => {
  const count = (n: number, one: string, many: string) => (n ? tn(one, many, n) : '')
  const videos = kind === 'shows' || kind === 'anime'
    ? count(look.episodes, '{count} episode', '{count} episodes') || count(look.videos, '{count} video', '{count} videos')
    : count(look.videos, '{count} video', '{count} videos')
  const all = [videos, count(look.music, '{count} song', '{count} songs'), count(look.photos, '{count} picture', '{count} pictures'),
    count(look.books, '{count} book or comic', '{count} books and comics'), count(look.games, '{count} game', '{count} games'),
    count(look.other, '{count} other file', '{count} other files')].filter(Boolean).join(', ')
  if (!all) return t('No files in here yet.')
  return look.more ? t('At least {found}', { found: all }) : all
}

function Looked({ path, kind, ask, onSwitch }: { path: string; kind: LibraryKind; ask: boolean; onSwitch: (kind: LibraryKind) => void }) {
  const { http } = useSession()
  const [look, setLook] = useState<FolderLook | null>(null)
  const [failed, setFailed] = useState('')
  // Not before it is asked for, where that is wanted; otherwise after a short stay, so that going through folders does
  // not look into each of them.
  const [wanted, setWanted] = useState(false)
  useEffect(() => {
    if (ask) return
    const soon = setTimeout(() => setWanted(true), 900)
    return () => clearTimeout(soon)
  }, [ask])
  useEffect(() => {
    let on = true
    setLook(null)
    setFailed('')
    if (wanted) lookFolder(http, { path, kind }).then((l) => { if (on) setLook(l) }, (e) => { if (on) setFailed(why(e)) })
    return () => { on = false }
  }, [http, path, kind, wanted])
  const other = look?.suggests && look.suggests !== kind ? (look.suggests as LibraryKind) : null
  return (
    <div className="al-look">
      <h4><bdi>{lastName(path)}</bdi></h4>
      {failed ? <p role="alert">{failed}</p> : !wanted ? (
        <>
          <p className="muted">{ask ? t('Not looked into yet. Tick a folder, or look into this one.') : t('Looking at what is in it…')}</p>
          {ask && <Button size="sm" onClick={() => setWanted(true)}>{t('Look at what is in it')}</Button>}
        </>
      ) : !look ? (
        <>
          <p className="muted" role="status">{t('Looking at what is in it…')}</p>
          <Button size="sm" onClick={() => setWanted(false)}>{t('Stop')}</Button>
        </>
      ) : (
        <>
          <p role="status">{found(look, kind)}</p>
          {look.sample.length > 0 && <ul>{look.sample.map((n) => <li key={n}><bdi>{n}</bdi></li>)}</ul>}
          {other && (
            <div className="al-hint">
              <p>{t('This looks like {kind}. Use that instead?', { kind: kindName(other) })}</p>
              <Button size="sm" onClick={() => onSwitch(other)}>{t('Use {kind}', { kind: kindName(other) })}</Button>
            </div>
          )}
        </>
      )}
    </div>
  )
}

/** What all the chosen folders hold between them, for the card. */
function Counted({ folders, kind }: { folders: string[]; kind: LibraryKind }) {
  const { http } = useSession()
  const [words, setWords] = useState('')
  const key = folders.join('\n')
  useEffect(() => {
    let on = true
    setWords('')
    void Promise.all(key.split('\n').map((path) => lookFolder(http, { path, kind }))).then((all) => {
      const sum = all.reduce((a, b) => ({ ...a, videos: a.videos + b.videos, episodes: a.episodes + b.episodes, music: a.music + b.music, photos: a.photos + b.photos, books: a.books + b.books, games: a.games + b.games, other: 0, more: a.more || b.more }))
      if (on) setWords(found({ ...sum, other: 0 }, kind))
    }, () => undefined)
    return () => { on = false }
  }, [http, key, kind])
  return words ? <span>{words}</span> : null
}

/** The home's folders a kind of library is likeliest kept in. */
const PREFER: Partial<Record<LibraryKind, string[]>> = { movies: ['Movies', 'Videos'], shows: ['Movies', 'Videos'], videos: ['Movies', 'Videos'], music: ['Music'], photos: ['Pictures'] }

/** The kinds that come from modules in the store: those on offer and not yet installed. */
const MODULE_FOR: { id: string; kind: LibraryKind }[] = [{ id: 'wittyplay', kind: 'games' }, { id: 'wittyphotos', kind: 'photos' }]

export function AddLibrary({ libraries = [], onDone, onCancel, saveRef, onFilled, onMade }: {
  /** The libraries there are. */
  libraries?: Library[]
  /** Leaves the page, when the person is done. Without it, "Add another" and "Open library" are all there is. */
  onDone?: () => void
  onCancel?: () => void
  /** For a page that saves what is filled in by its own button: saves as this form's button does, and says whether it did. */
  saveRef?: { current: (() => Promise<boolean>) | null }
  /** Whether something is filled in that would be lost by leaving. */
  onFilled?: (filled: boolean) => void
  onMade?: () => void
}) {
  const { http } = useSession()
  const [step, setStep] = useState<1 | 2 | 3 | 4>(1)
  const [kind, setKind] = useState<LibraryKind>('movies')
  const [folders, setFolders] = useState<string[]>([])
  const [open, setOpen] = useState('')
  const [askFirst, setAskFirst] = useState(false)
  const [atTop, setAtTop] = useState(false)
  const browsing = useBrowser()
  const [typed, setTyped] = useState<string | null>(null)
  const [more, setMore] = useState(false)
  const [into, setInto] = useState('')
  const [readOnly, setReadOnly] = useState(false)
  const [watch, setWatch] = useState(true)
  const [useNfo, setUseNfo] = useState(true)
  const [hidden, setHidden] = useState(true)
  const [busy, setBusy] = useState(false)
  const [problem, setProblem] = useState('')
  const [wrong, setWrong] = useState<'name' | 'folders' | ''>('')
  const [made, setMade] = useState<Library | null>(null)
  const root = useRef<HTMLDivElement>(null)
  // Where the folders start on the page, so that they can take what is left of the window and scroll within it.
  const sized = useCallback((el: HTMLDivElement | null) => { el?.style.setProperty('--al-top', Math.round(el.getBoundingClientRect().top + window.scrollY) + 'px') }, [])
  // The kinds modules add. Without the list, the server's own are offered.
  const modules = useReload(() => listModuleKinds(http).then((l) => l.kinds.filter((k) => k.enabled), (): ModuleKind[] => []))
  useChanges(['module'], modules.reload)
  const store = useReload(() => getStore(http).then((s) => s.modules, (): StoreModule[] => []))
  useChanges(['module', 'tasks'], store.reload)

  const named = new Map((modules.value ?? []).map((k) => [k.id as LibraryKind, k.label]))
  const label = (k: LibraryKind) => named.get(k) ?? kindName(k)
  const kinds = [...LIBRARY_KINDS, ...[...named.keys()].filter((k) => !LIBRARY_KINDS.includes(k))]
  const shown = more ? [...COMMON, ...kinds.filter((k) => !COMMON.includes(k))] : COMMON
  const offers = (store.value ?? []).filter((m) => !m.installed && MODULE_FOR.some((x) => x.id === m.id))
  const same = libraries.filter((l) => l.kind === kind)
  const joined = same.find((l) => l.id === into)
  const name = typed ?? (folders.length === 1 && same.length ? capital(lastName(folders[0])) : label(kind))
  const optional = NO_FOLDER.includes(kind)
  const filled = step < 4 && (folders.length > 0 || typed !== null)

  useEffect(() => { onFilled?.(filled) }, [filled]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => () => onFilled?.(false), []) // eslint-disable-line react-hooks/exhaustive-deps
  // Each step starts at its top, with the screen reader on its heading.
  useEffect(() => { if (step > 1) root.current?.querySelector<HTMLElement>('h3')?.focus() }, [step])

  const choose = (k: LibraryKind) => { setKind(k); setInto(''); setProblem(''); setWrong(''); setStep(2) }
  const toggle = (path: string) => { setFolders((was) => was.includes(path) ? was.filter((p) => p !== path) : [...was, path]); setWrong(''); setProblem('') }

  const install = async (module: StoreModule) => {
    try {
      await installFromStore(http, module.id, { withNeeded: true })
      toast(t('Installing {name}. Tasks shows how it’s going.', { name: module.name }))
      store.reload()
    } catch (e) { toast(why(e), { tone: 'danger' }) }
  }

  const save = async (): Promise<boolean> => {
    if (busy) return false
    setProblem('')
    setWrong('')
    if (!folders.length && !optional) { setWrong('folders'); setProblem(t('Choose at least one folder.')); setStep(2); return false }
    if (!joined && !name.trim()) { setWrong('name'); setProblem(t('Type a name for this library.')); setStep(3); focusInvalid(root.current); return false }
    setBusy(true)
    try {
      // Read-only is set before the first scan, so nothing is written there in between.
      if (!readOnly) await askBeside(http, folders)
      let library: Library
      if (joined) library = await addLibraryFolders(http, { name: joined.name, kind, folders, grouping: 'combine' })
      else {
        library = await createLibrary(http, { name: name.trim(), kind, folders })
        if (readOnly) await setLibraryReadOnly(http, library.id, { readOnly: true })
        if (folders.length) await setLibraryWatch(http, library.id, { watch })
        if (NFO_KINDS.has(kind) && !useNfo) await setLibraryNfo(http, library.id, { use: false })
        if (kind === 'commercials' && !hidden) await setLibraryMain(http, library.id, { show: true })
      }
      rememberFolders(folders)
      if (folders.length) await startScan(http, library.id, {}).catch((e) => toast(t('{name} couldn’t be scanned: {why}', { name: library.name, why: why(e) }), { tone: 'danger' }))
      setMade(library)
      setStep(4)
      onMade?.()
      return true
    } catch (e) {
      const field = wrongField(e)
      setProblem(why(e))
      if (field === 'folders') { setWrong('folders'); setStep(2) } else if (field === 'name') { setWrong('name'); setStep(3); focusInvalid(root.current) }
      return false
    } finally {
      setBusy(false)
    }
  }
  if (saveRef) saveRef.current = save
  const submit = (e: FormEvent) => { e.preventDefault(); void save() }
  const again = () => { setStep(1); setFolders([]); setTyped(null); setMade(null); setInto(''); setReadOnly(false); setOpen('') }
  const look = folders.at(-1) ?? open

  const steps = [t('What to add'), t('Where it is'), t('Check and add')]
  return (
    <div className="al" ref={root}>
      {step < 4 && (
        <ol className="al-steps" aria-label={t('Steps')}>
          {steps.map((words, i) => (
            <li key={words} aria-current={step === i + 1 ? 'step' : undefined} className={step > i + 1 ? 'done' : undefined}>
              <button type="button" disabled={step <= i + 1} onClick={() => setStep((i + 1) as 1 | 2 | 3)}><span>{step > i + 1 ? <IconCheck size={14} /> : i + 1}</span>{words}</button>
            </li>
          ))}
        </ol>
      )}

      {step === 1 && (
        <section>
          <h3 tabIndex={-1}>{t('What do you want to add?')}</h3>
          <ul className="al-kinds">
            {shown.map((k) => (
              <li key={k}>
                <button type="button" aria-pressed={kind === k && folders.length > 0 || undefined} onClick={() => choose(k)}>
                  {kindIcon(k)}<b>{label(k)}</b><span>{KIND_LINES()[k] ?? t('Added by a module.')}</span>
                </button>
              </li>
            ))}
          </ul>
          {more && offers.length > 0 && (
            <ul className="al-offers">
              {offers.map((m) => (
                <li key={m.id}><IconPlug /><span><b>{m.name}</b> {m.summary}</span><Button size="sm" onClick={() => void install(m)}>{t('Install {name}', { name: m.name })}</Button></li>
              ))}
            </ul>
          )}
          {(!more || onCancel) && (
            <div className="al-foot">
              {!more && <Button onClick={() => setMore(true)}>{t('More kinds')}</Button>}
              {onCancel && <Button variant="ghost" onClick={onCancel}>{t('Cancel')}</Button>}
            </div>
          )}
        </section>
      )}

      {step < 4 && <p className="al-stepof">{t('Step {at} of {of}', { at: step, of: 3 })}</p>}
      {step === 2 && (
        <section>
          <h3 tabIndex={-1}>{kind === 'music' ? t('Where is your music?') : t('Where are your {kind}?', { kind: label(kind).toLocaleLowerCase() })}</h3>
          <p className="muted">{t('Choose one folder or several on the server. Your files stay where they are.')}</p>
          {wrong === 'folders' && <p className="error" role="alert">{problem}</p>}
          <div className="al-where" ref={sized}>
            <ServerBrowser selected={folders} onToggle={toggle} onAt={(path, ask, top) => { setOpen(path); setAskFirst(!!ask); setAtTop(!!top) }} chooser={false} prefer={PREFER[kind]} />
            <aside aria-label={t('What is chosen')}>
              {folders.length > 0 && (
                <ul className="al-chosen">{folders.map((f) => (
                  <li key={f}><IconFolder /><bdi>{f}</bdi><IconButton size="sm" label={t('Take {name} out', { name: f })} onClick={() => toggle(f)}><IconClose /></IconButton></li>
                ))}</ul>
              )}
              {look ? <Looked key={look} path={look} kind={kind} ask={askFirst && !folders.includes(look)} onSwitch={(k) => { setKind(k); setInto('') }} /> : browsing && <p className="muted">{t('Open a folder to see what the server finds in it.')}</p>}
            </aside>
          </div>
          <div className="al-foot pinned">
            <Button variant="ghost" icon={<IconBack />} onClick={() => setStep(1)}>{t('Back')}</Button>
            {open && !folders.includes(open) && atTop && <Button disabled>{t('Pick a folder inside')}</Button>}
            {open && !folders.includes(open) && !atTop && <Button variant={folders.length ? undefined : 'primary'} icon={<IconFolder />} onClick={() => toggle(open)}>{folders.length ? t('Also choose “{name}”', { name: lastName(open) || open }) : t('Choose “{name}”', { name: lastName(open) || open })}</Button>}
            {(folders.length > 0 || optional) && <Button variant="primary" onClick={() => setStep(3)}>{folders.length ? tn('Continue with {count} folder', 'Continue with {count} folders', folders.length) : t('Continue without a folder')}</Button>}
          </div>
        </section>
      )}

      {step === 3 && (
        <form noValidate onSubmit={submit}>
          <h3 tabIndex={-1}>{t('Check and add')}</h3>
          <div className="al-check">
            <div>
              <div className="al-card" aria-label={t('How it will look')} role="group">
                <div className="al-art">{kindIcon(kind)}</div>
                <b><bdi>{joined ? joined.name : name || label(kind)}</bdi></b>
                <span>{label(kind)}{joined ? ' · ' + tn('{count} title', '{count} titles', joined.titles) : ''}</span>
                <ul>{folders.map((f) => <li key={f}><bdi>{f}</bdi></li>)}</ul>
                {folders.length > 0 && <Counted folders={folders} kind={kind} />}
              </div>
            </div>
            <div className="al-choices">
              {!joined && (
                <Field label={t('Name')} required error={wrong === 'name' ? problem : undefined}>
                  <Input value={name} onChange={(e) => { setTyped(e.target.value); setWrong('') }} maxLength={LIMITS.LibraryInput.name.maxLength} autoComplete="off" />
                </Field>
              )}
              {!joined && folders.length > 0 && (
                <div className="al-choice">
                  <span><b>{t('Watch for new files')}</b><small>{t('What you add to these folders shows up by itself.')}</small></span>
                  <Switch label={t('Watch for new files')} checked={watch} onChange={setWatch} />
                </div>
              )}
              <details className="al-more">
                <summary>{t('More choices')}</summary>
                {same.length > 0 && folders.length > 0 && (
                  <Field label={t('Where the folders go')}>
                    <Select value={into} onChange={(e) => setInto(e.target.value)} options={[{ value: '', label: t('A new library') }, ...same.map((l) => ({ value: l.id, label: t('Add to {name}', { name: l.name }) }))]} />
                  </Field>
                )}
                {!joined && folders.length > 0 && (
                  <div className="al-choice">
                    <span><b>{t('Read-only')}</b><small>{t('Nothing is ever written into these folders.')}</small></span>
                    <Switch label={t('Read-only')} checked={readOnly} onChange={setReadOnly} />
                  </div>
                )}
                {!joined && NFO_KINDS.has(kind) && folders.length > 0 && (
                  <div className="al-choice">
                    <span><b>{t('Use .nfo files from other programs')}</b><small>{t('Titles and details written beside your files are used.')}</small></span>
                    <Switch label={t('Use .nfo files from other programs')} checked={useNfo} onChange={setUseNfo} />
                  </div>
                )}
                {!joined && kind === 'commercials' && (
                  <div className="al-choice">
                    <span><b>{t('Keep out of the menus and Home')}</b><small>{t('It still plays on channels.')}</small></span>
                    <Switch label={t('Keep out of the menus and Home')} checked={hidden} onChange={setHidden} />
                  </div>
                )}
              </details>
              {problem && !wrong && <p className="error" role="alert">{problem}</p>}
            </div>
          </div>
          <div className="al-foot">
            <Button variant="ghost" icon={<IconBack />} onClick={() => setStep(2)}>{t('Back')}</Button>
            <Button type="submit" variant="primary" size="big" busy={busy}>{joined ? t('Add to {name}', { name: joined.name }) : t('Add library')}</Button>
          </div>
        </form>
      )}

      {step === 4 && made && <Reading library={made} onAnother={again} onDone={onDone} />}
    </div>
  )
}

/** What the server is reading of a library just made. */
function Reading({ library, onAnother, onDone }: { library: Library; onAnother: () => void; onDone?: () => void }) {
  const { http } = useSession()
  const { value, reload } = useReload(() => getScan(http, library.id))
  useChanges(['tasks', 'libraries'], reload)
  const reading = !!library.folders?.length && (value?.scanning ?? true)
  useEffect(() => {
    if (!reading) return
    const timer = window.setInterval(() => { if (!document.hidden) reload() }, 1500)
    return () => window.clearInterval(timer)
  }, [reading, reload])
  const p = value?.progress
  return (
    <section className="al-reading">
      <div className="al-art">{kindIcon(library.kind)}</div>
      <h3 tabIndex={-1}>{reading ? t('Reading {name}', { name: library.name }) : t('{name} is ready', { name: library.name })}</h3>
      <p role="status">{reading ? (p ? p.phaseWords : t('Waiting to be scanned')) : value?.result ?? t('The library has been added.')}</p>
      {reading && <progress max={p?.total || undefined} value={p?.total ? p.done : undefined} aria-label={t('Reading {name}', { name: library.name })} />}
      {reading && !!p?.total && <p className="muted">{p.done} / {p.total}</p>}
      <div className="al-foot">
        <Button variant="ghost" onClick={onAnother}>{t('Add another')}</Button>
        <LinkButton variant="primary" to={'/library/' + encodeURIComponent(library.id)}>{t('Open library')}</LinkButton>
        {onDone && <Button onClick={onDone}>{t('Done')}</Button>}
      </div>
    </section>
  )
}
