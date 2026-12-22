// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The places this profile marked in a video or an audiobook: mark the one on show with a note, go to one, delete it.
// A deleted one can be put back straight away, so nothing asks first.

import { useState, type FormEvent } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input } from '../../ui/Field'
import { addBookmark, deleteBookmark, listBookmarks, type Bookmark } from '../api/client.generated'
import { Failed } from '../api/http'
import { useReload } from '../forms'
import { markName } from '../read/bookmarkModel.ts'
import { useSession } from '../session'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { clock } from './media'
import '../read/read.css'

export type Place = { seconds: number; track?: number }

export function TimedBookmarks({ item, here, chapter, go }: {
  /** The title the places are asked for: a video, or the whole audiobook. */
  item: string
  /** The place on show; for an audiobook, `item` here is the chapter's own file. */
  here: () => Place & { item?: string }
  /** The words for a chapter of an audiobook, counted from 0. */
  chapter?: (track: number) => string
  go: (place: Place) => void
}) {
  const { http } = useSession()
  const list = useReload(() => listBookmarks(http, item))
  const [name, setName] = useState('')
  const [busy, setBusy] = useState(false)
  const [said, setSaid] = useState('')
  const [problem, setProblem] = useState('')
  const [gone, setGone] = useState<Bookmark | null>(null)

  const act = async (call: () => Promise<string>) => {
    setBusy(true); setProblem(''); setSaid('')
    try { setSaid(await call()); list.reload() } catch (e) { setProblem(why(e)) }
    setBusy(false)
  }
  const words = (b: Place) => [b.track !== undefined && chapter ? chapter(b.track) : '', clock(b.seconds)].filter(Boolean).join(' · ')
  const add = (e: FormEvent) => {
    e.preventDefault()
    const at = here()
    void act(async () => {
      await addBookmark(http, at.item ?? item, { name: markName(name, words(at)), seconds: at.seconds, ...(at.track === undefined ? {} : { track: at.track }) })
      setName(''); setGone(null)
      return t('Bookmark added')
    })
  }
  const remove = (b: Bookmark) => void act(async () => {
    await deleteBookmark(http, item, b.id)
    setGone(b)
    return t('Bookmark deleted')
  })
  const undo = (b: Bookmark) => void act(async () => {
    await addBookmark(http, item, { name: b.name, seconds: b.seconds ?? 0, ...(b.track === undefined ? {} : { track: b.track }) })
    setGone(null)
    return t('Bookmark added')
  })

  // A title that takes none answers 404: nothing is shown for it.
  if (list.failed instanceof Failed && list.failed.status === 404) return null
  return (
    <div className="rd-marks">
      <form className="rd-search" onSubmit={add}>
        <Field label={t('Note (optional)')}><Input value={name} maxLength={200} onChange={(e) => setName(e.target.value)} /></Field>
        <Button type="submit" busy={busy}>{t('Add bookmark here')}</Button>
      </form>
      {problem && <p role="alert">{problem}</p>}
      <p role="status">{said}</p>
      {gone && <Button variant="ghost" size="sm" disabled={busy} onClick={() => undo(gone)}>{t('Undo')}</Button>}
      {!list.value ? (list.failed ? <LoadFailed what={t('Bookmarks')} why={why(list.failed)} retry={list.reload} /> : <Spinner />)
        : !list.value.bookmarks.length ? <p className="muted">{t('No bookmarks yet.')}</p>
        : (
          <ul className="rd-list">
            {list.value.bookmarks.map((b) => {
              const at = { seconds: b.seconds ?? 0, track: b.track }
              return (
                <li key={b.id} className="rd-search">
                  <button type="button" className="btn ghost rd-entry" onClick={() => go(at)}>
                    <span dir="auto">{b.name}</span><span className="muted">{words(at)}</span>
                  </button>
                  <Button variant="danger" size="sm" disabled={busy} aria-label={t('Delete {name}', { name: b.name })} onClick={() => remove(b)}>{t('Delete')}</Button>
                </li>
              )
            })}
          </ul>
        )}
    </div>
  )
}
