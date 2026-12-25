// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What a press on a notification does: the same for a card, the system's notice and the list (/notifications).
import { useNavigate } from 'react-router-dom'
import { toast } from '../../ui/Toast'
import { getItem, readNotifications, answerNotification, remindNotificationLater, removeNotification, type NotificationAction } from '../api/client.generated'
import { ownAddress } from '../screens/natives'
import { useMe, useSession } from '../session'
import { declinedBy, keepDeclined } from '../together/declined'
import { partyChanged } from '../together/seat'
import { playFor } from '../views/catalog'
import { why } from '../words'
import { hide, partyRoom } from './store'

// "Remind me later": the server takes five minutes to a week.
const LATER_MIN = 60

export type Pressed = { id: string; kind?: string; link?: string; item?: string }

/** `action` is one of the server's action kinds; 'open' is a press on the notification itself. */
export function useNoticeActions() {
  const { http } = useSession()
  const me = useMe()
  const navigate = useNavigate()
  const open = (link: string) => {
    // Only places in this app.
    if (!link.startsWith('/') || link.startsWith('//')) return
    const room = partyRoom(link)
    // The press was made here: the party page joins without asking again.
    if (room) void navigate('/party', { state: { accept: room } })
    else void navigate(ownAddress(link))
  }
  return async (n: Pressed, action: string, link = n.link, item = n.item) => {
    hide(n.id)
    try {
      if (action === 'later') await remindNotificationLater(http, n.id, { minutes: LATER_MIN })
      else if (action.startsWith('answer:')) await answerNotification(http, n.id, { answer: action.slice(7) })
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
  }
}

/** Which button was pressed (public/sw.js says it the same way): several answers are all of one kind, so theirs is part of it. */
export const pressedId = (a: NotificationAction) => (a.kind === 'answer' ? 'answer:' + a.answer : a.kind)
