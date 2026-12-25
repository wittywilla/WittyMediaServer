// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The subtitles of a film or an episode: all it has and where each comes from, and the files kept in its .wittyinfo,
// which can be added, described, renamed, downloaded and removed. A change is made at once; a name being typed and a
// file that couldn't be sent are kept on the device (useDraft).

import { useRef, useState, type ChangeEvent, type FormEvent } from 'react'
import { languageNameHere, t } from '../../i18n'
import { IconDownload, IconEdit, IconPlus, IconTrash } from '../../icons'
import { LANGUAGES } from '../../languages'
import { Button } from '../../ui/Button'
import { Field, Input, Select } from '../../ui/Field'
import { Notice } from '../../ui/Notice'
import { ask } from '../../ui/Overlay'
import { Frame } from './Frame'
import { deleteWittyinfoSubtitle, editWittyinfoSubtitle, getWittyinfoSubtitlePath, listWittyinfoSubtitles, putWittyinfoSubtitle, useWittyinfoAnyway as forceWittyinfo, type WittyInfo, type WittyInfoSubtitle } from '../api/client.generated'
import { BASE } from '../api/http'
import { useReload } from '../forms'
import { saveFile } from '../screens/files'
import { useSession } from '../session'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { AdminOnly } from './common'
import { DraftOffer } from './DraftOffer'
import { keptWords } from './keptWords.ts'
import { guessKind, guessLanguage, keptName, readText, refusedFile, type Refusal } from './subtitleFiles.ts'
import { useDraft } from './useDraft'
import './edit.css'

type Adding = { fileName: string; name: string; text: string; language: string; kind: string }
/** A row's changes not yet saved: nothing is sent until Save, so arrowing through a list changes nothing. */
type Row = { language?: string; kind?: string; label?: string }
type Unsaved = { adding: Adding | null; rows: Record<string, Row> }

export function SubtitlesDialog({ itemId, close }: { itemId: string; close: () => void }) {
  return <AdminOnly heading={t('Subtitles')} close={close}><Subtitles itemId={itemId} close={close} /></AdminOnly>
}

const refusalWords = (why: Refusal) => {
  switch (why) {
    case 'type': return t('That is not a subtitle file. Choose one ending in .srt, .vtt or .ass.')
    case 'big': return t('That file is over 4 MB, the largest a subtitle file may be.')
    case 'empty': return t('That file is empty.')
    case 'encoding': return t('That file is not saved as UTF-8 text. Open it in a text editor, save it as UTF-8 and try again.')
    case 'notSubtitles': return t('No timed lines were found in that file, so it is not a subtitle file.')
  }
}

const kindName = (kind: string) => {
  switch (kind) {
    case 'full': return t('Normal')
    case 'forced': return t('Forced: only foreign-language parts')
    case 'sdh': return t('For the deaf and hard of hearing')
    case 'easy-read': return t('Easy to read')
    case 'signs': return t('Signs and songs')
    case 'commentary': return t('Commentary')
    case 'karaoke': return t('Karaoke')
    default: return kind
  }
}

const savedWords = (answer: WittyInfo) => keptWords(answer.keptBecause, 'video') ?? (answer.origin === 'file' ? t('Saved beside the video.') : t('Saved. The server keeps it.'))

function Subtitles({ itemId, close }: { itemId: string; close: () => void }) {
  const { http } = useSession()
  const list = useReload(() => listWittyinfoSubtitles(http, 'item', itemId))
  const [adding, setAdding] = useState<Adding | null>(null)
  const [rows, setRows] = useState<Record<string, Row>>({})
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const picker = useRef<HTMLInputElement>(null)
  const dirty = !!adding || Object.keys(rows).length > 0
  const keeper = useDraft<Unsaved>('subtitles.' + itemId, { adding, rows }, dirty)

  const run = async (what: () => Promise<WittyInfo>) => {
    setBusy(true); setError(''); setNotice('')
    try { setNotice(savedWords(await what())); list.reload(); return true } catch (e) { setError(why(e)); return false } finally { setBusy(false) }
  }
  const send = async (a: Adding) => {
    setAdding(a)
    const sent = await run(() => putWittyinfoSubtitle(http, 'item', itemId, a.name, new TextEncoder().encode(a.text), 'application/octet-stream',
      { language: a.language || undefined, forced: a.kind === 'forced' || undefined, sdh: a.kind === 'sdh' || undefined }))
    if (sent) setAdding(null)
  }
  const picked = async (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0]
    e.target.value = ''
    if (!file || !list.value) return
    setError(''); setNotice('')
    // Its size is looked at before it is read.
    const early = refusedFile(file.name, file.size)
    if (early) { setError(refusalWords(early)); return }
    let read
    try { read = readText(file.name, new Uint8Array(await file.arrayBuffer())) } catch (x) { setError(why(x)); return }
    if ('refused' in read) { setError(refusalWords(read.refused)); return }
    const taken = list.value.subtitles.filter((s) => s.from === 'info').map((s) => s.name)
    await send({ fileName: file.name, name: keptName(file.name, taken), text: read.text, language: guessLanguage(file.name), kind: guessKind(file.name) })
  }
  const change = (s: WittyInfoSubtitle, to: { language?: string; kind?: string; label?: string }) => run(() => editWittyinfoSubtitle(http, 'item', itemId, s.name, to))
  const drop = (name: string) => setRows((r) => Object.fromEntries(Object.entries(r).filter(([k]) => k !== name)))
  const set = (s: WittyInfoSubtitle, to: Row) => setRows((r) => ({ ...r, [s.name]: { ...r[s.name], ...to } }))
  const keep = async (e: FormEvent, s: WittyInfoSubtitle) => {
    e.preventDefault()
    const row = rows[s.name]
    if (row && await change(s, { ...row, label: row.label?.trim() })) drop(s.name)
  }
  const remove = async (s: WittyInfoSubtitle) => {
    if (!await ask({ title: t('Remove {name}?', { name: s.label || s.name }), body: t('It is taken out of the title’s .wittyinfo. Download it first if you want to keep a copy.'), confirm: t('Remove'), cancel: t('Keep it'), danger: true })) return
    await run(() => deleteWittyinfoSubtitle(http, 'item', itemId, s.name))
  }
  const askClose = async () => {
    if (!dirty || keeper.kept || await ask({ title: t('Discard your changes?'), body: t('You have changes that aren’t saved.'), confirm: t('Discard them'), cancel: t('Keep editing'), danger: true })) close()
  }

  const languages = (now: string) => [
    { value: '', label: t('Not said') },
    ...LANGUAGES.map(([code]) => ({ value: code, label: languageNameHere(code) })),
    ...(now && !LANGUAGES.some(([c]) => c === now) ? [{ value: now, label: languageNameHere(now) }] : []),
  ]
  const kinds = (now: string) => [...new Set(['full', 'forced', 'sdh', now])].map((k) => ({ value: k, label: kindName(k) }))

  const all = list.value?.subtitles ?? []
  const own = all.filter((s) => s.from === 'info')
  const others = all.filter((s) => s.from !== 'info')

  const draw = () => {
    if (keeper.found) {
      const found = keeper.found
      return <DraftOffer at={found.at} goOn={() => { setAdding(found.value.adding); setRows(found.value.rows ?? {}); keeper.resume() }} startOver={keeper.discard} />
    }
    if (!list.value) return list.failed ? <LoadFailed what={t('Subtitles')} why={why(list.failed)} retry={list.reload} /> : <Spinner />
    return (
      <div className="te-stack">
        {error && <p className="error" role="alert">{error}</p>}
        {notice && <Notice tone="ok">{notice}</Notice>}
        {adding && !busy && (
          <Notice tone="warn" action={<div className="te-row"><Button size="sm" onClick={() => void send(adding)}>{t('Try again')}</Button><Button size="sm" variant="ghost" onClick={() => { setAdding(null); setError('') }}>{t('Don’t add it')}</Button></div>}>
            {t('{name} has not been added yet.', { name: adding.fileName })}
          </Notice>
        )}
        {list.value.otherCut && (
          <Notice tone="warn" action={<Button size="sm" disabled={busy} onClick={() => void run(() => forceWittyinfo(http, 'item', itemId, { use: true }))}>{t('Use it anyway')}</Button>}>
            {t('The title’s .wittyinfo was made for another cut of this video, so its subtitles are not offered while playing.')}
          </Notice>
        )}
        <section className="te-section" aria-label={t('Added to this title')}>
          <h3>{t('Added to this title')}</h3>
          {!own.length && <p className="muted">{t('None yet. Add an SRT, VTT or ASS file of up to 4 MB.')}</p>}
          <ul className="te-list">
            {own.map((s) => {
              const name = s.label || s.name
              const row = rows[s.name]
              const language = row?.language ?? s.language ?? ''
              const kind = row?.kind ?? s.kind
              return (
                <li key={s.name} className="te-sub">
                  <div className="te-row">
                    <span className="te-grow"><b><bdi>{name}</bdi></b> {s.label && <span className="muted"><bdi>{s.name}</bdi></span>}</span>
                    <Button size="sm" variant="ghost" disabled={busy} icon={<IconEdit size={16} />} aria-label={t('Rename {name}', { name })} aria-expanded={row?.label !== undefined} onClick={() => set(s, { label: row?.label ?? s.label ?? '' })}>{t('Rename')}</Button>
                    <Button size="sm" variant="ghost" icon={<IconDownload size={16} />} aria-label={t('Download {name}', { name })} onClick={() => saveFile(BASE + getWittyinfoSubtitlePath('item', itemId, s.name), s.name)}>{t('Download')}</Button>
                    <Button size="sm" variant="ghost" disabled={busy} icon={<IconTrash size={16} />} aria-label={t('Remove {name}', { name })} onClick={() => void remove(s)}>{t('Remove')}</Button>
                  </div>
                  <form className="te-sub-fields" onSubmit={(e) => void keep(e, s)}>
                    <Field label={t('Language')}><Select value={language} disabled={busy} options={languages(language)} onChange={(e) => set(s, { language: e.target.value })} /></Field>
                    <Field label={t('Kind')}><Select value={kind} disabled={busy} options={kinds(kind)} onChange={(e) => set(s, { kind: e.target.value })} /></Field>
                    {row?.label !== undefined && <Field className="te-sub-name" label={t('Name shown in the player')}><Input autoFocus maxLength={200} value={row.label} onChange={(e) => set(s, { label: e.target.value })} /></Field>}
                    {row && <div className="te-row te-sub-name">
                      <Button size="sm" variant="primary" type="submit" busy={busy}>{t('Save')}</Button>
                      <Button size="sm" variant="ghost" onClick={() => drop(s.name)}>{t('Cancel')}</Button>
                    </div>}
                  </form>
                </li>
              )
            })}
          </ul>
          <div><Button variant="primary" busy={busy} icon={<IconPlus size={18} />} onClick={() => picker.current?.click()}>{t('Add a subtitle file')}</Button></div>
          <input ref={picker} type="file" accept=".srt,.vtt,.ass,.ssa" hidden onChange={(e) => void picked(e)} />
        </section>
        {others.length > 0 && (
          <section className="te-section" aria-label={t('Also on this title')}>
            <h3>{t('Also on this title')}</h3>
            <p className="muted">{t('These come with the video or lie beside it, and can’t be changed here.')}</p>
            <ul className="te-list">
              {others.map((s, n) => (
                <li key={s.from + n}>
                  <span className="te-grow"><bdi>{s.name || (s.language ? languageNameHere(s.language) : t('Track {number}', { number: n + 1 }))}</bdi></span>
                  <span className="muted">{[s.language ? languageNameHere(s.language) : t('Language not said'), kindName(s.kind), s.from === 'video' ? t('Inside the video file') : t('Beside the video')].join(' · ')}</span>
                </li>
              ))}
            </ul>
          </section>
        )}
      </div>
    )
  }

  return (
    <Frame title={t('Subtitles')} size="wide" onClose={() => void askClose()} actions={<Button onClick={() => void askClose()}>{t('Close')}</Button>}>
      {draw()}
    </Frame>
  )
}
