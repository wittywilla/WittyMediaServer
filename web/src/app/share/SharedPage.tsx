// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What someone sees when they open a link they were sent: only what was shared, and no way into the server. No account,
// no menu.
import { LanguageGlobe } from '../language/corner'
import { useEffect, useRef, useState, type SyntheticEvent } from 'react'
import { Link } from 'react-router-dom'
import '../../gallery.css'
import { date, t } from '../../i18n'
import { IconClose, IconLeft, IconPlay, IconRight } from '../../icons'
import { Button, IconButton } from '../../ui/Button'
import { getSharedPlayback, openShare, type SharedItem, type SharedLink } from '../api/client.generated'
import { Failed } from '../api/http'
import { useSession } from '../session'
import { useHeadingFocus, useTitle } from '../ui/a11y'
import { Spinner, StandaloneCard } from '../ui/parts'
import { useLockout } from '../people/Lockout'
import { why } from '../words'
import './share.css'

export default function SharedPage({ secret }: { secret: string }) {
  const { http, server } = useSession()
  const [link, setLink] = useState<SharedLink | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [tries, setTries] = useState(0)
  const [open, setOpen] = useState<number | null>(null)
  const { locked, note, refused, clear } = useLockout()
  useEffect(() => {
    let on = true
    setFailed(null)
    clear()
    openShare(http, secret).then((l) => {
      if (!on) return
      setLink(l)
      if (l.items.length === 1) setOpen(0)
    }, (e) => { if (on) { setFailed(e); refused(e) } })
    return () => { on = false }
  }, [http, secret, tries, clear, refused])
  useTitle(link?.title ?? t('Shared with you'))
  useHeadingFocus(link ? 'link' : failed ? 'failed' : 'waiting', !!failed)

  if (failed) {
    const gone = failed instanceof Failed && failed.status === 404
    return (
      <StandaloneCard server={server}>
        <h1>{gone ? t('This link has ended, or it was never valid.') : t('Something went wrong')}</h1>
        {note || <p className="sa-lead" role="alert">{gone ? t('Ask the person who sent it for a new one.') : why(failed)}</p>}
        {!gone && <div className="sa-actions"><Button variant="primary" size="big" disabled={locked} onClick={() => setTries(tries + 1)}>{t('Try again')}</Button></div>}
      </StandaloneCard>
    )
  }
  if (!link) return <StandaloneCard server={server}><h1 className="sr-only">{t('Loading')}</h1><Spinner /></StandaloneCard>
  return (
    <main className="gal-public" id="main" tabIndex={-1}>
      <LanguageGlobe />
      <header className="share-head">
        <p className="muted">{t('Shared with you')}</p>
        <h1>{link.title}</h1>
        {link.expiresAt && <p className="muted">{t('Until {time}', { time: date(link.expiresAt) })}</p>}
      </header>
      {link.items.length
        ? <ul className="gal-grid share-grid">{link.items.map((item, i) => <li key={item.id}><Tile item={item} open={() => setOpen(i)} /></li>)}</ul>
        : <p>{t('There’s nothing in this link any more.')}</p>}
      <p className="share-foot"><Link to="/legal">{t('Legal')}</Link></p>
      {open !== null && link.items[open] && <Viewer items={link.items} at={open} go={setOpen} secret={secret} />}
    </main>
  )
}

function Tile({ item, open }: { item: SharedItem; open: () => void }) {
  // As wide as the picture is, once it is known.
  const shaped = (e: SyntheticEvent<HTMLImageElement>) => {
    const { naturalWidth: w, naturalHeight: h } = e.currentTarget
    const tile = e.currentTarget.closest<HTMLElement>('li')
    if (w && h && tile) tile.style.setProperty('--shape', String(Math.min(3, Math.max(0.4, w / h))))
  }
  return (
    <button type="button" className="gal-tile" aria-label={item.kind === 'video' ? t('Play {title}', { title: item.title }) : item.title} onClick={open}>
      {item.picture ? <img src={`${item.picture}?w=480`} alt="" loading="lazy" decoding="async" onLoad={shaped} /> : <span className="share-name">{item.title}</span>}
      {item.kind === 'video' && <span className="gal-badge" aria-hidden="true"><IconPlay size={14} /></span>}
    </button>
  )
}

function Viewer({ items, at, go, secret }: { items: SharedItem[]; at: number; go: (i: number | null) => void; secret: string }) {
  const item = items[at]
  const more = at + 1 < items.length
  const root = useRef<HTMLDivElement>(null)
  // The viewer takes the focus, so that its keys work, and gives it back to the tile it was opened from.
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null
    root.current?.focus()
    return () => before?.focus()
  }, [])
  // The arrow that was pressed is gone at either end.
  useEffect(() => { if (!root.current?.contains(document.activeElement)) root.current?.focus() }, [at])
  return (
    <div className="gal-viewer" ref={root} role="dialog" aria-modal="true" aria-label={item.title} tabIndex={-1}
      onKeyDown={(e) => {
        // A video's own controls use the arrows while they have the focus.
        const inVideo = (e.target as HTMLElement).tagName === 'VIDEO'
        if (e.key === 'ArrowLeft' && !inVideo && at > 0) { e.preventDefault(); go(at - 1) }
        else if (e.key === 'ArrowRight' && !inVideo && more) { e.preventDefault(); go(at + 1) }
        else if (['Escape', 'GoBack', 'BrowserBack'].includes(e.key)) { e.preventDefault(); go(null) }
      }}>
      <div className="gal-stage">
        {item.kind === 'video' ? <SharedVideo key={item.id} secret={secret} item={item} /> : <img key={item.id} className="gal-img" src={`${item.picture}?w=1920`} alt={item.title} />}
        {at > 0 && <button type="button" className="gal-nav share-nav prev" onClick={() => go(at - 1)} aria-label={t('Previous')}><IconLeft size={32} /></button>}
        {more && <button type="button" className="gal-nav share-nav next" onClick={() => go(at + 1)} aria-label={t('Next')}><IconRight size={32} /></button>}
      </div>
      <div className="gal-v-bar">
        <IconButton label={t('Close')} hideTip onClick={() => go(null)}><IconClose /></IconButton>
        <div className="gal-v-title"><b>{item.title}</b>{items.length > 1 && <span aria-live="polite">{t('{n} of {total}', { n: at + 1, total: items.length })}</span>}</div>
        {item.original && <a className="btn sm" href={item.original} download>{t('Download')}</a>}
      </div>
    </div>
  )
}

type Hls = { loadSource: (url: string) => void; attachMedia: (m: HTMLMediaElement) => void; on: (event: string, f: (e: string, about: { fatal: boolean }) => void) => void; destroy: () => void }

function SharedVideo({ secret, item }: { secret: string; item: SharedItem }) {
  const { http } = useSession()
  const video = useRef<HTMLVideoElement>(null)
  const [trouble, setTrouble] = useState('')
  const [tries, setTries] = useState(0)
  useEffect(() => {
    let on = true
    let hls: Hls | null = null
    setTrouble('')
    const start = async () => {
      const how = await getSharedPlayback(http, secret, item.id)
      const v = video.current
      if (!on || !v) return
      if (!how.url) { setTrouble(how.message || t('This video can’t be played here.')); return }
      if (how.state === 'stream' && !v.canPlayType('application/vnd.apple.mpegurl')) {
        const { default: Hls } = await import('hls.js')
        if (!on) return
        // The server may be converting other videos: a piece is asked for again for as long as that takes.
        const h = new Hls({ fragLoadingTimeOut: 60000, fragLoadingMaxRetry: 6, manifestLoadingMaxRetry: 3, manifestLoadingRetryDelay: 2000 }) as unknown as Hls
        h.on('hlsError', (_, about) => { if (on && about.fatal) setTrouble(t('The video stopped. Your server may be busy.')) })
        h.loadSource(how.url)
        h.attachMedia(v)
        hls = h
      } else v.src = how.url
      void v.play().catch(() => { /* the browser wants a press first */ })
    }
    start().catch((e) => { if (on) setTrouble(why(e)) })
    return () => { on = false; hls?.destroy() }
  }, [http, secret, item.id, tries])
  if (trouble) return <div className="share-trouble"><p role="alert">{trouble}</p><Button onClick={() => setTries(tries + 1)}>{t('Try again')}</Button></div>
  return <video ref={video} className="gal-img" controls playsInline aria-label={item.title} poster={item.picture ? `${item.picture}?w=1280` : undefined} onError={() => setTrouble(t('This video can’t be played here.'))} />
}
