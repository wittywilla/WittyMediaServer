// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The bell's list (/notifications): this profile's notifications, the newest first, with what a card offers. It follows
// the server's changes, so what is done on another device shows here too.
import { useEffect, useRef, useState } from 'react'
import { date, relative, t } from '../../i18n'
import { IconBell, IconClose } from '../../icons'
import { Button, IconButton, LinkButton } from '../../ui/Button'
import { EmptyState } from '../../ui/EmptyState'
import { toast } from '../../ui/Toast'
import { getPicturePath, listNotifications, readNotifications, type Notification as Notice, type NotificationList } from '../api/client.generated'
import { BASE } from '../api/http'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { useSession } from '../session'
import { isGrownUp } from '../people/rules'
import { LoadFailed, PageHead, Spinner } from '../ui/parts'
import { why } from '../words'
import { useNoticeActions, pressedId } from './press'
import { expired, useUnread } from './store'
import './page.css'

// The most the server gives at once.
const PAGE = 100

/** When it was made: "5 minutes ago", and after a week the day. */
function when(at: string): string {
  const seconds = (Date.parse(at) - Date.now()) / 1000
  const ago = -seconds
  if (ago < 60) return relative(0, 'second')
  if (ago < 3600) return relative(Math.round(seconds / 60), 'minute')
  if (ago < 86400) return relative(Math.round(seconds / 3600), 'hour')
  if (ago < 7 * 86400) return relative(Math.round(seconds / 86400), 'day')
  return date(at)
}

export default function NotificationsPage() {
  const { http, me } = useSession()
  // How many to show: more is asked for by a press.
  const wanted = useRef(50)
  const { value, failed, reload } = useReload(async () => {
    let all: NotificationList = await listNotifications(http, { limit: Math.min(PAGE, wanted.current) })
    let more = all.notifications.length === Math.min(PAGE, wanted.current)
    while (more && all.notifications.length < wanted.current) {
      const limit = Math.min(PAGE, wanted.current - all.notifications.length)
      const next = await listNotifications(http, { limit, before: all.notifications[all.notifications.length - 1].id })
      all = { ...all, notifications: [...all.notifications, ...next.notifications] }
      more = next.notifications.length === limit
    }
    return { ...all, more }
  })
  useChanges(['notifications'], reload)
  // The bell's number changed: so did the list.
  const unread = useUnread()
  useEffect(() => { reload() }, [unread, reload])
  const press = useNoticeActions()
  const [busy, setBusy] = useState(false)

  const act = async (n: Notice, action: string, link?: string, item?: string) => {
    await press(n, action, link, item)
    reload()
  }
  const readAll = async () => {
    setBusy(true)
    try { await readNotifications(http, {}) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false); reload() }
  }
  const shown = value?.notifications.filter((n) => !expired(n)) ?? []
  return (
    <div className="nl-page">
      <PageHead title={t('Notifications')} actions={<>
        {!!value?.unread && <Button busy={busy} onClick={() => void readAll()}>{t('Mark all read')}</Button>}
        <LinkButton to="/settings/notifications">{t('Notification settings')}</LinkButton>
      </>} />
      {!value ? (failed ? <LoadFailed what={t('Notifications')} why={why(failed)} retry={reload} /> : <Spinner />)
        : !shown.length ? <EmptyState icon={<IconBell />} title={t('Nothing new')} text={isGrownUp(me?.role ?? 'guest') ? t('New episodes, finished recordings, invitations and sign-ins show up here.') : t('New titles and episodes, and answers to what you asked for, show up here.')} />
          : <ul className="nl-list">{shown.map((n) => <Item key={n.id} notice={n} act={act} />)}</ul>}
      {value?.more && <div className="nl-more"><Button onClick={() => { wanted.current += 50; reload() }}>{t('Show more')}</Button></div>}
    </div>
  )
}

function Item({ notice, act }: { notice: Notice; act: (n: Notice, action: string, link?: string, item?: string) => void }) {
  const heading = 'nl-' + notice.id
  const words = <>
    <strong id={heading} dir="auto">{notice.title}</strong>
    {notice.body && <span dir="auto">{notice.body}</span>}
  </>
  return (
    <li>
      <article className={'nl-item' + (notice.read ? '' : ' unread')} aria-labelledby={heading}>
        {notice.picture && <img className="nl-picture" src={BASE + getPicturePath(notice.picture)} alt="" loading="lazy" onError={(e) => { e.currentTarget.hidden = true }} />}
        <div className="nl-main">
          {notice.link
            ? <button type="button" className="nl-words" onClick={() => act(notice, 'open')}>{words}</button>
            : <div className="nl-words">{words}</div>}
          <p className="nl-when">
            {!notice.read && <b>{t('Unread')}</b>}
            <time dateTime={notice.createdAt} title={date(notice.createdAt, { dateStyle: 'medium', timeStyle: 'short' })}>{when(notice.createdAt)}</time>
          </p>
          {notice.actions.length > 0 && (
            <div className="nl-actions">
              {notice.actions.map((a, i) => (
                <Button key={pressedId(a)} size="sm" variant={i === 0 ? 'primary' : undefined} aria-describedby={heading} onClick={() => act(notice, pressedId(a), a.link ?? notice.link, a.item ?? notice.item)}>{a.title}</Button>
              ))}
            </div>
          )}
        </div>
        {!notice.actions.some((a) => a.kind === 'dismiss') && (
          <IconButton className="nl-remove" label={t('Remove')} aria-describedby={heading} onClick={() => act(notice, 'dismiss')}><IconClose size={16} /></IconButton>
        )}
      </article>
    </li>
  )
}
