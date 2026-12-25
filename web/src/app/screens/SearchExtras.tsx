// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the web app adds to the server's search page: the best result under the box, with Play right there, and the
// pages of Settings that match, after the server's own groups. It comes only when something is searched for.

import { useEffect, useMemo, useState, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { Link } from 'react-router-dom'
import { announce } from '../../announce'
import { said, t } from '../../i18n'
import { IconPlay, IconSettings } from '../../icons'
import type { Action, Document, Node } from '../../sdui/screens'
import { Placeholder } from '../../ui/Placeholder'
import { getPersonPhotoPath, getPicturePath, getSettings, listItems, searchPeople, type Item, type PeopleMatch, type Settings } from '../api/client.generated'
import { BASE } from '../api/http.ts'
import { toast } from '../../ui/Toast'
import { PAGES } from '../settings/pages'
import { find, type Findable } from '../settings/search'
import type { SearchEntry } from '../settings/form/search'
import { useSession } from '../session'
import AskForTitle from './AskForTitle'
import { best, titleScore } from './searchRank.ts'
import './search-extras.css'

// The kinds asked about by themselves, so that a flood of episodes can't push a film or a show out of the answer.
const KINDS = ['movie', 'show', 'artist', 'album', 'track', undefined] as const
const SETTINGS_SHOWN = 6

type Hit = { id: string; kind: string; title: string; sub: string; to: string; picture?: string; item?: Item }
type Line = Findable & { line: { id: string; to: string; title: string }; group: string }

const kindName = (kind: string): string => {
  switch (kind) {
    case 'movie': return t('Movie')
    case 'show': return t('Show')
    case 'episode': return t('Episode')
    case 'artist': return t('Artist')
    case 'album': return t('Album')
    case 'track': return t('Song')
    case 'book': return t('Book')
    case 'comic': return t('Comic')
    case 'photo': return t('Photo')
    case 'person': return t('Person')
    case 'settings': return t('Settings')
    default: return t('Video')
  }
}

const itemHit = (i: Item): Hit => {
  const picture = i.pictures?.poster || i.pictures?.thumbnail
  return {
    id: i.id, kind: i.kind, title: i.title, item: i, sub: i.year ? String(i.year) : '',
    to: i.kind === 'show' ? '/show/' + i.id : '/item/' + (i.kind === 'track' && i.parentId ? i.parentId : i.id),
    picture: picture && BASE + getPicturePath(picture, { w: 480 }),
  }
}

const personHit = (p: PeopleMatch): Hit => ({
  id: p.id, kind: 'person', title: p.name, sub: '', to: '/person/' + p.id,
  picture: p.hasPhoto ? BASE + getPersonPhotoPath(p.id) : undefined,
})

// The best result among the library's titles and people.
function useHit(q: string): Hit | undefined {
  const { http } = useSession()
  const [got, setGot] = useState<{ q: string; hit?: Hit }>()
  useEffect(() => {
    const stop = new AbortController()
    const signal = stop.signal
    // listItems, not the search route: asking it again must not add to the recent searches.
    const titles = KINDS.map((kind) => listItems(http, { search: q, ...(kind ? { kind } : {}), limit: 50 }, { signal }).then((p) => p.items.map(itemHit), (): Hit[] => []))
    const people = searchPeople(http, { search: q, limit: 8 }, { signal }).then((p) => p.items.map(personHit), (): Hit[] => [])
    void Promise.all([...titles, people]).then((all) => { if (!signal.aborted) setGot({ q, hit: best(all.flat(), q) }) })
    return () => stop.abort()
  }, [http, q])
  // What was found for the letters before stays while the next are asked about, so the page doesn't jump.
  return got && (got.q === q || (got.hit && titleScore(got.hit.title, q))) ? got.hit : undefined
}

function useSettingsFound(q: string): Line[] {
  const { http, me } = useSession()
  const [entries, setEntries] = useState<SearchEntry[]>([])
  const admin = me?.role === 'admin'
  useEffect(() => {
    let live = true
    // An administrator's server settings say which of them this server has.
    const saved: Promise<Settings | undefined> = admin ? getSettings(http).catch(() => undefined) : Promise.resolve(undefined)
    Promise.all([import('../settings/searchEntries'), saved]).then(([m, s]) => { if (live) setEntries(m.searchEntries(s)) }, () => undefined)
    return () => { live = false }
  }, [admin, http])
  const all = useMemo<Line[]>(() => {
    if (!me) return []
    const mine = PAGES.filter((p) => p.shown(me))
    const pages = mine.map((p) => ({ line: { id: p.slug, to: '/settings/' + p.slug, title: p.title() }, group: '', words: p.words?.() ?? '' }))
    const rows = entries.flatMap((e) => {
      const p = mine.find((x) => x.slug === e.page)
      // Only its name is looked at: descriptions share too many words with titles of films.
      return p ? [{ line: { id: e.id, to: `/settings/${p.slug}#${e.id}`, title: e.title() }, group: p.title(), words: '' }] : []
    })
    return [...pages, ...rows]
  }, [me, entries])
  // An article is no setting's name: "the" is in every other one.
  const asked = q.replace(/(^|\s)(the|an?)(?=\s|$)/gi, ' ').trim()
  return useMemo(() => find(all, asked).slice(0, SETTINGS_SHOWN), [all, asked])
}

const headerActions = (n: Node): { id: string; label?: string; primary?: boolean; action?: Action }[] | undefined =>
  n.type === 'DetailHeader' ? (n.props as { actions?: { id: string; label?: string; primary?: boolean; action?: Action }[] }).actions : n.children?.map(headerActions).find(Boolean)

// What a title of this kind is started with, or nothing: a person is opened, a photo looked at.
const verb = (hit: Hit): string | undefined =>
  !hit.item || hit.kind === 'photo' ? undefined : hit.kind === 'book' || hit.kind === 'comic' ? t('Read') : t('Play')

type Props = {
  q: string
  /** Where the best result stands: right under the search box. */
  under: HTMLElement | null
  /** Where the settings found stand: after all the results. Null where the page has nothing after them. */
  before: HTMLElement | null
  /** Whether anything of the app's own is showing, so the page doesn't also say it found nothing. */
  found: (any: boolean) => void
  act: (a: Action) => unknown
  /** A title's own page, for what its Play button does. */
  page: (of: Record<string, string>) => Promise<Document>
}

export default function SearchExtras({ q, under, before, found, act, page }: Props) {
  const hit = useHit(q)
  const settings = useSettingsFound(q)
  const [starting, setStarting] = useState(false)
  // No title or person of that name: a setting that is called that is what was meant.
  const setting = !hit && settings[0] && titleScore(settings[0].line.title, q) >= 80 ? settings[0] : undefined
  const top: Hit | undefined = hit ?? (setting && { id: setting.line.id, kind: 'settings', title: setting.line.title, sub: setting.group, to: setting.line.to })
  const rest = settings.filter((s) => s !== setting)
  const any = !!top || rest.length > 0

  useEffect(() => { found(any); return () => found(false) }, [any, found])
  const name = top?.title
  useEffect(() => { if (name) announce(t('Top result: {name}', { name })) }, [name])

  // The title page's own main button does it, so a show goes on where it was left and an album fills the queue.
  const play = async (of: Hit) => {
    if (of.kind === 'track') { act({ type: 'play', item: of.id, params: { kind: 'track' } }); return }
    setStarting(true)
    try {
      const doc = await page(of.kind === 'show' ? { show: of.id } : { item: of.id })
      const all = headerActions(doc.root)
      const main = all?.find((a) => a.primary) ?? all?.find((a) => a.id === 'play')
      if (main?.action) act(main.action.type === 'play' ? { ...main.action, params: { ...main.action.params, kind: of.kind === 'show' ? 'episode' : of.kind } } : main.action)
      else toast(t('This can’t be played from here. Open it to see why.'), { tone: 'warn' })
    } catch {
      toast(t('This can’t be played from here. Open it to see why.'), { tone: 'warn' })
    } finally { setStarting(false) }
  }

  const art = (of: Hit): ReactNode => of.kind === 'settings'
    ? <IconSettings />
    : <><Placeholder title={of.title} />{of.picture && <img src={of.picture} alt="" decoding="async" onError={(e) => { e.currentTarget.hidden = true }} />}</>
  const does = top && verb(top)
  const settingsList = rest.length > 0 && <section className="search-settings" aria-labelledby="search-settings-h">
    <h2 id="search-settings-h">{t('Settings')}</h2>
    <ul>
      {rest.map((s) => <li key={s.line.to}><Link to={s.line.to}><IconSettings /><span><b>{s.line.title}</b>{s.group && <small>{s.group}</small>}</span></Link></li>)}
    </ul>
  </section>
  return <>
    {under && top && createPortal(
      <section className="search-top" aria-label={t('Top result')}>
        <div className={'search-top-art kind-' + top.kind} aria-hidden="true">{art(top)}</div>
        <div className="search-top-text">
          <p className="search-top-kind">{t('Top result')} · {kindName(top.kind)}</p>
          <h2>{top.title}</h2>
          {top.sub && <p className="muted">{said(top.sub)}</p>}
          <div className="search-top-buttons">
            {does && <button type="button" className="btn primary" disabled={starting} aria-busy={starting} onClick={() => { void play(top) }} aria-label={does + ': ' + top.title}><IconPlay />{does}</button>}
            <Link className={'btn' + (does ? '' : ' primary')} to={top.to} aria-label={t('Open') + ': ' + top.title}>{t('Open')}</Link>
          </div>
        </div>
      </section>, under)}
    {settingsList && (before ? createPortal(settingsList, before) : settingsList)}
    {before && createPortal(<AskForTitle q={q} />, before)}
  </>
}
