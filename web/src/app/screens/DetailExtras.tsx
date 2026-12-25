// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A title's page, what the app adds: beside the header's buttons Play on and Watch party where the server offers
// neither; under it the way up (its library, its show and season) and its genres; at the end TitleFacts.

import { useContext, useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { Link, useNavigate } from 'react-router-dom'
import { t } from '../../i18n'
import { IconDevices, IconPlus, IconTrash, IconUsers } from '../../icons'
import { offerTitleActions, titleBar, type OwnAction } from '../../sdui/render/detailActions'
import type { NodeOf } from '../../sdui/screens'
import { toast } from '../../ui/Toast'
import { addToHouseList, getHouseListTitle, getItem, getMyLimits, getSyncplay, removeFromHouseList, type Item } from '../api/client.generated'
import { useReload } from '../forms'
import { mediaKind } from '../remote/rules'
import { useRemote } from '../remote/RemoteProvider'
import { useMe, useSession } from '../session'
import { allowed } from '../together/party'
import { why } from '../words'
import DiscEpisodes from './DiscEpisodes'
import { AppLibraries } from './libraries'
import { addedButtons, plainId } from './title'
import TitleFacts from './TitleFacts'
import './screens.css'

type Way = { item: Item; above: Item[] }
type Props = { place: 'tools' | 'below'; header: NodeOf<'DetailHeader'> }

export default function DetailExtras({ place, header }: Props) {
  return place === 'tools' ? <Actions header={header} /> : <Below header={header} />
}

/** The house's list, for a film or a show: add it (which votes for it), or take it off for whoever may. A guest has
 *  neither, and a title the server won't tell of has neither. */
function useHouseEntries(kind: string, itemId: string): OwnAction[] {
  const { http } = useSession()
  const me = useMe()
  const id = ['movie', 'show', 'disc'].includes(kind) && me && me.role !== 'guest' ? itemId : ''
  const state = useReload(async () => (id ? { id, at: await getHouseListTitle(http, id) } : null))
  const again = state.reload
  useEffect(() => { again() }, [again, id])
  const at = state.value && state.value.id === id ? state.value.at : null
  const run = (work: Promise<unknown>, said: string) => void work.then(() => { toast(said); state.reload() }, (e) => toast(why(e), { tone: 'danger' }))
  if (!at) return []
  const list: OwnAction[] = []
  if (!at.listed || !at.voted) {
    list.push({ key: 'house', label: at.listed ? t('Vote for it on the house’s list') : t('Add to the house’s list'), icon: <IconPlus />,
      onSelect: () => run(addToHouseList(http, id), at.listed ? t('Your vote is in') : t('Added to the house’s list')) })
  }
  if (at.listed && at.mayRemove) {
    list.push({ key: 'houseRemove', label: t('Take off the house’s list'), icon: <IconTrash />,
      onSelect: () => run(removeFromHouseList(http, id), t('Taken off the house’s list')) })
  }
  return list
}

function Actions({ header }: { header: Props['header'] }) {
  const { http } = useSession()
  const remote = useRemote()
  const navigate = useNavigate()
  const { kind, actions } = header.props ?? {}
  const house = useHouseEntries(kind ?? '', plainId(header.props?.itemId))
  const houseNow = useRef(house)
  houseNow.current = house
  const houseKeys = house.map((h) => h.key + h.label).join()
  // Both must say so: watch parties are on here and for this account, and the profile's limits keep it from nothing.
  const party = useReload(async () => {
    const [info, limits] = await Promise.all([getSyncplay(http), getMyLimits(http)])
    return allowed(info).start && limits.features.watchParties === true
  })
  const add = addedButtons(kind, actions, { playOn: remote.allowed, party: party.value === true })
  const send = () => { void getItem(http, add.plays).then((i) => remote.open({ item: i.id, title: i.title, kind: mediaKind(i.kind) }), (e) => toast(why(e), { tone: 'danger' })) }
  const goParty = () => void navigate('/party?item=' + encodeURIComponent(add.plays))
  // A film, a show, an episode: both go into the header's one "…" menu (sdui/render/detailActions.ts).
  const inMenu = titleBar(kind)
  const act = useRef({ send, goParty })
  act.current = { send, goParty }
  useEffect(() => {
    if (!inMenu) return
    const list: OwnAction[] = []
    if (add.playOn) list.push({ key: 'playOn', label: t('Play on…'), icon: <IconDevices />, onSelect: () => act.current.send() })
    if (add.party) list.push({ key: 'watchParty', label: t('Watch party'), icon: <IconUsers />, onSelect: () => act.current.goParty() })
    for (const h of houseNow.current) list.push({ ...h, onSelect: () => houseNow.current.find((now) => now.key === h.key)?.onSelect?.() })
    offerTitleActions('extras', list)
    return () => offerTitleActions('extras', [])
  }, [inMenu, add.playOn, add.party, add.plays, houseKeys])
  if (inMenu) return null
  return (<>
    {house.map((h) => <button key={h.key} type="button" className="sdui-action" onClick={h.onSelect}><span className="sdui-action-icon">{h.icon}</span><span className="sdui-action-label">{h.label}</span></button>)}
    {add.playOn && <button type="button" className="sdui-action" aria-haspopup="dialog" onClick={send}><span className="sdui-action-icon"><IconDevices /></span><span className="sdui-action-label">{t('Play on…')}</span></button>}
    {add.party && <button type="button" className="sdui-action" onClick={goParty}><span className="sdui-action-icon"><IconUsers /></span><span className="sdui-action-label">{t('Watch party')}</span></button>}
  </>)
}

function Below({ header }: { header: Props['header'] }) {
  const { http } = useSession()
  const { list } = useContext(AppLibraries)
  const kind = header.props?.kind ?? ''
  // A person's or a collection's number is not a title's.
  const id = ['person', 'collection', 'artist'].includes(kind) ? '' : plainId(header.props?.itemId)
  const [way, setWay] = useState<Way | null>(null)
  const here = useRef<HTMLDivElement | null>(null)
  const [end, setEnd] = useState<Element | null>(null)
  useEffect(() => { setEnd(here.current?.closest('.sdui')?.querySelector('[data-sdui-end]') ?? null) }, [id])
  useEffect(() => {
    setWay(null)
    if (!id) return
    let on = true
    void (async () => {
      const item = await getItem(http, id)
      const above: Item[] = []
      // An episode's season, then its show.
      for (let at = item.parentId; at && above.length < 2; at = above[0].parentId) above.unshift(await getItem(http, at))
      if (on) setWay({ item, above })
    })().catch(() => {})
    return () => { on = false }
  }, [http, id])
  const found = way && way.item.id === id ? way : null
  const item = found?.item
  const above = found?.above ?? []
  const library = list?.find((l) => l.id === item?.libraryId)
  // An album or a song keeps no line to its library: its More menu goes there.
  const trail = item?.kind === 'album' || item?.kind === 'track' ? undefined : library
  const show = above.find((a) => a.kind === 'show')
  const season = above.find((a) => a.kind === 'season')
  const up = (i: Item) => (i.kind === 'show' ? '/show/' + encodeURIComponent(i.id) : '/item/' + encodeURIComponent(i.id))
  return (
    <div ref={here} className="screen-way">
      {item && (trail || show || season) && (
        <nav className="screen-trail" aria-label={t('Where this is')}>
          {trail && <span className="screen-way-label">{t('Library')}</span>}
          {trail && <Link to={'/library/' + encodeURIComponent(trail.id)}><bdi>{trail.name}</bdi></Link>}
          {show && <Link to={up(show)}><bdi>{show.title}</bdi></Link>}
          {season && <Link to={show ? up(show) + '?season=' + (season.index ?? 0) : up(season)}>{season.index === 0 ? t('Specials') : t('Season {number}', { number: season.index ?? 0 })}</Link>}
          {item.kind === 'episode' && item.index !== undefined && <span>{t('Episode {number}', { number: item.index })}</span>}
        </nav>
      )}
      {!!item?.genres?.length && library && (
        <nav aria-label={t('Genres')}>
          {item.genres.slice(0, 4).map((g) => <Link key={g} to={'/library/' + encodeURIComponent(library.id) + '?genre=' + encodeURIComponent(g)}><bdi>{g}</bdi></Link>)}
        </nav>
      )}
      {/* A disc's image or folder; a file ripped from one names its disc too, but holds one title. */}
      {item?.disc && (item.source === 'disc-image' || item.source === 'disc-folder') && <DiscEpisodes item={item.id} />}
      {end && id && createPortal(<TitleFacts key={id} kind={kind} id={id} item={item ?? null} libraryId={item?.libraryId ?? ''} />, end)}
    </div>
  )
}
