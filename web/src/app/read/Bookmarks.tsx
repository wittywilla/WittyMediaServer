// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The places this profile marked in a book or comic: mark the one on show, go to one, rename it, delete it.

import { useState, type FormEvent } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input } from '../../ui/Field'
import { ask, Sheet } from '../../ui/Overlay'
import { addBookmark, deleteBookmark, listBookmarks, renameBookmark, type Bookmark } from '../api/client.generated'
import { useReload } from '../forms'
import { useSession } from '../session'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { deleteIfSure, markName, markOf, placeOf } from './bookmarkModel.ts'

export function Bookmarks({ item, here, describe, go, close }: {
  item: string
  /** The place on show, in the reader's own number. */
  here: () => number
  /** A place in words, such as "Page 4". */
  describe: (position: number) => string
  go: (position: number) => void
  close: () => void
}) {
  const { http } = useSession()
  const list = useReload(() => listBookmarks(http, item))
  const [name, setName] = useState('')
  const [editing, setEditing] = useState<{ id: string; name: string } | null>(null)
  const [busy, setBusy] = useState(false)
  const [said, setSaid] = useState('')
  const [problem, setProblem] = useState('')

  const act = async (call: () => Promise<string | void>) => {
    setBusy(true); setProblem(''); setSaid('')
    try { const done = await call(); if (done) { setSaid(done); list.reload() } } catch (e) { setProblem(why(e)) }
    setBusy(false)
  }
  const add = (e: FormEvent) => {
    e.preventDefault()
    const position = here()
    void act(async () => {
      await addBookmark(http, item, { name: markName(name, describe(position)), positionMs: markOf(position) })
      setName('')
      return t('Bookmark added')
    })
  }
  const rename = (e: FormEvent) => {
    e.preventDefault()
    const to = editing
    if (!to || !to.name.trim()) return
    void act(async () => {
      await renameBookmark(http, item, to.id, { name: markName(to.name, '') })
      setEditing(null)
      return t('Bookmark renamed')
    })
  }
  const remove = (b: Bookmark) => void act(async () => {
    const gone = await deleteIfSure(
      () => ask({ title: t('Delete the bookmark “{name}”?', { name: b.name }), confirm: t('Delete'), danger: true }),
      () => deleteBookmark(http, item, b.id),
    )
    if (gone) return t('Bookmark deleted')
  })

  return (
    <Sheet title={t('Bookmarks')} onClose={close}>
      <form className="rd-search" onSubmit={add}>
        <Field label={t('Name (optional)')}><Input value={name} maxLength={200} onChange={(e) => setName(e.target.value)} /></Field>
        <Button type="submit" busy={busy}>{t('Add bookmark here')}</Button>
      </form>
      {problem && <p role="alert">{problem}</p>}
      <p role="status">{said}</p>
      {!list.value ? (list.failed ? <LoadFailed what={t('Bookmarks')} why={why(list.failed)} retry={list.reload} /> : <Spinner />)
        : !list.value.bookmarks.length ? <p className="muted">{t('No bookmarks in this book yet.')}</p>
        : (
          <ul className="rd-list">
            {list.value.bookmarks.map((b) => (
              <li key={b.id}>
                {editing?.id === b.id ? (
                  <form className="rd-search" onSubmit={rename}>
                    <Field label={t('Name')}><Input value={editing.name} maxLength={200} autoFocus onChange={(e) => setEditing({ id: b.id, name: e.target.value })} /></Field>
                    <Button type="submit" busy={busy} disabled={!editing.name.trim()}>{t('Save')}</Button>
                    <Button variant="ghost" onClick={() => setEditing(null)}>{t('Cancel')}</Button>
                  </form>
                ) : (
                  <div className="rd-search">
                    <button type="button" className="btn ghost rd-entry" onClick={() => { close(); go(placeOf(b.positionMs ?? 0)) }}>
                      <span dir="auto">{b.name}</span><span className="muted">{describe(placeOf(b.positionMs ?? 0))}</span>
                    </button>
                    <Button variant="ghost" size="sm" aria-label={t('Rename {name}', { name: b.name })} onClick={() => setEditing({ id: b.id, name: b.name })}>{t('Rename')}</Button>
                    <Button variant="danger" size="sm" disabled={busy} aria-label={t('Delete {name}', { name: b.name })} onClick={() => remove(b)}>{t('Delete')}</Button>
                  </div>
                )}
              </li>
            ))}
          </ul>
        )}
    </Sheet>
  )
}
