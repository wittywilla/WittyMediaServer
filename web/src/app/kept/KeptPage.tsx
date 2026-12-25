// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Downloads: what is kept on this device, how it comes along, what it takes up, and taking it away. The same list stands
// on the app's own page (/downloads) and on the one that opens with no network (Unreachable.tsx).
import { useEffect, useMemo, useState } from 'react'
import { Link } from 'react-router-dom'
import { t } from '../../i18n'
import { IconDownload, IconFilm, IconPause, IconPlay, IconRefresh, IconTrash } from '../../icons'
import { fileSizeText } from '../../sizeText'
import { Button, LinkButton } from '../../ui/Button'
import { EmptyState } from '../../ui/EmptyState'
import { ask } from '../../ui/Overlay'
import { useSession } from '../session'
import { Bar, PageHead, Spinner } from '../ui/parts'
import { canKeep } from './flag'
import { goOnWith, lookAfter, pause, remove, timeHere, useKept } from './keeper'
import { percent, playable, room, type Kept } from './model.ts'
import { getExtras, listKept } from './store.ts'
import { takeAway } from './takeAway'
import { aboutKept, howKept, whyNot } from './words'
import './kept.css'

/** The page in the app. */
export default function KeptPage() {
  const { me } = useSession()
  useEffect(() => { void lookAfter(true) }, [])
  return (
    <div className="kp-page">
      <PageHead title={t('Downloads')} desc={t('Movies and episodes on this device, to watch without a connection.')} />
      {canKeep() ? <KeptList account={me!.id} adult={me!.role === 'admin' || me!.role === 'adult'} />
        : <EmptyState icon={<IconDownload />} title={t('Downloads don’t work here')} text={whyNot()} action={<LinkButton to="/">{t('Go to Home')}</LinkButton>} />}
    </div>
  )
}

/** `away`: there is no server to go back to, so nothing points to its pages. */
export function KeptList({ account, adult, away }: { account: string; adult?: boolean; away?: boolean }) {
  const all = useKept(account)
  const now = useNow()
  if (!all || !now) return <Spinner />
  return (<>
    {!all.length ? <EmptyState icon={<IconDownload />} title={t('Nothing on this device yet')} text={away ? undefined : t('Open a movie or an episode, press More, then Download.')} action={away ? undefined : <LinkButton variant="primary" to="/">{t('Go to Home')}</LinkButton>} />
      : <ul className="kp-list">{all.map((k) => <Row key={k.key} k={k} now={now} away={away} />)}</ul>}
    <Room all={all} account={account} adult={!!adult && !away} />
  </>)
}

function useNow() {
  const [now, setNow] = useState(0)
  useEffect(() => {
    const read = () => void timeHere().then(setNow, () => setNow(Date.now()))
    read()
    const timer = window.setInterval(read, 60_000)
    return () => window.clearInterval(timer)
  }, [])
  return now
}

function Row({ k, now, away }: { k: Kept; now: number; away?: boolean }) {
  const picture = usePicture(k)
  const can = playable(k, now)
  const part = k.state === 'ready' && k.runtimeMs && !k.watched ? Math.min(100, Math.round((k.positionMs / k.runtimeMs) * 100)) : 0
  const going = k.state === 'waiting' || k.state === 'making' || k.state === 'getting'
  return (
    <li className="kp-row">
      <span className="kp-picture" aria-hidden="true">{picture ? <img src={picture} alt="" /> : <IconFilm />}</span>
      <div className="kp-words">
        <h2>{away ? <bdi>{k.title}</bdi> : <Link to={'/item/' + encodeURIComponent(k.item)}><bdi>{k.title}</bdi></Link>}</h2>
        <p>{aboutKept(k)}</p>
        <p className={'kp-how' + (k.state === 'failed' ? ' bad' : '')}>{howKept(k, now)}</p>
        {k.state !== 'ready' && k.state !== 'failed' && <Bar value={percent(k)} label={k.title} />}
        {part >= 1 && <Bar value={part} label={t('Watched')} />}
      </div>
      <div className="kp-acts" data-nav-group>
        {can && <LinkButton variant="primary" icon={<IconPlay />} to={'/downloads/' + encodeURIComponent(k.item)} aria-label={part >= 1 ? t('Resume {title}', { title: k.title }) : t('Play {title}', { title: k.title })}>{part >= 1 ? t('Resume') : t('Play')}</LinkButton>}
        {going && !away && <Button icon={<IconPause />} aria-label={t('Pause {title}', { title: k.title })} onClick={() => void pause(k.key)}>{t('Pause')}</Button>}
        {k.state === 'paused' && !away && <Button variant="primary" icon={<IconDownload />} aria-label={t('Resume {title}', { title: k.title })} onClick={() => void goOnWith(k.key)}>{t('Resume')}</Button>}
        {k.state === 'failed' && !away && <Button icon={<IconRefresh />} aria-label={t('Try {title} again', { title: k.title })} onClick={() => void goOnWith(k.key)}>{t('Try again')}</Button>}
        <Button variant="ghost" icon={<IconTrash />} aria-label={t('Remove {title}', { title: k.title })} onClick={() => void takeAway(k)}>{t('Remove')}</Button>
      </div>
    </li>
  )
}

function usePicture(k: Kept): string | undefined {
  const [url, setUrl] = useState<string>()
  // It comes a moment after the title itself: read again as the state changes, until there is one.
  useEffect(() => {
    if (url) return
    let on = true
    void getExtras(k.key).then((e) => { if (on && e.poster) setUrl(URL.createObjectURL(e.poster)) }, () => {})
    return () => { on = false }
  }, [k.key, k.state, url])
  useEffect(() => () => { if (url) URL.revokeObjectURL(url) }, [url])
  return url
}

/** What it all takes up, and what is left. Another profile's downloads are counted, never named. */
function Room({ all, account, adult }: { all: Kept[]; account: string; adult: boolean }) {
  const used = useMemo(() => all.reduce((n, k) => n + (k.state === 'ready' ? k.bytes : k.got), 0), [all])
  const [about, setAbout] = useState<{ left: number | null; others: Kept[]; firm: boolean } | null>(null)
  const size = all.map((k) => k.key + k.state).join()
  useEffect(() => {
    let on = true
    void Promise.all([navigator.storage.estimate(), listKept(), navigator.storage.persisted?.() ?? false]).then(([estimate, every, firm]) => {
      if (on) setAbout({ left: room(estimate, every), others: every.filter((k) => k.account !== account), firm })
    }, () => {})
    return () => { on = false }
  }, [size, account])
  if (!about || (!all.length && !about.others.length)) return null
  const theirs = about.others.reduce((n, k) => n + k.got, 0)
  const total = used + theirs + (about.left ?? 0)
  const clear = async () => {
    if (!await ask({ title: t('Remove the other profiles’ downloads?'), body: t('They free {size} on this device. Their titles stay on your server.', { size: fileSizeText(theirs) }), confirm: t('Remove'), danger: true })) return
    for (const k of about.others) await remove(k.key)
  }
  return (
    <section className="kp-room" aria-label={t('Storage')}>
      {about.left !== null && <div className="kp-meter" aria-hidden="true"><i style={{ inlineSize: (used / total) * 100 + '%' }} /><i className="others" style={{ inlineSize: (theirs / total) * 100 + '%' }} /></div>}
      <p><strong>{t('{size} used by your downloads', { size: fileSizeText(used) })}</strong>{about.left !== null && <span>{t('{size} free for more', { size: fileSizeText(about.left) })}</span>}</p>
      {theirs > 0 && <p><span>{t('Other profiles’ downloads take up {size}.', { size: fileSizeText(theirs) })}</span>{adult && <Button size="sm" variant="ghost" onClick={() => void clear()}>{t('Remove them')}</Button>}</p>}
      {!about.firm && used > 0 && <p className="kp-note">{t('If this device runs low on space, the browser may clear these downloads. Adding this app to the home screen or the dock makes that less likely.')}</p>}
    </section>
  )
}
