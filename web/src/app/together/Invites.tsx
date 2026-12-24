// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Invitations to watch parties, and the way back to a party whose seat is still kept, wherever in the app the person is:
// asked for now and then while the page shows, and not at all while it is hidden. Opening one goes to the party page,
// which joins: the press was made here.
import { useEffect, useState } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { getSyncplay, type SyncListing } from '../api/client.generated'
import { partyRoom, useCards } from '../notify/store'
import { useMe, useSession } from '../session'
import { declinedBy, keepDeclined } from './declined'
import { allowed } from './party'
import { keepRoom, keptRoom, PARTY_CHANGED, seated } from './seat'
import './together.css'

const ON_MS = 30_000, OFF_MS = 300_000

export default function Invites() {
  const { http } = useSession()
  const me = useMe()
  const navigate = useNavigate()
  const here = useLocation().pathname
  const [rooms, setRooms] = useState<SyncListing[]>([])
  useEffect(() => {
    let on = true
    let timer: ReturnType<typeof setTimeout> | undefined
    let fails = 0
    const look = async () => {
      clearTimeout(timer)
      // Hidden: nothing is asked and no timer runs; showing the page asks again.
      if (document.hidden) return
      let next = OFF_MS
      try {
          const info = await getSyncplay(http)
          if (!on) return
          fails = 0
          const said = declinedBy(me.id)
          const still = said.filter((id) => info.rooms.some((r) => r.id === id))
          if (info.enabled && still.length !== said.length) keepDeclined(me.id, still)
          setRooms(allowed(info).join ? info.rooms.filter((r) => (r.memberId ? r.id === keptRoom() && r.id !== seated()?.room.id : r.invited && !still.includes(r.id))) : [])
          next = info.enabled ? ON_MS : OFF_MS
      } catch { next = Math.min(OFF_MS, ON_MS * 2 ** ++fails); if (on) setRooms([]) }
      if (on) timer = setTimeout(() => void look(), next)
    }
    const shown = () => { if (!document.hidden) void look() }
    void look()
    document.addEventListener('visibilitychange', shown)
    window.addEventListener(PARTY_CHANGED, shown)
    return () => { on = false; clearTimeout(timer); document.removeEventListener('visibilitychange', shown); window.removeEventListener(PARTY_CHANGED, shown) }
  }, [http, me.id])

  // The party page lists them itself, and a full-screen player is not talked over.
  // One with a notification card on the screen is answered there.
  const carded = useCards().map((c) => partyRoom(c.link))
  const open = /^\/(party|play)(\/|$)/.test(here) ? [] : rooms.filter((r) => !carded.includes(r.id))
  const gone = (id: string) => setRooms((was) => was.filter((r) => r.id !== id))
  return (
    <div role="status" className="pt-invite-host">
      {open.map((room) => (
        <div className="pt-invite" key={room.id}>
          <span>{room.memberId ? t('You’re still in the party {party}.', { party: room.name }) : t('{name} invites you to watch together: {party}', { name: room.hostName, party: room.name })}</span>
          <Button size="sm" variant="primary" onClick={() => { gone(room.id); void navigate('/party', { state: { accept: room.id } }) }}>{room.memberId ? t('Go back in') : t('Join')}</Button>
          <Button size="sm" onClick={() => {
            if (room.memberId) keepRoom(''); else keepDeclined(me.id, [...declinedBy(me.id), room.id])
            gone(room.id)
          }}>{room.memberId ? t('Not now') : t('Decline')}</Button>
        </div>
      ))}
    </div>
  )
}
