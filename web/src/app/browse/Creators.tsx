// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A creator videos (or music videos) library, and one creator's page.

import { lazy, Suspense, useEffect, useState, type FormEvent } from 'react'
import { useSearchParams } from 'react-router-dom'
import { t, tn } from '../../i18n'
import { Button } from '../../ui/Button'
import { Chip, Chips, Tabs } from '../../ui/Choice'
import { Field, Input, Textarea } from '../../ui/Field'
import { Dialog } from '../../ui/Overlay'
import { getCreator, getCreatorArtPath, listCreators, listVideoTags, updateCreator, type Creator, type CreatorPage as Page, type Library, type ListVideosQuery } from '../api/client.generated'
import { BASE } from '../api/http'
import { useReload } from '../forms'
import { useMe, useSession } from '../session'
import { useTitle } from '../ui/a11y'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { Avatar, CreatorTiles, nothing, Subscribe, useVideos, VideoGrid } from './cards'
import { sourceOf } from './model'
import { IconSearch } from '../../icons'
import './browse.css'

const ScanDialog = lazy(() => import('../edit/ScanControl').then((m) => ({ default: m.ScanDialog })))

export function ChannelsLibrary({ library }: { library: Library }) {
  const { http } = useSession()
  const me = useMe()
  useTitle(library.name)
  const [params, setParams] = useSearchParams()
  const music = library.kind === 'musicvideos'
  const tab = params.get('tab') ?? 'latest'
  const search = params.get('q') ?? ''
  const tag = params.get('tag') ?? ''
  const [text, setText] = useState(search)
  useEffect(() => setText(search), [search])
  const [scan, setScan] = useState(false)
  const tags = useReload(() => listVideoTags(http, { library: library.id }))
  const set = (change: Record<string, string>) => {
    const q = new URLSearchParams(params)
    for (const [k, v] of Object.entries(change)) { if (v) q.set(k, v); else q.delete(k) }
    setParams(q)
  }
  const tabs = [
    { value: 'latest', label: music ? t('Videos') : t('Latest') },
    ...(music ? [{ value: 'concerts', label: t('Concerts') }] : []),
    { value: 'subs', label: music ? t('Following') : t('Subscriptions') },
    { value: 'channels', label: music ? t('Artists') : t('Channels') },
    { value: 'history', label: t('History') },
    { value: 'liked', label: t('Liked') },
  ]
  return (
    <div className="br-page">
      <header className="br-tools br-head">
        <h1><bdi>{library.name}</bdi></h1>
        <Tabs label={t('View')} look="seg" value={tab} items={tabs} onChange={(v) => set({ tab: v === 'latest' ? '' : v, q: '', tag: '' })} />
        <div className="br-head-end">
        <form className="br-find" role="search" onSubmit={(e) => { e.preventDefault(); set({ q: text.trim(), tag: '' }) }}>
          <Input type="search" aria-label={t('Search this library')} placeholder={t('Search this library')} value={text} onChange={(e) => setText(e.target.value)} />
          <button type="submit" className="ibtn" aria-label={t('Search')} title={t('Search')}><IconSearch /></button>
        </form>
        {me?.role === 'admin' && <Button onClick={() => setScan(true)}>{t('Scan')}</Button>}
        </div>
      </header>
      {!!tags.value?.tags.length && <Chips label={t('Tags')}>{tags.value.tags.map((x) => <Chip key={x} selected={x === tag} onClick={() => set({ tag: x === tag ? '' : x })}>{x}</Chip>)}</Chips>}
      {tab === 'channels' && !search && !tag
        ? <People library={library.id} />
        : <Videos query={{
          library: library.id, ...(search ? { search } : {}), ...(tag ? { tag } : {}),
          ...(tab === 'subs' ? { subscribed: true } : {}), ...(tab === 'liked' ? { liked: true } : {}), ...(tab === 'history' ? { history: true } : {}), ...(tab === 'concerts' ? { long: true } : {}),
        }} />}
      {scan && <Suspense fallback={null}><ScanDialog libraryId={library.id} name={library.name} close={() => setScan(false)} /></Suspense>}
    </div>
  )
}

function Videos({ query }: { query: ListVideosQuery }) {
  const list = useVideos(query)
  return <VideoGrid list={list} empty={nothing(t('No videos match this view.'))} />
}

export function People({ library }: { library: string }) {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => listCreators(http, { library }))
  if (failed && !value) return <LoadFailed what={t('The creators')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  if (!value.creators.length) return nothing(t('Each folder in this library counts as a creator, unless a sidecar file names one.'))
  return <CreatorTiles creators={value.creators} />
}

export function CreatorPage({ id }: { id: string }) {
  const { http } = useSession()
  const me = useMe()
  const [page, setPage] = useState<Page | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [n, setN] = useState(0)
  const [editing, setEditing] = useState(false)
  const [params, setParams] = useSearchParams()
  const playlist = params.get('playlist')
  const list = useVideos({ creator: id, ...(playlist === null ? {} : { playlist }) })
  useEffect(() => {
    let on = true
    setFailed(null)
    getCreator(http, id).then((p) => { if (on) setPage(p) }, (e) => { if (on) setFailed(e) })
    return () => { on = false }
  }, [http, id, n])
  useTitle(page?.creator.name ?? t('Loading'))
  if (failed) return <LoadFailed what={t('This creator')} why={why(failed)} retry={() => setN((x) => x + 1)} />
  if (!page || page.creator.id !== id) return <Spinner />
  const c = page.creator
  const source = sourceOf({ sourceUrl: c.url })
  return (
    <div className="br-page">
      {c.hasBanner && <img className="br-banner" src={BASE + getCreatorArtPath(c.id, 'banner')} alt="" />}
      <div className="br-tools br-maker">
        <Avatar id={c.id} has={c.hasAvatar} name={c.name} />
        <div>
          <h1><bdi>{c.name}</bdi></h1>
          <p className="muted">{[c.handle, c.platform, tn('{count} video', '{count} videos', c.videos), tn('{count} subscriber', '{count} subscribers', c.subscribers)].filter(Boolean).join(' · ')}</p>
        </div>
        <Subscribe id={c.id} subscribed={c.subscribed} />
        {me?.role === 'admin' && <Button size="sm" onClick={() => setEditing(true)}>{t('Channel details')}</Button>}
      </div>
      {c.description && <p className="br-text" dir="auto">{c.description}</p>}
      {source && <p><a href={source} target="_blank" rel="noopener noreferrer">{t('Source')}</a></p>}
      {page.playlists.length > 0 && (
        <Chips label={t('Playlists')}>
          <Chip selected={playlist === null} onClick={() => setParams({})}>{t('All videos')}</Chip>
          {page.playlists.map((p) => <Chip key={p.name} selected={playlist === p.name} onClick={() => setParams({ playlist: p.name })}>{p.name || t('In no playlist')}</Chip>)}
        </Chips>
      )}
      <VideoGrid list={list} empty={nothing(t('There are no videos here.'))} />
      {editing && <ChannelDetails creator={c} onClose={() => setEditing(false)} onSaved={() => { setEditing(false); setN((x) => x + 1) }} />}
    </div>
  )
}

function ChannelDetails({ creator, onClose, onSaved }: { creator: Creator; onClose: () => void; onSaved: () => void }) {
  const { http } = useSession()
  const [f, setF] = useState({ name: creator.name, handle: creator.handle ?? '', platform: creator.platform ?? '', url: creator.url ?? '' })
  const [description, setDescription] = useState(creator.description ?? '')
  const [failure, setFailure] = useState('')
  const [busy, setBusy] = useState(false)
  const save = async (e: FormEvent) => {
    e.preventDefault()
    setBusy(true); setFailure('')
    try { await updateCreator(http, creator.id, { ...f, description }); onSaved() } catch (x) { setFailure(why(x)); setBusy(false) }
  }
  const field = (k: keyof typeof f, label: string) => <Field label={label}><Input value={f[k]} onChange={(e) => setF((was) => ({ ...was, [k]: e.target.value }))} required={k === 'name'} /></Field>
  return (
    <Dialog title={t('Channel details')} onClose={onClose}
      actions={<><Button variant="ghost" onClick={onClose}>{t('Cancel')}</Button><Button variant="primary" type="submit" form="br-channel" busy={busy}>{t('Save')}</Button></>}>
      <form id="br-channel" className="ui-dialog-form" onSubmit={(e) => void save(e)}>
        {field('name', t('Name'))}
        {field('handle', t('Handle'))}
        {field('platform', t('Where it came from'))}
        {field('url', t('Source address'))}
        <Field label={t('Description')}><Textarea rows={4} value={description} onChange={(e) => setDescription(e.target.value)} /></Field>
        {failure && <div className="error" role="alert">{failure}</div>}
      </form>
    </Dialog>
  )
}
