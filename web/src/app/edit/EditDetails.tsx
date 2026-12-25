// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Edit details (WEB-661): every field the server's editor gives for a film, show or episode. A changed field becomes
// locked, so a refresh doesn't write over it. Choosing a match or a picture happens at once and can be undone;
// what is typed waits for Save.

import { useEffect, useState, type KeyboardEvent } from 'react'
import { useNavigate } from 'react-router-dom'
import { t } from '../../i18n'
import { IconLock, IconRefresh, IconTrash, IconUnlock } from '../../icons'
import { Button, IconButton } from '../../ui/Button'
import { Field, Input, Select, Textarea } from '../../ui/Field'
import { ask, Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { editTitle, getTitleEditor, moveTitle, removeTitle, revertTitleField, type TitleEditor, type TitleField } from '../api/client.generated'
import { useMe, useSession } from '../session'
import { why } from '../words'
import { AdminOnly, Tokens, undoBatches, useTitleTarget, Waiting, type Title, type TitleProps } from './common'
import { ArtworkPicker } from './ArtworkPicker'
import { CastEditor } from './CastEditor'
import { MatchPanel } from './MatchPanel'
import { clock, isArtField, isListField, isNumberField, isTimeField, joinOf, listOf, lockedAfter, nothingIn, problemOf, mayChooseKind, secondsOf, titleAddress, titleEdit } from './rules.ts'
import { setKind } from './titleKind.ts'

export function EditDetails(props: TitleProps) {
  return <AdminOnly heading={t('Edit details')} close={props.close}><Loaded {...props} /></AdminOnly>
}

function Loaded({ itemId, close, onChanged }: TitleProps) {
  const { http } = useSession()
  const target = useTitleTarget(itemId)
  const [ed, setEd] = useState<TitleEditor | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [n, setN] = useState(0)
  const title = target.title
  useEffect(() => {
    if (!title) return
    let live = true
    getTitleEditor(http, title.target, title.id).then((e) => { if (live) { setEd(e); setFailed(null) } }, (e) => { if (live) setFailed(e) })
    return () => { live = false }
  }, [http, title, n])
  if (!title || !ed) return <Waiting heading={t('Edit details')} failed={target.failed || failed} retry={() => { target.retry(); setN((x) => x + 1) }} close={close} />
  return <Form title={title} ed={ed} setEd={setEd} close={close} onChanged={onChanged} />
}

function Form({ title, ed, setEd, close, onChanged }: { title: Title; ed: TitleEditor; setEd: (e: TitleEditor) => void; close: () => void; onChanged?: () => void }) {
  const { http } = useSession()
  const me = useMe()
  const navigate = useNavigate()
  const [draft, setDraft] = useState<Record<string, string>>({})
  const [locks, setLocks] = useState<Record<string, boolean>>({})
  // Times as typed, until they read as a time.
  const [times, setTimes] = useState<Record<string, string>>({})
  const [err, setErr] = useState('')
  const [busy, setBusy] = useState(false)
  const [undo, setUndo] = useState('')
  const [art, setArt] = useState('')
  const [cast, setCast] = useState(false)

  const edit = titleEdit(ed.fields, draft, locks)
  const badTime = Object.values(times).some((s) => Number.isNaN(secondsOf(s)))
  const dirty = !nothingIn(edit) || badTime
  const set = (name: string, value: string) => setDraft((d) => ({ ...d, [name]: value }))
  const forget = (names: string[]) => {
    const without = <T,>(m: Record<string, T>) => Object.fromEntries(Object.entries(m).filter(([k]) => !names.includes(k)))
    setDraft(without); setLocks(without); setTimes(without)
  }
  // Something changed at once: show the new state, and keep what is typed elsewhere.
  const applied = (next: TitleEditor, batch?: string) => {
    forget(next.fields.filter((f) => f.value !== ed.fields.find((o) => o.name === f.name)?.value).map((f) => f.name))
    setEd(next); setUndo(batch ?? ''); setErr(''); onChanged?.()
  }
  const run = async (what: () => Promise<void>) => {
    setBusy(true); setErr('')
    try { await what() } catch (e) { setErr(why(e)) } finally { setBusy(false) }
  }

  const problems: Record<string, string> = {}
  for (const f of ed.fields) {
    const p = f.name in draft ? problemOf(f.name, draft[f.name]) : null
    const typed = times[f.name]
    if (typed !== undefined && Number.isNaN(secondsOf(typed))) problems[f.name] = t('Type a time as minutes and seconds, such as 1:05.')
    else if (p === 'title') problems[f.name] = t('A title is needed.')
    else if (p === 'year') problems[f.name] = t('A year has four digits.')
    else if (p === 'rating') problems[f.name] = t('A score is a number from 0 to 10.')
    else if (p) problems[f.name] = t('Type a whole number.')
  }
  const save = () => {
    if (busy || !dirty || Object.keys(problems).length) return
    void run(async () => {
      const r = await editTitle(http, title.target, title.id, edit)
      onChanged?.()
      toast(t('Saved'), { action: { label: t('Undo'), run: () => void undoBatches(http, r.batch, onChanged) } })
      close()
    })
  }
  const askClose = async () => {
    if (!dirty || await ask({ title: t('Discard your changes?'), body: t('You have changes that aren’t saved.'), confirm: t('Discard them'), cancel: t('Keep editing'), danger: true })) close()
  }
  const revert = (name: string) => run(async () => {
    const r = await revertTitleField(http, title.target, title.id, { field: name })
    forget([name]); applied(r.editor, r.batch)
  })
  const lockAll = (on: boolean) => run(async () => {
    const r = await editTitle(http, title.target, title.id, on ? { lockAll: true } : { unlockAll: true })
    setLocks({}); applied(r.editor, r.batch)
    toast(on ? t('Every field is locked') : t('Every field is unlocked'))
  })
  const move = async (library: string) => {
    const to = ed.moveInfo.options.find((o) => o.id === library)
    if (!to || !await ask({ title: t('Move to {name}?', { name: to.name }), body: t('The file stays where it is. Both libraries are told.'), confirm: t('Move') })) return
    await run(async () => { applied(await moveTitle(http, title.target, title.id, { library })); toast(t('Moved to {name}', { name: to.name })) })
  }
  const chooseKind = async (kind: 'movie' | 'show') => {
    const file = setKind
    if (!file || kind === ed.kind) return
    const body = t('{title} is filed differently from now on, at a new address. Scans and modules leave your choice as it is.', { title: ed.name })
    const question = kind === 'show' ? t('Make this a series?') : t('Make this a movie?')
    if (!await ask({ title: question, body, confirm: kind === 'show' ? t('Make it a series') : t('Make it a movie'), cancel: t('Keep it as it is') })) return
    await run(async () => {
      const now = await file(http, title.target, title.id, kind)
      toast(now.kind === 'show' ? t('Now a series') : t('Now a movie'))
      // The old target no longer names it: nothing behind is asked to read it again.
      close()
      void navigate(titleAddress(now.target, now.id ?? title.id), { replace: true })
    })
  }
  const remove = async () => {
    const body = title.target === 'show'
      ? t('{title} and its details leave this library. Its files stay on disk, and a scan won’t bring it back. You can restore it under Fix matches, Removed. What you typed here is not kept and can’t be undone.', { title: ed.name })
      : t('{title} and its details leave this library. Its file stays on disk, and a scan won’t bring it back. You can restore it under Fix matches, Removed. What you typed here is not kept and can’t be undone.', { title: ed.name })
    if (!await ask({ title: t('Take this out of its library?'), body, confirm: t('Take it out'), cancel: t('Keep it'), danger: true })) return
    await run(async () => { await removeTitle(http, title.target, title.id); toast(t('Taken out of the library. Its file is still there.')); onChanged?.(); close() })
  }
  const keys = (e: KeyboardEvent) => { if ((e.ctrlKey || e.metaKey) && (e.key === 's' || e.key === 'Enter')) { e.preventDefault(); save() } }
  const allLocked = ed.fields.every((f) => f.locked)
  const words = ed.fields.filter((f) => !isArtField(f.name))
  const pictures = ed.fields.filter((f) => isArtField(f.name))

  const lockButton = (f: TitleField) => {
    const on = lockedAfter(f, draft[f.name], locks[f.name])
    return (
      <IconButton size="sm" aria-pressed={on} label={on ? t('{label} is locked: nothing can change it', { label: f.label }) : t('Lock {label}', { label: f.label })}
        onClick={() => setLocks((l) => ({ ...l, [f.name]: !on }))}>{on ? <IconLock size={16} /> : <IconUnlock size={16} />}</IconButton>
    )
  }
  const revertButton = (f: TitleField) => f.canRevert && !(f.name in draft) && (
    <Button size="sm" variant="ghost" disabled={busy} icon={<IconRefresh size={14} />} onClick={() => void revert(f.name)}
      aria-label={t('Go back to what {source} said for {field}', { source: f.revertFrom || t('the source'), field: f.label })}>{t('Revert')}</Button>
  )
  const control = (f: TitleField) => {
    const value = draft[f.name] ?? f.value
    if (isListField(f.name)) return <Tokens value={listOf(value)} onChange={(v) => set(f.name, joinOf(v))} label={f.label} />
    if (f.name === 'overview') return <Textarea rows={5} value={value} onChange={(e) => set(f.name, e.target.value)} />
    if (isTimeField(f.name)) {
      return <Input inputMode="numeric" placeholder="0:00" value={times[f.name] ?? (value ? clock(Number(value)) : '')}
        onChange={(e) => {
          const typed = e.target.value, secs = secondsOf(typed)
          setTimes((x) => ({ ...x, [f.name]: typed }))
          if (secs === null) set(f.name, ''); else if (!Number.isNaN(secs)) set(f.name, String(secs))
        }} />
    }
    return <Input inputMode={isNumberField(f.name) ? 'decimal' : undefined} value={value} onChange={(e) => set(f.name, e.target.value)} />
  }
  const from = (f: TitleField) => (f.name in draft && draft[f.name] !== f.value ? t('Not saved yet') : f.source === 'you' ? t('You typed this') : f.sourceLabel ? t('From {source}', { source: f.sourceLabel }) : undefined)

  return (
    <Dialog title={t('Edit details')} description={ed.file} size="wide" onClose={() => void askClose()}
      actions={<>
        {ed.canDelete && <Button variant="ghost" disabled={busy} icon={<IconTrash size={18} />} onClick={() => void remove()}>{t('Take out of library')}</Button>}
        <Button variant="ghost" onClick={() => void askClose()}>{t('Cancel')}</Button>
        <Button variant="primary" busy={busy} disabled={!dirty || Object.keys(problems).length > 0} onClick={save}>{t('Save')}</Button>
      </>}>
      <div className="te-stack" onKeyDown={keys}>
        <MatchPanel title={title} editor={ed} onApplied={applied} />
        <section className="te-section" aria-label={t('Details')}>
          <div className="te-row">
            <h3 className="te-grow">{t('Details')}</h3>
            <Button size="sm" variant="ghost" disabled={busy} icon={allLocked ? <IconUnlock size={16} /> : <IconLock size={16} />} onClick={() => void lockAll(!allLocked)}>{allLocked ? t('Unlock all') : t('Lock all')}</Button>
          </div>
          <p className="muted">{t('A locked field stays as it is: no scan, refresh or new match can change it. Anything you change locks itself.')}</p>
          {ed.introAuto && <p className="muted">{t('The end of the intro was found by the server.')}</p>}
          {words.map((f) => (
            <div key={f.name} className="te-field">
              <Field label={f.label} hint={from(f)} error={problems[f.name]}>{control(f)}</Field>
              <div className="te-tools">{revertButton(f)}{lockButton(f)}</div>
            </div>
          ))}
        </section>
        <section className="te-section" aria-label={t('Cast and crew')}>
          <h3>{t('Cast and crew')}</h3>
          <div><Button size="sm" aria-haspopup="dialog" onClick={() => setCast(true)}>{t('Edit cast and crew')}</Button></div>
        </section>
        {pictures.length > 0 && (
          <section className="te-section" aria-label={t('Artwork')}>
            <h3>{t('Artwork')}</h3>
            <ul className="te-list">
              {pictures.map((f) => (
                <li key={f.name}>
                  <span className="te-grow"><b>{f.label}</b> <span className="muted">{from(f) ?? (f.value ? '' : t('None yet'))}</span></span>
                  <Button size="sm" aria-haspopup="dialog" aria-label={t('Change {what}', { what: f.label })} onClick={() => setArt(f.name)}>{t('Change')}</Button>
                  {revertButton(f)}{lockButton(f)}
                </li>
              ))}
            </ul>
          </section>
        )}
        {mayChooseKind(me, ed.kind, !!setKind) && (
          <section className="te-section" aria-label={t('Movie or series')}>
            <h3>{t('Movie or series')}</h3>
            <Field label={t('Filed as')} hint={dirty ? t('Save your changes first.') : undefined}>
              <Select value={ed.kind} disabled={busy || dirty} onChange={(e) => void chooseKind(e.target.value === 'show' ? 'show' : 'movie')}>
                <option value="movie">{t('Movie')}</option>
                <option value="show">{t('Series')}</option>
              </Select>
            </Field>
          </section>
        )}
        {(ed.moveInfo.can || ed.moveInfo.why) && (
          <section className="te-section" aria-label={t('Organize')}>
            <h3>{t('Organize')}</h3>
            {ed.moveInfo.movedFromName && <p className="muted">{t('Moved here from {name}.', { name: ed.moveInfo.movedFromName })}</p>}
            {ed.moveInfo.can ? (
              <Field label={t('Move to another library')}>
                <Select value="" disabled={busy} onChange={(e) => { if (e.target.value) void move(e.target.value) }}>
                  <option value="">{t('Choose a library')}</option>
                  {ed.moveInfo.options.map((o) => <option key={o.id} value={o.id}>{o.name}</option>)}
                </Select>
              </Field>
            ) : <p className="muted">{ed.moveInfo.why}</p>}
          </section>
        )}
        {undo && <p className="te-row" role="status"><span className="te-grow">{t('Changed.')}</span>
          <Button size="sm" onClick={() => void undoBatches(http, undo, () => { setUndo(''); onChanged?.(); void getTitleEditor(http, title.target, title.id).then((e) => { setEd(e); setDraft({}); setLocks({}); setTimes({}) }) })}>{t('Undo')}</Button></p>}
        {err && <p className="error" role="alert">{err}</p>}
      </div>
      {cast && <CastEditor id={title.id} close={() => setCast(false)} onChanged={onChanged} />}
      {art && <ArtworkPicker itemId={title.target === 'show' ? 'show-' + title.id : title.id} start={art} close={() => setArt('')}
        onChanged={() => { void getTitleEditor(http, title.target, title.id).then((e) => applied(e)) }} />}
    </Dialog>
  )
}
