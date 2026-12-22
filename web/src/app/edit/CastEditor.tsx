// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The cast and crew of one film, video, show or episode, edited by hand. Saving writes the whole list and keeps it from
// every refresh; going back to what was found asks first. Both can be undone.

import { useEffect, useRef, useState } from 'react'
import { t } from '../../i18n'
import { IconDown, IconTrash, IconUp } from '../../icons'
import { Button, IconButton } from '../../ui/Button'
import { Field, Input, Select } from '../../ui/Field'
import { ask, Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { getTitleCredits, LIMITS, resetTitleCredits, setTitleCredits, type TitleCredits, type TitleCreditsSaved } from '../api/client.generated'
import { useSession } from '../session'
import { why } from '../words'
import { undoBatches, Waiting } from './common'
import { changed, inputOf, isCrew, linesOf, moved, neighbour, newLine, type CastLine } from './castModel.ts'

export function CastEditor({ id, close, onChanged }: { id: string; close: () => void; onChanged?: () => void }) {
  const { http } = useSession()
  const [found, setFound] = useState<TitleCredits | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [n, setN] = useState(0)
  useEffect(() => {
    let live = true
    setFailed(null)
    getTitleCredits(http, id).then((c) => { if (live) setFound(c) }, (e) => { if (live) setFailed(e) })
    return () => { live = false }
  }, [http, id, n])
  if (!found) return <Waiting heading={t('Cast and crew')} failed={failed} retry={() => setN((x) => x + 1)} close={close} />
  return <Form id={id} found={found} close={close} onChanged={onChanged} />
}

function Form({ id, found, close, onChanged }: { id: string; found: TitleCredits; close: () => void; onChanged?: () => void }) {
  const { http } = useSession()
  const [lines, setLines] = useState(() => linesOf(found.credits))
  const [dirty, setDirty] = useState(false)
  const [checked, setChecked] = useState(false)
  const [busy, setBusy] = useState<'' | 'save' | 'reset'>('')
  const [err, setErr] = useState('')
  const box = useRef<HTMLDivElement>(null)
  // The line just added takes the focus.
  const added = useRef(-1)
  useEffect(() => {
    if (added.current < 0) return
    box.current?.querySelector<HTMLInputElement>(`[data-line="${added.current}"] input`)?.focus()
    added.current = -1
  }, [lines])
  const edit = (next: CastLine[]) => { setLines(next); setDirty(true); setErr('') }
  const add = (role: 'cast' | 'crew') => {
    const next = newLine(lines, role)
    added.current = Math.max(...next.map((l) => l.key))
    edit(next)
  }
  const done = (r: TitleCreditsSaved, said: string) => {
    onChanged?.()
    toast(said, { action: { label: t('Undo'), run: () => void undoBatches(http, r.batch, onChanged) } })
    close()
  }
  const save = async () => {
    if (busy) return
    if (lines.some((l) => !l.name.trim())) { setChecked(true); setErr(t('Every line needs a name.')); return }
    setBusy('save'); setErr('')
    try { done(await setTitleCredits(http, id, { credits: inputOf(lines) }), t('Cast and crew saved')) } catch (e) { setErr(why(e)) } finally { setBusy('') }
  }
  const reset = async () => {
    if (busy || !await ask({ title: t('Go back to what was found?'), body: t('Your changes to the cast and crew are replaced by what the sources said. If they said nothing, the list is empty until the next scan.'), confirm: t('Go back'), danger: true })) return
    setBusy('reset'); setErr('')
    try { done(await resetTitleCredits(http, id), t('Back to what was found')) } catch (e) { setErr(why(e)) } finally { setBusy('') }
  }
  const askClose = async () => {
    if (!dirty || await ask({ title: t('Discard your changes?'), body: t('You have changes that aren’t saved.'), confirm: t('Discard them'), cancel: t('Keep editing'), danger: true })) close()
  }
  const row = (l: CastLine, at: number) => {
    const who = l.name.trim() || t('New person')
    return (
      <li key={l.key} data-line={l.key}>
        <div className="te-row te-grow">
          <Field label={t('Name')} error={checked && !l.name.trim() ? t('Type a name.') : undefined}>
            <Input value={l.name} maxLength={LIMITS.TitleCreditInput.name.maxLength} onChange={(e) => edit(changed(lines, l.key, { name: e.target.value }))} />
          </Field>
          <Field label={t('Part')}>
            <Select value={l.role} onChange={(e) => edit(changed(lines, l.key, { role: e.target.value }))}
              options={[{ value: 'cast', label: t('Cast') }, { value: 'guest', label: t('Guest') }, { value: 'crew', label: t('Crew') }]} />
          </Field>
          {isCrew(l.role) ? <>
            <Field label={t('Job')}><Input value={l.job} maxLength={LIMITS.TitleCreditInput.job.maxLength} onChange={(e) => edit(changed(lines, l.key, { job: e.target.value }))} /></Field>
            <Field label={t('Department')}><Input value={l.department} maxLength={LIMITS.TitleCreditInput.department.maxLength} onChange={(e) => edit(changed(lines, l.key, { department: e.target.value }))} /></Field>
          </> : <Field label={t('Character')}><Input value={l.character} maxLength={LIMITS.TitleCreditInput.character.maxLength} onChange={(e) => edit(changed(lines, l.key, { character: e.target.value }))} /></Field>}
        </div>
        <IconButton size="sm" label={t('Move {name} up', { name: who })} disabled={neighbour(lines, at, -1) < 0} onClick={() => edit(moved(lines, at, -1))}><IconUp size={16} /></IconButton>
        <IconButton size="sm" label={t('Move {name} down', { name: who })} disabled={neighbour(lines, at, 1) < 0} onClick={() => edit(moved(lines, at, 1))}><IconDown size={16} /></IconButton>
        <IconButton size="sm" label={t('Remove {name}', { name: who })} onClick={() => edit(lines.filter((x) => x.key !== l.key))}><IconTrash size={16} /></IconButton>
      </li>
    )
  }
  const group = (crew: boolean, title: string, addLabel: string) => (
    <section className="te-section" aria-label={title}>
      <h3>{title}</h3>
      <ul className="te-list">{lines.map((l, at) => (isCrew(l.role) === crew ? row(l, at) : null))}</ul>
      <div><Button size="sm" disabled={lines.length >= LIMITS.TitleCreditsInput.credits.maxItems} onClick={() => add(crew ? 'crew' : 'cast')}>{addLabel}</Button></div>
    </section>
  )
  return (
    <Dialog title={t('Cast and crew')} size="wide" onClose={() => void askClose()}
      actions={<>
        {found.edited && <Button variant="ghost" busy={busy === 'reset'} disabled={!!busy} onClick={() => void reset()}>{t('Go back to what was found')}</Button>}
        <Button variant="ghost" onClick={() => void askClose()}>{t('Cancel')}</Button>
        <Button variant="primary" busy={busy === 'save'} disabled={!dirty || !!busy} onClick={() => void save()}>{t('Save')}</Button>
      </>}>
      <div ref={box} className="te-stack">
        <p className="muted">{found.edited ? t('Edited by hand, and kept from every refresh.') : t('Once you save a change, no refresh writes over this list.')}</p>
        {group(false, t('Cast'), t('Add to the cast'))}
        {group(true, t('Crew'), t('Add to the crew'))}
        {err && <p className="error" role="alert">{err}</p>}
      </div>
    </Dialog>
  )
}
