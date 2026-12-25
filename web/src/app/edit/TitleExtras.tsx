// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Title extras (WEB-666, and the services of WEB-652): the trailers, extras and other copies attached to a title, and
// the streaming services that list it. Read-only; as a section of a page or as a dialog of its own.

import { Link } from 'react-router-dom'
import { date, t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Dialog } from '../../ui/Overlay'
import { getItem, getTitleListings, type Attached, type Item, type TitleListings } from '../api/client.generated'
import { useReload } from '../forms'
import { playPath, playRoute } from '../player/media'
import { useSession } from '../session'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { prefixedShow } from './rules.ts'
import { Note } from './Note'
import { WhereToWatch } from './WhereToWatch'

export function TitleExtrasDialog({ itemId, close }: { itemId: string; close: () => void }) {
  return (
    <Dialog title={t('Extras and versions')} onClose={close} actions={<Button variant="primary" onClick={close}>{t('Close')}</Button>}>
      <TitleExtras itemId={itemId} onGo={close} whenEmpty={t('This title has no extras or other versions.')} />
    </Dialog>
  )
}

const extraName = (kind?: string) => {
  switch (kind) {
    case 'trailer': return t('Trailer')
    case 'featurette': return t('Featurette')
    case 'behind-the-scenes': return t('Behind the scenes')
    case 'deleted-scene': return t('Deleted scene')
    case 'interview': return t('Interview')
    case 'short': return t('Short')
    case 'commentary': return t('Commentary')
    case 'gallery': return t('Gallery')
    default: return t('Extra')
  }
}

export function TitleExtras({ itemId, onGo, whenEmpty }: { itemId: string; onGo?: () => void; whenEmpty?: string }) {
  const { http, me } = useSession()
  const { value, failed, reload } = useReload(async (): Promise<{ item: Item; listings: TitleListings | null }> => {
    const show = prefixedShow(itemId)
    const item = await getItem(http, show ?? itemId)
    // The page is whole without the services.
    const listings = await getTitleListings(http, item.kind === 'show' ? 'show' : 'item', item.id).catch(() => null)
    return { item, listings }
  })
  if (!value) return failed ? <LoadFailed what={t('Extras and versions')} why={why(failed)} retry={reload} /> : <Spinner />
  const attached = value.item.attached ?? []
  const versions = attached.filter((a) => a.link === 'version')
  const extras = attached.filter((a) => a.link === 'extra')
  const l = value.listings
  const listed = l && l.enabled && l.platforms.length > 0
  // A version plays as the main title, from its own file.
  const main = value.item.attachedTo?.id ?? value.item.id
  const row = (a: Attached, about: string) => (
    <li key={a.id}>
      <Link className="btn sm" to={a.link === 'version' ? playPath(main, { version: a.id }) : playRoute(a.id)} onClick={onGo} aria-label={t('Play {title}', { title: a.title })}>{t('Play')}</Link>
      <span className="te-grow"><bdi>{a.title}</bdi> <span className="muted">{[about, a.height ? a.height + 'p' : '', a.runtimeMs ? t('{count} min', { count: Math.max(1, Math.round(a.runtimeMs / 60000)) }) : ''].filter(Boolean).join(' · ')}</span></span>
    </li>
  )
  // Where it can be watched says nothing until the server has something to say.
  const empty = !versions.length && !extras.length && !listed
  return (
    <div className="te-stack">
      {empty && whenEmpty && <p className="muted">{whenEmpty}</p>}
      <WhereToWatch itemId={value.item.id} />
      {versions.length > 0 && <section className="te-section" aria-label={t('Other versions')}><h3>{t('Other versions')}</h3><ul className="te-list">{versions.map((v) => row(v, v.label ?? ''))}</ul>{me?.role === 'admin' ? <p><Link to="/settings/versions" onClick={onGo}>{t('Join or part versions')}</Link></p> : null}</section>}
      {extras.length > 0 && <section className="te-section" aria-label={t('Bonus features')}><h3>{t('Bonus features')}</h3><ul className="te-list">{extras.map((x) => row(x, extraName(x.extraType)))}</ul></section>}
      {listed && (
        <section className="te-section" aria-label={t('Also listed on')}>
          <h3>{t('Also listed on')}</h3>
          <ul className="te-list">{l.platforms.map((p) => <li key={p.key}><bdi>{p.name}</bdi></li>)}</ul>
          <p className="muted">{t('Nothing plays from these services.')} {l.asOf ? t('Listed for {region}, as of {date}.', { region: l.region, date: date(l.asOf) }) : t('Listed for {region}.', { region: l.region })} {l.attribution}</p>
          <Note kind="listings" />
        </section>
      )}
    </div>
  )
}
