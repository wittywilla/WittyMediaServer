// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useRef, useState, type FormEvent } from 'react'
import { t, tn } from '../i18n'
import { IconClose, IconFolder } from '../icons'
import { Button, IconButton } from '../ui/Button'
import { Field, Input, Select, Textarea } from '../ui/Field'
import { LIMITS, listModuleKinds, type Library, type LibraryGrouping, type LibraryInput, type LibraryKind, type ModuleKind } from './api/client.generated'
import { FolderPicker } from './FolderPicker'
import { focusInvalid, wrongField } from './forms'
import { kindName, LIBRARY_KINDS } from './roles'
import { useSession } from './session'
import { why } from './words'

// What setup and Settings both do with a library: a form to describe one, and how one is listed.

// Kinds that can do without a folder of their own: the server says so too (crates/wms-core/src/libraries.rs).
const noFolder: LibraryKind[] = ['anime', 'podcasts', 'radio']

// What each kind holds, to choose by.
const KIND_HINTS = (): Record<string, string> => ({
  movies: t('Movie files. Disc images of movies can go here too.'),
  shows: t('Series in season folders, disc images of a series too.'),
  discs: t('Disc images: movies and series with their menus, and audio CDs.'),
  anime: t('Series with anime information.'),
  music: t('Albums and songs.'),
  audiobooks: t('Books to listen to, by chapter.'),
  podcasts: t('Feeds you follow, and episode files. The folder holds downloads.'),
  books: t('Books and comics.'),
  videos: t('Your own videos. Nothing is looked up online.'),
  photos: t('A timeline, albums and a map of your pictures. The Photos module adds more.'),
  shorts: t('A feed of short upright videos.'),
  channels: t('An archive of creators’ videos, by channel.'),
  musicvideos: t('Music videos and live recordings by artist.'),
  radio: t('Internet radio stations. No folder is needed.'),
  commercials: t('Your own adverts and bumpers for TV channels. They stay out of Home and search unless you turn that on.'),
  games: t('Your own game files, by console.'),
})

type Problems = { name?: string; kind?: string; folders?: string }

// One folder to a line, as the person typed them: blank lines and repeats are not folders.
export const foldersOf = (text: string): string[] => [...new Set(text.split(/\r?\n/).map((line) => line.trim()).filter(Boolean))]

// A full path starts at the root of a drive or of the computer: C:\, \\computer\share or /. Where it goes after that is the
// server's to say.
const isFullPath = (path: string) => /^([A-Za-z]:[\\/]|\\\\|\/)/.test(path)

/** Adds a library, or with `library` changes one: its kind can't change, so that stays as it was. */
export function LibraryForm({ library, onSave, onCancel, join, saveRef, onFilled }: {
  library?: Library; onSave: (input: LibraryInput, grouping?: LibraryGrouping) => Promise<void>; onCancel?: () => void
  /** When adding: the libraries there are, and what the server does with a folder of a kind there is already. */
  join?: { libraries: Library[]; grouping: LibraryGrouping }
  /** For a page that saves what is filled in by its own button: saves as the form's button does, and says whether it did. */
  saveRef?: { current: (() => Promise<boolean>) | null }
  /** Whether something is filled in that would be lost by leaving. */
  onFilled?: (filled: boolean) => void
}) {
  const [kind, setKind] = useState<LibraryKind>(library?.kind ?? 'movies')
  // Its name is its kind's until someone types another.
  const [typed, setTyped] = useState<string | null>(library?.name ?? null)
  const [folders, setFolders] = useState((library?.folders ?? []).join('\n'))
  const [problems, setProblems] = useState<Problems>({})
  const [failure, setFailure] = useState('')
  const [busy, setBusy] = useState(false)
  const { http } = useSession()
  const [browsing, setBrowsing] = useState(false)
  const form = useRef<HTMLFormElement>(null)
  const [chosen, setChosen] = useState<LibraryGrouping | ''>('')
  // The kinds modules add. Without the list, the server's own are offered.
  const [added, setAdded] = useState<ModuleKind[]>([])
  useEffect(() => {
    let live = true
    listModuleKinds(http).then((l) => { if (live) setAdded(l.kinds.filter((k) => k.enabled)) }, () => undefined)
    return () => { live = false }
  }, [http])
  const named = new Map(added.map((k) => [k.id as LibraryKind, k.label]))
  const kinds = [...LIBRARY_KINDS, ...[...named.keys()].filter((k) => !LIBRARY_KINDS.includes(k))]
  const name = typed ?? named.get(kind) ?? kindName(kind)
  const chosenFolders = foldersOf(folders)
  // The oldest of the same kind is the one a folder joins.
  const same = library ? undefined : join?.libraries.filter((l) => l.kind === kind).sort((a, b) => a.createdAt.localeCompare(b.createdAt))[0]
  const grouping = same ? chosen || join!.grouping : undefined
  const filled = chosenFolders.length > 0 || typed !== null || noFolder.includes(kind)
  useEffect(() => { onFilled?.(filled) }, [filled]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => () => onFilled?.(false), []) // eslint-disable-line react-hooks/exhaustive-deps

  const take = (path: string) => {
    setFolders((was) => foldersOf(was + '\n' + path).join('\n'))
    setProblems((p) => ({ ...p, folders: undefined }))
    setBrowsing(false)
  }

  const save = async (): Promise<boolean> => {
    if (busy) return false
    setFailure('')
    const list = foldersOf(folders)
    const found: Problems = {}
    if (!name.trim()) found.name = t('Type a name for this library.')
    if (!list.length && !noFolder.includes(kind)) found.folders = t('Choose at least one folder.')
    else if (list.length > LIMITS.LibraryInput.folders.maxItems) found.folders = tn('A library can have up to {count} folder.', 'A library can have up to {count} folders.', LIMITS.LibraryInput.folders.maxItems)
    else if (!list.every(isFullPath)) found.folders = t('Each folder needs its full path, starting from the top of a drive or of the computer.')
    setProblems(found)
    if (found.name || found.folders) { focusInvalid(form.current); return false }
    setBusy(true)
    try {
      await onSave({ name: name.trim(), kind, folders: list }, grouping)
      return true
    } catch (e) {
      const field = wrongField(e)
      if (field === 'name' || field === 'kind' || field === 'folders') setProblems({ [field]: why(e) }); else setFailure(why(e))
      focusInvalid(form.current)
      return false
    } finally {
      setBusy(false)
    }
  }
  if (saveRef) saveRef.current = save
  const submit = (e: FormEvent) => { e.preventDefault(); void save() }

  return (<>
    <form ref={form} className="ui-dialog-form" noValidate onSubmit={submit}>
      <Field label={t('Kind')} hint={library ? t('A library’s kind can’t be changed.') : KIND_HINTS()[kind]} error={problems.kind}>
        <Select value={kind} disabled={!!library} onChange={(e) => setKind(e.target.value)} options={kinds.map((k) => ({ value: k, label: named.get(k) ?? kindName(k) }))} />
      </Field>
      {same && (
        <Field label={t('Where the folders go')}>
          <Select value={grouping} onChange={(e) => setChosen(e.target.value)} options={[{ value: 'combine', label: t('Into {name}', { name: same.name }) }, { value: 'separate', label: t('A library of their own') }]} />
        </Field>
      )}
      <div className="app-folders" role="group" aria-label={t('Folders')}>
        <span className="ui-field-label">{t('Folders')}{noFolder.includes(kind) && <span className="muted"> {t('(optional)')}</span>}</span>
        {chosenFolders.length > 0 && (
          <ul>{chosenFolders.map((f) => (
            <li key={f}><bdi>{f}</bdi><IconButton size="sm" label={t('Take {name} out', { name: f })} onClick={() => setFolders(chosenFolders.filter((x) => x !== f).join('\n'))}><IconClose /></IconButton></li>
          ))}</ul>
        )}
        <Button icon={<IconFolder />} onClick={() => setBrowsing(true)}>{chosenFolders.length ? t('Choose another folder') : t('Choose a folder')}</Button>
        <details>
          <summary>{t('Type a path instead')}</summary>
          <Field label={t('Folder paths')} hint={t('The full path of each folder on the server’s computer, one on each line.')}>
            <Textarea value={folders} onChange={(e) => setFolders(e.target.value)} rows={3} spellCheck={false} autoCapitalize="off" autoComplete="off" />
          </Field>
        </details>
        {problems.folders && <p className="error" role="alert">{problems.folders}</p>}
      </div>
      {/* Folders that go into a library there is have its name. */}
      {grouping !== 'combine' && (
        <Field label={t('Name')} required error={problems.name}>
          <Input value={name} onChange={(e) => setTyped(e.target.value)} maxLength={LIMITS.LibraryInput.name.maxLength} autoComplete="off" />
        </Field>
      )}
      {failure && <div className="error" role="alert">{failure}</div>}
      <div className="actions app-actions">
        {onCancel && <Button variant="ghost" onClick={onCancel}>{t('Cancel')}</Button>}
        <Button type="submit" variant={saveRef && filled ? undefined : 'primary'} busy={busy}>{library ? t('Save') : saveRef && filled ? t('Add and choose another') : t('Add a library')}</Button>
      </div>
    </form>
    {browsing && <FolderPicker onClose={() => setBrowsing(false)} onPick={take} />}
  </>)
}

/** The folders of a library, as the old app lists them. */
export function Folders({ library }: { library: Library }) {
  if (!library.folders?.length) return null
  return <ul className="app-paths">{library.folders.map((f) => <li key={f}><bdi>{f}</bdi></li>)}</ul>
}
