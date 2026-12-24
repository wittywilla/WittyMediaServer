// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Notifications for the whole signed-in app: follows the server's changes (at the start, on the live event, on waking
// and after a push), draws the cards, and does what a press on a card or on the system's notice asks. The server says
// how loud each one is (show); over something that plays full screen only the urgent ones come.
import { useCallback, useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { useLocation, useNavigate } from 'react-router-dom'
import { t } from '../../i18n'
import { announce } from '../../announce'
import { IconClose } from '../../icons'
import { Button } from '../../ui/Button'
import { toast } from '../../ui/Toast'
import {
  getItem, getPicturePath, listNotificationChanges, readNotifications, remindNotificationLater, removeNotification,
  type Notification as Notice, type NotificationAction,
} from '../api/client.generated'
import { BASE } from '../api/http'
import { useChanges } from '../events'
import { usePlayerHost } from '../player/PlayerHost'
import { ownAddress } from '../screens/natives'
import { useMe, useSession } from '../session'
import { declinedBy, keepDeclined } from '../together/declined'
import { partyChanged } from '../together/seat'
import { playFor } from '../views/catalog'
import { why } from '../words'
import { clearNotices, pushSupported, syncDevice } from './push'
import { apply, dropExpired, hide, partyRoom, reset, useCards } from './store'
import './notify.css'

// "Remind me later" from a card or a system notice: the server takes five minutes to a week.
const LATER_MIN = 60
const SHOWN_MS = 12_000
const AT_ONCE = 3

type Pressed = { id: string; kind?: string; link?: string; item?: string }

export default function Notices() {
  const { http, server } = useSession()
  const me = useMe()
  const navigate = useNavigate()
  const here = useLocation().pathname
  const { playing } = usePlayerHost()
  const cards = useCards()

  // The version is kept for each server and profile, so that a page loaded again shows no old card as new. Each tab goes
  // on from its own: another tab's would skip what this one hasn't drawn.
  const key = 'wms.notify.v.' + server.id + '.' + me.id
  const version = useRef<string | null>(null)
  const asking = useRef(false)
  const again = useRef(false)
  // A request still on its way when the profile is left must not fill the next one's cards.
  const alive = useRef(true)
  useEffect(() => { alive.current = true; return () => { alive.current = false; reset() } }, [])
  const look = useCallback(async () => {
    again.current = true
    if (asking.current) return
    asking.current = true
    try {
      while (again.current) {
        again.current = false
        if (version.current === null) { try { version.current = localStorage.getItem(key) ?? '' } catch { version.current = '' } }
        const changes = await listNotificationChanges(http, version.current ? { since: version.current } : undefined)
        if (!alive.current) return
        version.current = changes.version
        try { localStorage.setItem(key, changes.version) } catch { /* for this visit only */ }
        for (const n of apply(changes)) announce(n.body ? n.title + '. ' + n.body : n.title)
        const badge = navigator as Navigator & { setAppBadge?: (n: number) => Promise<void>; clearAppBadge?: () => Promise<void> }
        void (changes.unread ? badge.setAppBadge?.(changes.unread) : badge.clearAppBadge?.())?.catch(() => {})
        void clearNotices(me.id, changes.whole ? changes.notifications.map((n) => n.id) : changes.gone, changes.whole).catch(() => {})
      }
    } catch { /* the next event, wake or push asks again */ } finally { asking.current = false }
  }, [http, key, me.id])

  useChanges(['notifications'], () => void look())
  useEffect(() => {
    void look()
    // At each start: what the system allows, so that the settings here and there agree.
    void syncDevice(http).catch(() => {})
    const woke = () => { if (!document.hidden) void look() }
    document.addEventListener('visibilitychange', woke)
    window.addEventListener('online', woke)
    return () => { document.removeEventListener('visibilitychange', woke); window.removeEventListener('online', woke) }
  }, [http, look])

  const open = (link: string) => {
    // Only places in this app.
    if (!link.startsWith('/') || link.startsWith('//')) return
    const room = partyRoom(link)
    // The press was made here: the party page joins without asking again.
    if (room) void navigate('/party', { state: { accept: room } })
    else void navigate(ownAddress(link))
  }
  const press = async (n: Pressed, action: string, link = n.link, item = n.item) => {
    hide(n.id)
    try {
      if (action === 'later') await remindNotificationLater(http, n.id, { minutes: LATER_MIN })
      else if (action === 'dismiss') {
        const room = partyRoom(n.link)
        if (room) { keepDeclined(me.id, [...declinedBy(me.id), room]); partyChanged() }
        await removeNotification(http, n.id)
      } else {
        if (document.fullscreenElement) void document.exitFullscreen().catch(() => {})
        if (action === 'play' && item) {
          const to = await playFor(http, item, true, (await getItem(http, item)).kind)
          if (to) void navigate(to)
        } else if (link) open(link)
        await readNotifications(http, { ids: [n.id] })
      }
    } catch (e) { toast(why(e), { tone: 'danger' }) }
    void look()
  }

  // A press on the system's notice, and word of a push message, from the service worker.
  const pressed = useRef(press)
  pressed.current = press
  useEffect(() => {
    if (!pushSupported()) return
    const heard = (e: MessageEvent) => {
      const said = e.data as { type?: string; action?: string; notice?: Pressed & { account: string; actions?: NotificationAction[] } }
      if (said?.type === 'wms-push') void look()
      if (said?.type !== 'wms-press' || !said.notice) return
      // Another profile's: whose it is signs in first.
      if (said.notice.account !== me.id) { void navigate('/switch'); return }
      const chosen = said.notice.actions?.find((a) => a.kind === said.action)
      void pressed.current(said.notice, said.action ?? 'open', chosen?.link ?? said.notice.link, chosen?.item ?? said.notice.item)
    }
    navigator.serviceWorker.addEventListener('message', heard)
    navigator.serviceWorker.startMessages()
    return () => navigator.serviceWorker.removeEventListener('message', heard)
  }, [look, me.id, navigate])

  // Taken away when its time is over, without asking.
  useEffect(() => {
    const ends = cards.flatMap((c) => (c.expiresAt ? [Date.parse(c.expiresAt)] : []))
    if (!ends.length) return
    const timer = window.setTimeout(dropExpired, Math.min(2 ** 31 - 1, Math.max(0, Math.min(...ends) - Date.now())))
    return () => window.clearTimeout(timer)
  }, [cards])

  const [screen, setScreen] = useState<Element | null>(() => document.fullscreenElement)
  useEffect(() => {
    const changed = () => setScreen(document.fullscreenElement)
    document.addEventListener('fullscreenchange', changed)
    return () => document.removeEventListener('fullscreenchange', changed)
  }, [])

  const full = !!screen || (!!playing && !playing.docked) || /^\/play\/disc\//.test(here)
  const shown = (full ? cards.filter((c) => c.urgent) : cards).slice(-AT_ONCE)
  if (!shown.length) return null
  // Inside what has the screen, or it wouldn't be seen; a bare video element can hold nothing.
  const into = screen && !(screen instanceof HTMLMediaElement) ? screen : document.body
  return createPortal(
    <div className="nt-host" role="region" aria-label={t('Notifications')}>
      {shown.map((n) => <Card key={n.id} notice={n} press={(action, link, item) => void press(n, action, link, item)} />)}
    </div>, into)
}

function Card({ notice, press }: { notice: Notice; press: (action: string, link?: string, item?: string) => void }) {
  const [held, setHeld] = useState(false)
  // An urgent one waits to be answered; the others go back to the bell, not while being pointed at or used.
  useEffect(() => {
    if (notice.urgent || held) return
    const timer = window.setTimeout(() => hide(notice.id), SHOWN_MS)
    return () => window.clearTimeout(timer)
  }, [notice, held])
  const heading = 'nt-' + notice.id
  const words = <><strong id={heading} dir="auto">{notice.title}</strong>{notice.body && <span dir="auto">{notice.body}</span>}</>
  return (
    <article className={'nt-card' + (notice.urgent ? ' urgent' : '')} aria-labelledby={heading}
      onPointerEnter={() => setHeld(true)} onPointerLeave={() => setHeld(false)} onFocus={() => setHeld(true)}
      onBlur={(e) => { if (!e.currentTarget.contains(e.relatedTarget)) setHeld(false) }}
      onKeyDown={(e) => { if (e.key === 'Escape') { e.stopPropagation(); hide(notice.id) } }}>
      {notice.picture && <img className="nt-picture" src={BASE + getPicturePath(notice.picture)} alt="" onError={(e) => { e.currentTarget.hidden = true }} />}
      {notice.link
        ? <button type="button" className="nt-words" onClick={() => press('open')}>{words}</button>
        : <div className="nt-words">{words}</div>}
      <button type="button" className="nt-close" aria-label={t('Close')} onClick={() => hide(notice.id)}><IconClose size={16} /></button>
      {notice.actions.length > 0 && (
        <div className="nt-actions">
          {notice.actions.map((a, i) => (
            <Button key={a.kind} size="sm" variant={i === 0 ? 'primary' : undefined} onClick={() => press(a.kind, a.link ?? notice.link, a.item ?? notice.item)}>{a.title}</Button>
          ))}
        </div>
      )}
    </article>
  )
}
