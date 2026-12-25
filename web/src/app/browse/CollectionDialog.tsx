// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// New collection and Edit collection: a list filled by hand, or a smart playlist with its rule and what it finds now.

import { useEffect, useMemo, useState, type FormEvent } from 'react'
import { t, tn } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input, Select, Switch } from '../../ui/Field'
import { Dialog } from '../../ui/Overlay'
import { createCollection, getPicturePath, previewCollectionRule, updateCollection, type Collection, type CollectionPreview, type LibraryKind } from '../api/client.generated'
import { BASE } from '../api/http'
import { focusInvalid } from '../forms'
import { kindName } from '../roles'
import { useSession } from '../session'
import { why } from '../words'
import { draftOf, ruleOf, type RuleDraft } from './model'
import './browse.css'

const KINDS: LibraryKind[] = ['movies', 'shows', 'anime', 'discs', 'videos', 'music', 'musicvideos', 'audiobooks', 'podcasts', 'books', 'channels', 'shorts', 'photos']

export default function CollectionDialog({ collection, title, onClose, onSaved }: { collection?: Collection; title?: string; onClose: () => void; onSaved: (c: Collection) => void }) {
  const { http } = useSession()
  const [name, setName] = useState(collection?.name ?? '')
  const [description, setDescription] = useState(collection?.description ?? '')
  const [shared, setShared] = useState(collection?.shared ?? false)
  const [smart, setSmart] = useState(collection?.kind === 'smart')
  const [d, setD] = useState<RuleDraft>(() => draftOf(collection?.rule))
  const [preview, setPreview] = useState<CollectionPreview | null>(null)
  const [nameWrong, setNameWrong] = useState('')
  const [failure, setFailure] = useState('')
  const [busy, setBusy] = useState(false)
  const rule = useMemo(() => ruleOf(d, collection?.rule), [d, collection])
  const key = JSON.stringify(rule)
  useEffect(() => {
    if (!smart) return
    let on = true
    const timer = window.setTimeout(() => {
      previewCollectionRule(http, { rule }).then((p) => { if (on) setPreview(p) }, () => { if (on) setPreview(null) })
    }, 300)
    return () => { on = false; window.clearTimeout(timer) }
  }, [http, key, smart]) // eslint-disable-line react-hooks/exhaustive-deps

  const set = <K extends keyof RuleDraft>(k: K, v: RuleDraft[K]) => setD((was) => ({ ...was, [k]: v }))
  const save = async (e: FormEvent<HTMLFormElement>) => {
    e.preventDefault()
    if (busy) return
    const form = e.currentTarget
    setFailure('')
    if (!name.trim()) { setNameWrong(t('Give it a name.')); focusInvalid(form); return }
    setNameWrong('')
    setBusy(true)
    try {
      const made = collection
        ? await updateCollection(http, collection.id, { name: name.trim(), description, ...(collection.system ? {} : { shared }), ...(smart ? { rule } : {}) })
        : await createCollection(http, { name: name.trim(), description, shared, kind: smart ? 'smart' : 'manual', ...(smart ? { rule } : {}) })
      onSaved(made)
    } catch (x) { setFailure(why(x)); setBusy(false) }
  }
  const text = (k: 'genres' | 'tags' | 'search' | 'artist' | 'yearFrom' | 'yearTo' | 'ratingMin' | 'days' | 'limit', label: string, extra: Record<string, string | number> = {}) => (
    <Field label={label}><Input value={d[k]} onChange={(e) => set(k, e.target.value)} {...extra} /></Field>
  )
  const toggle = (label: string, on: boolean, change: (v: boolean) => void) => (
    <div className="br-switch"><span aria-hidden="true">{label}</span><Switch label={label} checked={on} onChange={change} /></div>
  )
  return (
    <Dialog title={title ?? (collection ? t('Edit collection') : t('New collection'))} size="wide" onClose={onClose}
      actions={<><Button variant="ghost" onClick={onClose}>{t('Cancel')}</Button><Button variant="primary" type="submit" form="br-collection" busy={busy}>{collection ? t('Save') : t('Make it')}</Button></>}>
      <form id="br-collection" className="ui-dialog-form" noValidate onSubmit={(e) => void save(e)}>
        <Field label={t('Name')} required error={nameWrong || undefined}><Input value={name} onChange={(e) => setName(e.target.value)} autoFocus maxLength={200} /></Field>
        <Field label={t('Description')}><Input value={description} onChange={(e) => setDescription(e.target.value)} /></Field>
        {!collection && <fieldset className="br-group"><legend>{t('Kind')}</legend>
          <label><input type="radio" name="kind" checked={!smart} onChange={() => setSmart(false)} /> {t('A list you fill')}</label>
          <label><input type="radio" name="kind" checked={smart} onChange={() => setSmart(true)} /> {t('Smart playlist')}</label>
        </fieldset>}
        {smart && <>
          {rule.series && <p className="muted">{t('Only movies in the series {name}.', { name: rule.series })}</p>}
          {rule.director && <p className="muted">{t('Only movies directed by {name}.', { name: rule.director })}</p>}
          <fieldset className="br-group"><legend>{t('From these kinds of library (none means all)')}</legend>
            {KINDS.map((k) => <label key={k}><input type="checkbox" checked={d.libraryTypes.includes(k)} onChange={(e) => set('libraryTypes', e.target.checked ? [...d.libraryTypes, k] : d.libraryTypes.filter((x) => x !== k))} /> {kindName(k)}</label>)}
          </fieldset>
          <div className="br-fields">
            {text('genres', t('Genres (any)'), { placeholder: t('Comedy, Drama') })}
            {text('tags', t('Tags (any)'))}
            {text('search', t('Words in the title'))}
            {text('artist', t('Artist or creator'))}
            {text('yearFrom', t('From year'), { type: 'number', min: 1800, max: 3000 })}
            {text('yearTo', t('To year'), { type: 'number', min: 1800, max: 3000 })}
            {text('ratingMin', t('Rating at least'), { type: 'number', min: 0, max: 10, step: 0.5 })}
            {text('days', t('Added in the last (days)'), { type: 'number', min: 0 })}
            <Field label={t('Watched')}><Select value={d.watched} onChange={(e) => set('watched', e.target.value)} options={[{ value: '', label: t('Either') }, { value: 'no', label: t('Not watched') }, { value: 'started', label: t('Started') }, { value: 'yes', label: t('Watched') }]} /></Field>
            <Field label={t('Sort by')}><Select value={d.sort} onChange={(e) => set('sort', e.target.value)} options={[{ value: 'added', label: t('Date added') }, { value: 'title', label: t('Title') }, { value: 'year', label: t('Year') }, { value: 'rating', label: t('Rating') }, { value: 'runtime', label: t('Length') }, { value: 'played', label: t('Most played') }, { value: 'random', label: t('Shuffle') }]} /></Field>
            <Field label={t('Order')}><Select value={d.desc ? 'd' : 'a'} onChange={(e) => set('desc', e.target.value === 'd')} options={[{ value: 'd', label: t('Highest or newest first') }, { value: 'a', label: t('Lowest or oldest first') }]} /></Field>
            {text('limit', t('At most'), { type: 'number', min: 1, max: 500 })}
          </div>
          {toggle(t('Only what I liked'), d.liked, (v) => set('liked', v))}
          {toggle(t('Include TV episodes'), d.episodes, (v) => set('episodes', v))}
          <p role="status">{preview ? tn('{count} match', '{count} matches', preview.count) : ''}</p>
          {!!preview?.items.length && <ul className="br-preview">{preview.items.filter((i) => i.pictures?.poster).slice(0, 8).map((i) => <li key={i.id}><img src={BASE + getPicturePath(i.pictures!.poster!, { w: 96 })} alt={i.title} loading="lazy" /></li>)}</ul>}
        </>}
        {!collection?.system && toggle(t('Share with the other profiles'), shared, setShared)}
        {!collection?.system && shared && <p className="muted">{t('Each sees what their own limits allow.')}</p>}
        {failure && <div className="error" role="alert">{failure}</div>}
      </form>
    </Dialog>
  )
}
