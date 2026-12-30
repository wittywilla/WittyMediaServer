// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// "Translations" for a film, an episode, a show, a disc, a song or an album: the words of its .wittyinfo (music:
// .wittyaudio) in other languages, each written beside the original. Everything else in the file is kept. The sums are translationModel.ts.

import { useCallback, useEffect, useState } from 'react'
import { languageNameHere, t } from '../../i18n'
import { IconPlus, IconTrash } from '../../icons'
import { LANGUAGES, UI_LANGUAGES } from '../../languages'
import { Button } from '../../ui/Button'
import { Field, Input, Select, Textarea } from '../../ui/Field'
import { Notice } from '../../ui/Notice'
import { ask } from '../../ui/Overlay'
import { Frame } from './Frame'
import { toast } from '../../ui/Toast'
import { getWittyinfo, putWittyinfo, useWittyinfoAnyway as forceWittyinfo, type WittyInfo } from '../api/client.generated'
import { useSession } from '../session'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { AdminOnly, useTitleTarget, Waiting, type Title, type TitleProps } from './common'
import { DraftOffer } from './DraftOffer'
import { keptWords } from './keptWords.ts'
import { clock } from './rules.ts'
import { addLanguage, changed, GROUPS, progress, read, removeLanguage, rows, say, tagOf, wordOf, write, type Group, type Row, type Work } from './translationModel.ts'
import { useDraft } from './useDraft'
import './translations.css'

const groupName = (g: Group) => {
  switch (g) {
    case 'title': return t('Title and summary')
    case 'more': return t('More about the title')
    case 'scenes': return t('Scenes')
    case 'parts': return t('Parts to skip')
    case 'marks': return t('Content marks')
    case 'pictures': return t('Picture descriptions')
    case 'extras': return t('Extras and subtitles')
    case 'disc': return t('Disc')
    case 'notes': return t('Notes and trivia')
    case 'text': return t('Commentary and transcripts')
  }
}

const fieldName = (field: string) => {
  switch (field) {
    case 'title': return t('Title')
    case 'tagline': return t('Tagline')
    case 'overview': return t('Summary')
    case 'sortTitle': return t('Title to sort by')
    case 'edition': return t('Edition')
    case 'collection': return t('Collection')
    case 'label': return t('Name')
    case 'description': return t('Description')
    case 'note': return t('Note')
    case 'alt': return t('What the picture shows')
    case 'about': return t('About this person')
    default: return t('Text')
  }
}

/** "Scene 2 at 1:05 · Name": which entry a text belongs to. */
function rowName(r: Row) {
  const field = fieldName(r.field)
  if (r.ref === null) return field
  const time = r.at === null ? '' : clock(Math.round(r.at * 10) / 10)
  const which = r.group === 'scenes' ? t('Scene {n}', { n: r.n }) : r.group === 'parts' ? t('Part {n}', { n: r.n }) : t('Entry {n}', { n: r.n })
  return (time ? t('{what} at {time}', { what: which, time }) : which) + ' · ' + field
}

export function TranslationsDialog(props: TitleProps) {
  return <AdminOnly heading={t('Translations')} close={props.close}><Loaded {...props} /></AdminOnly>
}

function Loaded(props: TitleProps) {
  const target = useTitleTarget(props.itemId)
  if (!target.title) return <Waiting heading={t('Translations')} failed={target.failed} retry={target.retry} close={props.close} />
  return <Editor {...props} title={target.title} />
}

function Editor({ title, close, onChanged }: TitleProps & { title: Title }) {
  const { http } = useSession()
  // An album's words are in its folder's file, which the server knows by the album.
  const place = title.kind === 'album' ? 'album' : title.target
  const music = title.kind === 'album' || title.kind === 'track'
  const [info, setInfo] = useState<WittyInfo | null>(null)
  const [saved, setSaved] = useState<Work | null>(null)
  const [work, setWork] = useState<Work | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [error, setError] = useState<unknown>(null)
  const [notice, setNotice] = useState('')
  const [busy, setBusy] = useState(false)
  const [picked, setPicked] = useState('')
  const [adding, setAdding] = useState('')
  const [typed, setTyped] = useState('')
  const [onlyEmpty, setOnlyEmpty] = useState(false)
  // The texts that were empty when "only what is still empty" was ticked, so one doesn't vanish while being written.
  const [empty, setEmpty] = useState<Set<string>>(new Set())

  const load = useCallback(async () => {
    setFailed(null)
    try {
      const got = await getWittyinfo(http, place, title.id)
      const words = read(got.info)
      setInfo(got)
      setSaved(words)
      setWork(words)
    } catch (e) { setFailed(e) }
  }, [http, place, title.id])
  useEffect(() => { void load() }, [load])

  const dirty = !!saved && !!work && changed(saved, work)
  const keeper = useDraft<Work>(`translations.${title.target}.${title.id}`, work, dirty)

  const change = (next: Work) => { setWork(next); setNotice(''); setError(null) }

  const save = async () => {
    if (!work || !saved || busy) return
    setBusy(true); setError(null); setNotice('')
    try {
      const fresh = await getWittyinfo(http, place, title.id)
      const done = await putWittyinfo(http, place, title.id, { info: write(fresh.info, saved, work, fresh.version, music ? 'wittyaudio' : 'wittyinfo') })
      const words = read(done.info)
      setInfo(done)
      setSaved(words)
      setWork(words)
      setNotice(keptWords(done.keptBecause, music ? 'song' : 'video') ?? (done.origin === 'file' ? (music ? t('Saved beside the music.') : t('Saved beside the video.')) : t('Saved. The server keeps it.')))
      onChanged?.()
    } catch (e) { setError(e) }
    setBusy(false)
  }

  const anyway = async () => {
    setBusy(true); setError(null)
    try { await forceWittyinfo(http, place, title.id, { use: true }); await load(); onChanged?.() } catch (e) { setError(e) }
    setBusy(false)
  }

  const tryClose = async () => {
    if (dirty && !keeper.kept && !await ask({ title: t('Close without saving?'), body: t('This device can’t keep your work, so it is lost.'), confirm: t('Close without saving'), cancel: t('Keep editing'), danger: true })) return
    if (dirty && keeper.kept && !keeper.found) toast(t('Not saved yet. Your work is kept on this device.'))
    close()
  }

  const heading = t('Translations')
  const draw = () => {
    if (keeper.found && work) {
      const found = keeper.found
      return <DraftOffer at={found.at} goOn={() => { setWork(found.value); keeper.resume() }} startOver={keeper.discard} />
    }
    if (!work || !info) return failed ? <LoadFailed what={heading} why={why(failed)} retry={() => void load()} /> : <Spinner />

    const all = rows(info.info, info.own, work)
    const codes = Object.keys(work.languages)
    const code = codes.includes(picked) ? picked : codes[0] ?? ''
    const original = work.original ? languageNameHere(work.original) : ''
    const offered = [...new Set([...UI_LANGUAGES, ...LANGUAGES.map(([c]) => c)])].filter((c) => !codes.includes(c) && c !== work.original)
    const other = adding === 'other' ? tagOf(typed) : null
    const wanted = adding === 'other' ? other : adding
    const taken = !!wanted && (codes.includes(wanted) || wanted === work.original)
    const add = () => {
      if (!wanted || taken) return
      change(addLanguage(work, wanted))
      setPicked(wanted); setAdding(''); setTyped(''); setOnlyEmpty(false)
    }
    const drop = async () => {
      if (!await ask({ title: t('Remove {name}?', { name: languageNameHere(code) }), body: music ? t('Everything written in this language is taken out of the .wittyaudio when you save.') : t('Everything written in this language is taken out of the title’s .wittyinfo when you save.'), confirm: t('Remove'), cancel: t('Keep it'), danger: true })) return
      change(removeLanguage(work, code))
    }
    const rowKey = (r: Row) => (r.ref ?? '') + '/' + r.field
    const shown = onlyEmpty ? all.filter((r) => empty.has(rowKey(r))) : all
    const originals = [{ value: '', label: t('Not set') }, ...[...new Set([...offered, ...(work.original ? [work.original] : [])])].map((c) => ({ value: c, label: languageNameHere(c) }))]

    return (
      <div className="te-stack">
        {info.fileError && <Notice tone="warn">{music ? t('The .wittyaudio beside the music can’t be used: {why}', { why: info.fileError }) : t('The .wittyinfo beside the video can’t be used: {why}', { why: info.fileError })}</Notice>}
        {info.match && !info.match.usable && (
          <Notice tone="warn" action={<Button size="sm" disabled={busy || dirty} onClick={() => void anyway()}>{t('Use it anyway')}</Button>}>
            {t('This title’s .wittyinfo was made for another cut of this video, so it is not used while playing.')}
          </Notice>
        )}
        <p className="muted">{t('Write this title’s words in other languages. Someone whose device is in one of them sees those words; what you leave empty stays as the original.')}</p>
        <Field label={t('The original is written in')}>
          <Select value={work.original} onChange={(e) => change({ ...work, original: e.target.value })} options={originals} />
        </Field>

        <section className="te-section" aria-label={t('Languages')}>
          <h3>{t('Languages')}</h3>
          {!codes.length && <p className="muted">{t('None yet. Choose a language below to start.')}</p>}
          <div className="te-row">
            {codes.map((c) => {
              const p = progress(all, work, c)
              return (
                <Button key={c} size="sm" variant={c === code ? 'primary' : 'default'} aria-pressed={c === code} onClick={() => { setPicked(c); setOnlyEmpty(false) }}>
                  {t('{language}: {done} of {total}', { language: languageNameHere(c), done: p.done, total: p.total })}
                </Button>
              )
            })}
          </div>
          <div className="te-row tr-add">
            <Field label={t('Add a language')}>
              <Select value={adding} onChange={(e) => setAdding(e.target.value)}
                options={[{ value: '', label: t('Choose…') }, ...offered.map((c) => ({ value: c, label: languageNameHere(c) })), { value: 'other', label: t('Another language…') }]} />
            </Field>
            {adding === 'other' && (
              <Field label={t('Language code')} hint={t('Such as ca for Catalan or pt-BR.')} error={typed.trim() && !other ? t('That is not a language code.') : undefined}>
                <Input value={typed} dir="ltr" maxLength={35} onChange={(e) => setTyped(e.target.value)} onKeyDown={(e) => { if (e.key === 'Enter') { e.preventDefault(); add() } }} />
              </Field>
            )}
            <Button icon={<IconPlus size={18} />} disabled={!wanted || taken} onClick={add}>{t('Add')}</Button>
          </div>
          {taken && <p className="muted" role="status">{t('That language is already there.')}</p>}
        </section>

        {code && <>
          <div className="te-row tr-head">
            <h3 className="te-grow">{languageNameHere(code)}</h3>
            <label className="tr-check">
              <input type="checkbox" checked={onlyEmpty} onChange={(e) => { setEmpty(new Set(all.filter((r) => r.original && !wordOf(work, code, r).trim()).map(rowKey))); setOnlyEmpty(e.target.checked) }} />
              <span>{t('Show only what is still empty')}</span>
            </label>
            <Button size="sm" variant="ghost" icon={<IconTrash size={16} />} onClick={() => void drop()}>{t('Remove this language')}</Button>
          </div>
          {onlyEmpty && !shown.length && <p className="muted">{t('Nothing is empty: every text is written.')}</p>}
          {GROUPS.map((g) => {
            const here = shown.filter((r) => r.group === g)
            if (!here.length) return null
            const p = progress(all.filter((r) => r.group === g), work, code)
            return (
              <details key={code + g} className="tr-group" open={g === 'title' || onlyEmpty || undefined}>
                <summary>{groupName(g)} · <span className="muted">{t('{done} of {total}', { done: p.done, total: p.total })}</span></summary>
                {['more', 'pictures', 'disc', 'notes', 'text'].includes(g) && <p className="muted">{t('These are kept in the file. The server doesn’t show them yet.')}</p>}
                <ul className="tr-rows">
                  {here.map((r) => {
                    const value = wordOf(work, code, r)
                    const name = rowName(r)
                    const props = { value, lang: code, dir: 'auto' as const, maxLength: r.long ? 20000 : 200, onChange: (e: { target: { value: string } }) => change(say(work, code, r, e.target.value)) }
                    return (
                      <li key={rowKey(r)} className="tr-row">
                        <div className="tr-original">
                          <span className="tr-label">{original ? t('Original ({language})', { language: original }) : t('Original')} · {name}</span>
                          {r.original ? <p lang={work.original || undefined} dir="auto">{r.original}</p> : <p className="muted">{t('Nothing in the original.')}</p>}
                        </div>
                        <Field label={t('{language} · {name}', { language: languageNameHere(code), name })} hint={r.original && !value.trim() ? t('Still empty') : undefined}>
                          {r.long ? <Textarea rows={3} {...props} /> : <Input {...props} />}
                        </Field>
                      </li>
                    )
                  })}
                </ul>
              </details>
            )
          })}
        </>}

        {!!error && <p className="error" role="alert">{why(error)}</p>}
        <p role="status">{notice}</p>
      </div>
    )
  }

  const editing = !!work && !keeper.found
  return (
    <Frame title={heading} description={<bdi>{title.name}</bdi>} size="wide" onClose={() => void tryClose()}
      actions={<>
        <Button variant="ghost" onClick={() => void tryClose()}>{t('Close')}</Button>
        {editing && <Button variant="primary" busy={busy} disabled={!dirty} onClick={() => void save()}>{t('Save')}</Button>}
      </>}>
      {draw()}
    </Frame>
  )
}
