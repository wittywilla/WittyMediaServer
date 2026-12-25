// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Tidy music: what looks like one album, song or artist kept in two ways, each with what would change and why. One press
// accepts it, one leaves it for good, and either can be taken back where it was pressed. Which library is in the address.

import { useEffect, useMemo, useRef, useState } from 'react'
import { Link, useSearchParams } from 'react-router-dom'
import { num, t, tn } from '../../i18n'
import { IconAudio, IconCheck } from '../../icons'
import { Button, LinkButton } from '../../ui/Button'
import { EmptyState } from '../../ui/EmptyState'
import { Field, Select } from '../../ui/Field'
import { Notice } from '../../ui/Notice'
import { toast } from '../../ui/Toast'
import {
  acceptMusicTidy, getMusicTidy, leaveMusicTidy, listLibraries, undoMetaBatch, unleaveMusicTidy,
  type TidyItem, type TidyLeft, type TidyProposal,
} from '../api/client.generated'
import { musicAddress } from '../edit/musicRules.ts'
import { useReload } from '../forms'
import { useMe, useSession } from '../session'
import { LoadFailed, PageHead, Row, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import { changing, libraryOf, merged, musicLibraries, reasonsOf, type Reason, type Settled } from './matches/tidyRules'
import './matches/matches.css'

export function TidyMusic() {
  // The menu keeps others out; the page holds on its own too, and asks the server nothing for them.
  if (useMe().role !== 'admin') return <><PageHead title={t('Tidy music')} /><Section><p className="set-prose">{t('This page is for administrators.')}</p></Section></>
  return <AdminTidy />
}

function AdminTidy() {
  const { http } = useSession()
  const [params, setParams] = useSearchParams()
  const { value, failed, reload } = useReload(() => listLibraries(http))
  const music = musicLibraries(value?.libraries ?? [])
  const library = libraryOf(params.get('library'), music)
  return (
    <>
      <PageHead title={t('Tidy music')} desc={t('Albums split in two, songs that lost their album and artists written in two ways. Nothing changes until you accept it, everything can be undone, and your music files are never changed.')} />
      {failed && !value ? <LoadFailed what={t('The libraries')} why={why(failed)} retry={reload} />
        : !value ? <Spinner />
        : !library ? <EmptyState icon={<IconAudio />} title={t('There’s no music here yet')} text={t('Add a library of music first.')} action={<LinkButton to="/settings/libraries">{t('Libraries')}</LinkButton>} />
        : <>
          {music.length > 1 && (
            <div className="mx-filters">
              <Field label={t('Library')}>
                <Select value={library} onChange={(e) => setParams({ library: e.target.value }, { replace: true })} options={music.map((l) => ({ value: l.id, label: l.name }))} />
              </Field>
            </div>
          )}
          <Proposals key={library} library={library} />
        </>}
    </>
  )
}

function Proposals({ library }: { library: string }) {
  const { http } = useSession()
  const { value, failed, reload, set } = useReload(() => getMusicTidy(http, library))
  const [settled, setSettled] = useState<ReadonlyMap<string, Settled>>(new Map())
  const [busy, setBusy] = useState('')
  const was = useRef<TidyProposal[]>([])
  const list = useMemo(() => (was.current = merged(was.current, value?.proposals ?? [], settled)), [value, settled])

  const settle = (key: string, what: Settled | null) => setSettled((all) => {
    const next = new Map(all)
    if (what) next.set(key, what); else next.delete(key)
    return next
  })
  const act = async (key: string, run: () => Promise<Settled | null>) => {
    if (busy) return
    setBusy(key)
    try {
      const what = await run()
      // One thing can settle or bring up another, so the list is asked for again before this one shows as decided.
      const now = await getMusicTidy(http, library).catch(() => null)
      if (now) set(now); else reload()
      settle(key, what)
    } catch (e) { toast(why(e), { tone: 'danger' }); reload() } finally { setBusy('') }
  }
  const accept = (p: TidyProposal, name: string) => act(p.key, async () => ({ batch: (await acceptMusicTidy(http, library, { key: p.key, name })).batch }))
  const leave = (p: TidyProposal) => act(p.key, async () => { await leaveMusicTidy(http, library, { key: p.key }); return 'left' })
  const back = (key: string, done?: Settled) => act(key, async () => {
    if (done && done !== 'left') await undoMetaBatch(http, { batch: done.batch })
    else await unleaveMusicTidy(http, library, { key })
    return null
  })

  if (failed && !value) return <LoadFailed what={t('The suggestions')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  const open = list.filter((p) => !settled.has(p.key)).length
  // One left just now is still in its place above.
  const left = value.left.filter((l) => !settled.has(l.key))
  return (
    <>
      <p className="mx-keys" role="status">{open ? tn('{count} suggestion', '{count} suggestions', open) : list.length ? t('That’s everything.') : ''}</p>
      {list.length === 0
        ? <EmptyState icon={<IconAudio />} title={t('Your music is tidy')} text={t('Nothing looks like it’s in two places. New music is looked at too, whenever you open this page.')} />
        : <ul className="td-list" aria-label={t('Suggestions')}>
          {list.map((p) => <Card key={p.key} p={p} library={library} settled={settled.get(p.key)} busy={busy === p.key} blocked={!!busy} accept={accept} leave={leave} back={back} />)}
        </ul>}
      {value.more && <Notice>{t('There are more. They come as you decide on these.')}</Notice>}
      {settled.size > 0 && <p className="mx-keys"><Link to="/settings/matches?tab=history">{t('Everything you accept is also in History, where you can undo it later.')}</Link></p>}
      {left.length > 0 && <Left left={left} busy={busy} back={back} />}
    </>
  )
}

const heading = (p: TidyProposal): string => {
  switch (p.kind) {
    case 'songs': return tn('{count} song belongs on “{album}”', '{count} songs belong on “{album}”', p.items.length, { album: p.name })
    case 'album': return t('“{album}” is in {count} parts', { album: p.name, count: num(p.items.length) })
    case 'artist': return t('“{artist}” is written in {count} ways', { artist: p.name, count: num(p.items.length) })
    case 'guests': return tn('{count} album with guests belongs to {artist}', '{count} albums with guests belong to {artist}', p.items.length, { artist: p.name })
    case 'oneArtist': return t('“{album}” is all by {artist}', { album: p.items[0]?.title ?? '', artist: p.name })
    default: return p.name
  }
}

/** What accepting it does, with this name kept. */
const effect = (p: TidyProposal, name: string): string => {
  switch (p.kind) {
    case 'songs': return tn('This song moves to “{album}” by {artist}.', 'These songs move to “{album}” by {artist}.', p.items.length, { album: name, artist: p.artist })
    case 'album': return p.reasons.includes('discs')
      ? t('They become one album called “{album}”, with the songs of each disc under its number.', { album: name })
      : t('They become one album called “{album}”.', { album: name })
    case 'artist': return t('All of their songs and albums go under “{artist}”. Albums with the same name become one.', { artist: name })
    case 'guests': return t('What’s listed here goes under {artist}. Each song still says who performs it.', { artist: name })
    case 'oneArtist': return t('The album moves from {from} to {artist}. Each song still says who performs it.', { from: p.artist, artist: name })
    default: return ''
  }
}

const reason = (p: TidyProposal, code: Reason): string => {
  switch (code) {
    case 'the': return t('One name has “The” and another doesn’t.')
    case 'and': return t('One name has “&” where another has “and”.')
    case 'accents': return t('One name has accents on its letters and another doesn’t.')
    case 'punctuation': return t('Dots, dashes or other marks are different.')
    case 'spaces': return t('The spaces are different.')
    case 'capitals': return t('Capital letters are different.')
    case 'discs': return t('The names say which disc is which.')
    case 'sameFolder': return p.kind === 'songs' ? t('The album is in the same folder.') : t('They’re in the same folder.')
    case 'folderName': return t('The folder is named after the album.')
    case 'numbersFit': return p.kind === 'songs' ? t('The album has room at these track numbers, and no other song has them.') : t('The track numbers fit together, with none used twice.')
    case 'sameArtist': return t('The artist is the same.')
    case 'sharedAlbum': return t('They have an album with the same name.')
    case 'guests': return t('The artist is already in your library without the guests.')
    case 'oneArtist': return t('Every song on it is by this artist, alone or with guests.')
  }
}

/** How many of its songs or albums a suggestion lists before it is asked for all. */
const FEW = 6

function Card({ p, library, settled, busy, blocked, accept, leave, back }: {
  p: TidyProposal; library: string; settled?: Settled; busy: boolean; blocked: boolean
  accept: (p: TidyProposal, name: string) => void; leave: (p: TidyProposal) => void; back: (key: string, done?: Settled) => void
}) {
  const [picked, setPicked] = useState('')
  const [all, setAll] = useState(false)
  const name = p.names.includes(picked) ? picked : p.name
  // The button that was pressed goes: the one that takes its place is next, not the top of the page.
  const card = useRef<HTMLLIElement>(null)
  const before = useRef(settled)
  useEffect(() => {
    if (before.current === settled) return
    before.current = settled
    const at = document.activeElement
    if (!at || at === document.body || card.current?.contains(at)) card.current?.querySelector<HTMLElement>('[data-next]')?.focus()
  }, [settled])

  const title = heading(p)
  if (settled) {
    return (
      <li className="td-card td-done" ref={card}>
        <p role="status"><IconCheck size={16} /> <span>{settled === 'left' ? t('Left as it is: {what}', { what: title }) : t('Done: {what}', { what: title })}</span></p>
        <Button size="sm" data-next busy={busy} disabled={blocked} onClick={() => back(p.key, settled)} aria-label={t('Undo: {what}', { what: title })}>{t('Undo')}</Button>
      </li>
    )
  }
  const moves = new Set(changing(p, name).map((i) => i.id))
  const reasons = reasonsOf(p)
  const items = all || p.items.length <= FEW + 1 ? p.items : p.items.slice(0, FEW)
  return (
    <li className="td-card" ref={card}>
      <h2>{title}</h2>
      <ul className="td-items">
        {items.map((i) => <Item key={i.id} i={i} library={library} stays={!moves.has(i.id)} />)}
      </ul>
      {items.length < p.items.length && <div><Button size="sm" variant="ghost" onClick={() => setAll(true)}>{tn('Show {count} more', 'Show {count} more', p.items.length - items.length)}</Button></div>}
      {p.folder && <p className="mx-file" dir="ltr">{p.folder}</p>}
      {p.names.length > 1 && (
        <Field label={t('Name to keep')}>
          <Select value={name} onChange={(e) => setPicked(e.target.value)} options={p.names.map((n) => ({ value: n, label: n }))} />
        </Field>
      )}
      <div className="td-why">
        <div><h3>{t('What changes')}</h3><p>{effect(p, name)}</p></div>
        <div><h3>{t('Why')}</h3>{reasons.length ? <ul>{reasons.map((r) => <li key={r}>{reason(p, r)}</li>)}</ul> : <p>{t('The names are nearly the same.')}</p>}</div>
      </div>
      <div className="mx-acts">
        <Button variant="primary" data-next busy={busy} disabled={blocked} onClick={() => accept(p, name)} aria-label={t('Accept: {what}', { what: title })}>{t('Accept')}</Button>
        <Button disabled={blocked} onClick={() => leave(p)} aria-label={t('Leave as it is: {what}', { what: title })}>{t('Leave')}</Button>
      </div>
    </li>
  )
}

function Item({ i, library, stays }: { i: TidyItem; library: string; stays: boolean }) {
  const songs = tn('{count} song', '{count} songs', i.songs)
  if (i.kind === 'song') return <li>{i.track !== undefined && <span className="td-n">{num(i.track)}</span>}<bdi>{i.title}</bdi>{i.artist && <span className="mx-hint"><bdi>{i.artist}</bdi></span>}</li>
  const artist = i.kind === 'artist'
  const to = musicAddress(artist ? 'artist' : 'album', { libraryId: library, artist: i.artist, album: artist ? '' : i.title })
  return (
    <li>
      <Link to={to}><bdi>{i.title}</bdi></Link>
      <span className="mx-hint">{!artist && <><bdi>{i.artist}</bdi> · </>}{songs}{stays && <> · {t('keeps its name')}</>}</span>
    </li>
  )
}

const leftName = (l: TidyLeft): string => {
  switch (l.kind) {
    case 'songs': return t('Songs for “{album}” by {artist}', { album: l.name, artist: l.artist })
    case 'album': return t('Parts of “{album}” by {artist}', { album: l.name, artist: l.artist })
    case 'artist': return t('Ways to write “{artist}”', { artist: l.name })
    case 'guests': return t('Albums of {artist} with guests', { artist: l.name })
    case 'oneArtist': return t('An album all by {artist}', { artist: l.name })
    default: return l.name
  }
}

function Left({ left, busy, back }: { left: TidyLeft[]; busy: string; back: (key: string) => void }) {
  return (
    <Section title={t('Left as they are')} desc={t('These aren’t suggested again unless you ask for them here.')}>
      {left.map((l) => (
        <Row key={l.key} label={<bdi>{leftName(l)}</bdi>}>
          <Button size="sm" busy={busy === l.key} disabled={!!busy} onClick={() => back(l.key)} aria-label={t('Suggest again: {what}', { what: leftName(l) })}>{t('Suggest again')}</Button>
        </Row>
      ))}
    </Section>
  )
}
