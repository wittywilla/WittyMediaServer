// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useRef, useState, type FormEvent } from 'react'
import { t, tn } from '../i18n'
import { Button } from '../ui/Button'
import { Field, Input, Select, Textarea } from '../ui/Field'
import { LIMITS, pickFolder, type Library, type LibraryInput, type LibraryKind } from './api/client.generated'
import { FolderPicker } from './FolderPicker'
import { focusInvalid, wrongField } from './forms'
import { kindName, LIBRARY_KINDS } from './roles'
import { useSession } from './session'
import { why } from './words'

// What setup and Settings both do with a library: a form to describe one, and how one is listed.

// Kinds that can do without a folder of their own: the server says so too (crates/wms-core/src/libraries.rs).
const noFolder: LibraryKind[] = ['anime', 'podcasts', 'radio']

type Problems = { name?: string; kind?: string; folders?: string }

// Whether the browser runs on the server's own computer, where the system's folder window can open. The server says so
// if it has no desktop to show one on.
const atTheServer = () => /^(localhost|127(\.\d+){3}|\[::1\])$/.test(location.hostname)

// One folder to a line, as the person typed them: blank lines and repeats are not folders.
export const foldersOf = (text: string): string[] => [...new Set(text.split(/\r?\n/).map((line) => line.trim()).filter(Boolean))]

// A full path starts at the root of a drive or of the computer: C:\, \\computer\share or /. Where it goes after that is the
// server's to say.
const isFullPath = (path: string) => /^([A-Za-z]:[\\/]|\\\\|\/)/.test(path)

/** Adds a library, or with `library` changes one: its kind can't change, so that stays as it was. */
export function LibraryForm({ library, onSave, onCancel }: { library?: Library; onSave: (input: LibraryInput) => Promise<void>; onCancel?: () => void }) {
  const [name, setName] = useState(library?.name ?? '')
  const [kind, setKind] = useState<LibraryKind>(library?.kind ?? 'movies')
  const [folders, setFolders] = useState((library?.folders ?? []).join('\n'))
  const [problems, setProblems] = useState<Problems>({})
  const [failure, setFailure] = useState('')
  const [busy, setBusy] = useState(false)
  const { http } = useSession()
  const [browsing, setBrowsing] = useState(false)
  const [picking, setPicking] = useState(false)
  const form = useRef<HTMLFormElement>(null)

  const pick = async () => {
    setPicking(true)
    setProblems((p) => ({ ...p, folders: undefined }))
    try {
      const { path } = await pickFolder(http)
      if (path) setFolders((text) => foldersOf(text + '\n' + path).join('\n'))
    } catch (e) {
      setProblems((p) => ({ ...p, folders: why(e) }))
    } finally {
      setPicking(false)
    }
  }

  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (busy) return
    setFailure('')
    const list = foldersOf(folders)
    const found: Problems = {}
    if (!name.trim()) found.name = t('Type a name for this library.')
    if (!list.length && !noFolder.includes(kind)) found.folders = t('Type the full path of at least one folder.')
    else if (list.length > LIMITS.LibraryInput.folders.maxItems) found.folders = tn('A library can have up to {count} folder.', 'A library can have up to {count} folders.', LIMITS.LibraryInput.folders.maxItems)
    else if (!list.every(isFullPath)) found.folders = t('Each folder needs its full path, starting from the top of a drive or of the computer.')
    setProblems(found)
    if (found.name || found.folders) { focusInvalid(form.current); return }
    setBusy(true)
    try {
      await onSave({ name: name.trim(), kind, folders: list })
    } catch (e) {
      const field = wrongField(e)
      if (field === 'name' || field === 'kind' || field === 'folders') setProblems({ [field]: why(e) }); else setFailure(why(e))
      focusInvalid(form.current)
    } finally {
      setBusy(false)
    }
  }

  return (<>
    <form ref={form} className="ui-dialog-form" noValidate onSubmit={submit}>
      <Field label={t('Name')} required error={problems.name}>
        <Input value={name} onChange={(e) => setName(e.target.value)} maxLength={LIMITS.LibraryInput.name.maxLength} autoComplete="off" />
      </Field>
      <Field label={t('Kind')} hint={library ? t('A library’s kind can’t be changed.') : undefined} error={problems.kind}>
        <Select value={kind} disabled={!!library} onChange={(e) => setKind(e.target.value)} options={LIBRARY_KINDS.map((k) => ({ value: k, label: kindName(k) }))} />
      </Field>
      <Field label={t('Folders')} required={!noFolder.includes(kind)} hint={t('The full path of each folder on the server’s computer, one on each line.')} error={problems.folders}>
        <Textarea value={folders} onChange={(e) => setFolders(e.target.value)} rows={4} spellCheck={false} autoCapitalize="off" autoComplete="off" />
      </Field>
      <div className="app-actions">
        {atTheServer() && <Button size="sm" busy={picking} onClick={() => void pick()}>{picking ? t('Waiting for the folder window…') : t('Choose folder…')}</Button>}
        <Button size="sm" onClick={() => setBrowsing(true)}>{t('Browse')}</Button>
      </div>
      {failure && <div className="error" role="alert">{failure}</div>}
      <div className="actions app-actions">
        {onCancel && <Button variant="ghost" onClick={onCancel}>{t('Cancel')}</Button>}
        <Button type="submit" variant="primary" busy={busy}>{library ? t('Save') : t('Add a library')}</Button>
      </div>
    </form>
    {browsing && <FolderPicker onClose={() => setBrowsing(false)} onPick={(path) => { setFolders((was) => foldersOf(was + '\n' + path).join('\n')); setBrowsing(false) }} />}
  </>)
}

/** The folders of a library, as the old app lists them. */
export function Folders({ library }: { library: Library }) {
  if (!library.folders?.length) return null
  return <ul className="app-paths">{library.folders.map((f) => <li key={f}><bdi>{f}</bdi></li>)}</ul>
}
