// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the edit dialogs share: the title a dialog was opened for, a picture's address, a list typed as chips, a locked
// door for who may not, and taking a change back.

import { useCallback, useEffect, useState, type ReactNode } from 'react'
import { t, tn } from '../../i18n'
import { IconClose } from '../../icons'
import { Button } from '../../ui/Button'
import { Input } from '../../ui/Field'
import { Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { getItem, previewArtworkPath, undoMetaBatch } from '../api/client.generated'
import { BASE, type Http } from '../api/http'
import { useMe, useSession } from '../session'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { addedTo, mayManage, prefixedShow, type Target } from './rules.ts'
import './edit.css'

/** What every dialog about one title is opened with. onChanged: the page behind should read the title again. */
export type TitleProps = { itemId: string; close: () => void; onChanged?: () => void }

/** kind: what the title is (movie, track…). libraryKind: what kind of library it is in (movies, shows, videos…). */
export type Title = { target: Target; id: string; name: string; kind?: string; libraryKind?: string }

/** Which title a dialog is about, as the /meta routes name it: target (item or show) and id. */
export function useTitleTarget(itemId: string) {
  const { http } = useSession()
  const [title, setTitle] = useState<Title | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [n, setN] = useState(0)
  useEffect(() => {
    let live = true
    setTitle(null); setFailed(null)
    const show = prefixedShow(itemId)
    getItem(http, show ?? itemId).then(
      (i) => { if (live) setTitle({ target: show || i.kind === 'show' ? 'show' : 'item', id: show ?? itemId, name: i.title, kind: i.kind, libraryKind: i.libraryKind }) },
      (e) => { if (live) setFailed(e) },
    )
    return () => { live = false }
  }, [http, itemId, n])
  return { title, failed, retry: useCallback(() => setN((x) => x + 1), []) }
}

/** A dialog that is waiting for something, or couldn't read it. */
export function Waiting({ heading, failed, retry, close }: { heading: string; failed: unknown; retry?: () => void; close: () => void }) {
  return (
    <Dialog title={heading} onClose={close}>
      {failed ? <LoadFailed what={heading} why={why(failed)} retry={retry} /> : <Spinner />}
    </Dialog>
  )
}

/** Draws its children for an administrator, and for anyone else only says they can't. */
export function AdminOnly({ heading, close, children }: { heading: string; close: () => void; children: ReactNode }) {
  if (mayManage(useMe())) return <>{children}</>
  return <Refused heading={heading} close={close} text={t('Only an administrator can do this.')} />
}

export function Refused({ heading, close, text }: { heading: string; close: () => void; text: string }) {
  return (
    <Dialog title={heading} size="sm" onClose={close} actions={<Button variant="primary" onClick={close}>{t('Close')}</Button>}>
      <p role="alert">{text}</p>
    </Dialog>
  )
}

/** The address a picture can be drawn from, before or after it is chosen. */
export const picture = (src: string): string => (src.startsWith('/api/') ? src : BASE + previewArtworkPath({ src }))

export async function undoBatches(http: Http, batch: string, after?: () => void) {
  try {
    const r = await undoMetaBatch(http, { batch })
    after?.()
    toast(tn('{count} change put back', '{count} changes put back', r.undone))
  } catch (e) { toast(why(e), { tone: 'danger' }) }
}

/** A list of short things: chips, with a box for the next one. */
export function Tokens({ value, onChange, label, id, placeholder, ...described }: { value: string[]; onChange: (v: string[]) => void; label?: string; id?: string; placeholder?: string; 'aria-describedby'?: string }) {
  const [text, setText] = useState('')
  const add = (raw: string) => { const next = addedTo(value, raw); if (next.length !== value.length) onChange(next); setText('') }
  return (
    <div className="te-row">
      {value.map((v) => (
        <span key={v} className="chip tag te-token"><bdi>{v}</bdi>
          <button type="button" aria-label={t('Remove {name}', { name: v })} onClick={() => onChange(value.filter((x) => x !== v))}><IconClose size={14} /></button>
        </span>
      ))}
      <Input {...described} id={id} aria-label={label} placeholder={placeholder} value={text}
        onChange={(e) => { if (e.target.value.includes(',')) add(e.target.value); else setText(e.target.value) }}
        onBlur={() => add(text)}
        onKeyDown={(e) => { if (e.key === 'Enter' && text.trim() && !e.ctrlKey && !e.metaKey) { e.preventDefault(); add(text) } }} />
    </div>
  )
}
