// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Invitations to watch parties, wherever in the app the person is: asked for now and then while the page shows. Opening
// one goes to the party page, which joins: the press was made here.
import { useEffect, useState } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { getSyncplay, type SyncListing } from '../api/client.generated'
import { useMe, useSession } from '../session'
import { declinedBy, keepDeclined } from './declined'
import { allowed } from './party'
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
      let next = OFF_MS
      if (!document.hidden) {
        try {
          const info = await getSyncplay(http)
          if (!on) return
          fails = 0
          const said = declinedBy(me.id)
          const still = said.filter((id) => info.rooms.some((r) => r.id === id))
          if (info.enabled && still.length !== said.length) keepDeclined(me.id, still)
          setRooms(allowed(info).join ? info.rooms.filter((r) => r.invited && !r.memberId && !still.includes(r.id)) : [])
          next = info.enabled ? ON_MS : OFF_MS
        } catch { next = Math.min(OFF_MS, ON_MS * 2 ** ++fails); setRooms([]) }
      }
      if (on) timer = setTimeout(() => void look(), next)
    }
    const shown = () => { if (!document.hidden) void look() }
    void look()
    document.addEventListener('visibilitychange', shown)
    return () => { on = false; clearTimeout(timer); document.removeEventListener('visibilitychange', shown) }
  }, [http, me.id])

  // The party page lists them itself, and a full-screen player is not talked over.
  const room = /^\/(party|play)(\/|$)/.test(here) ? undefined : rooms[0]
  const gone = (id: string) => setRooms((was) => was.filter((r) => r.id !== id))
  return (
    <div role="status" className="pt-invite-host">
      {room && (
        <div className="pt-invite">
          <span>{t('{name} invites you to watch together: {party}', { name: room.hostName, party: room.name })}</span>
          <Button size="sm" variant="primary" onClick={() => { gone(room.id); void navigate('/party', { state: { accept: room.id } }) }}>{t('Join')}</Button>
          <Button size="sm" onClick={() => { keepDeclined(me.id, [...declinedBy(me.id), room.id]); gone(room.id) }}>{t('Decline')}</Button>
        </div>
      )}
    </div>
  )
}
