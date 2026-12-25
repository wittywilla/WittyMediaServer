// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// /party and /party/:code: start a watch party, join one by code or link, and be in it. ?item= brings a title along
// (?at= seconds to start at). ?room= is an invitation's link: the seat is taken, held. Nothing sounds without a press.
import { useEffect, useRef, useState, type FormEvent } from 'react'
import { useLocation, useNavigate, useParams } from 'react-router-dom'
import { t, tn } from '../../i18n'
import { Button, LinkButton } from '../../ui/Button'
import { Field, Input, Switch } from '../../ui/Field'
import { createSyncRoom, getItem, getQueue, getSyncplay, joinSyncRoom, type Item, type SyncJoin, type SyncplayInfo, type SyncRoom } from '../api/client.generated'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { usePlayerHost } from '../player/PlayerHost'
import { partySpec } from './spec'
import { useMe, useSession } from '../session'
import { LoadFailed, PageHead, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import { declinedBy, keepDeclined } from './declined'
import { allowed, inviteIn, keptInStep, queueWindow, tidyCode } from './party'
import { keepRoom, keptCode, keptRoom, partyChanged, partyWhy, seat, seated, windowName } from './seat'
import '../shared/settings/settings.css'
import './together.css'

export function PartyPage() {
  const { http } = useSession()
  const me = useMe()
  const { code = '' } = useParams()
  const location = useLocation()
  const navigate = useNavigate()
  const player = usePlayerHost()
  const query = new URLSearchParams(location.search)
  const itemId = query.get('item') ?? ''
  const at = Number(query.get('at'))
  const { value: info, failed, reload } = useReload(() => getSyncplay(http))
  useChanges(['server', 'me'], reload)

  const [busy, setBusy] = useState(false)
  const [problem, setProblem] = useState('')
  const can = allowed(info)

  // A title brought along. One this profile can't read is not offered.
  const [item, setItem] = useState<Item | null>(null)
  const [itemFailed, setItemFailed] = useState('')
  useEffect(() => {
    setItem(null); setItemFailed('')
    if (!itemId) return
    let on = true
    getItem(http, itemId).then((i) => { if (on) setItem(i) }, (e) => { if (on) setItemFailed(why(e)) })
    return () => { on = false }
  }, [http, itemId])

  const enter = async (get: () => Promise<SyncRoom>, search = location.search, quiet = false) => {
    if (busy) return
    setBusy(true); setProblem('')
    // What plays here stops: the party is what plays now.
    player.close()
    try {
      const r = await get()
      keepRoom(r.id, r.code)
      seat({ room: r, held: quiet })
      void navigate('/party/' + encodeURIComponent(r.code) + search, { replace: true })
    } catch (e) { setProblem(partyWhy(e)) } finally { setBusy(false) }
  }
  const join = (how: SyncJoin, quiet = false, search = location.search) => void enter(() => joinSyncRoom(http, { ...how, window: windowName() }), search, quiet)

  // Loaded again while in a party: the seat is taken back by itself, held, so that nothing sounds without a press.
  const resumed = useRef(false)
  const mine = code && code === keptCode() ? info?.rooms.find((r) => r.id === keptRoom() && r.memberId) : undefined
  useEffect(() => {
    if (!mine || resumed.current || seated() || !can.join) return
    resumed.current = true
    join({ roomId: mine.id }, true)
  })
  // Leaving the page leaves the seat kept: the way back is offered at once.
  useEffect(() => () => partyChanged(), [])

  // An invitation accepted elsewhere in the app joins on arrival.
  const accept = (location.state as { accept?: string } | null)?.accept
  const accepted = useRef('')
  useEffect(() => {
    if (!accept || accepted.current === accept || !can.join) return
    accepted.current = accept
    join({ roomId: accept })
  })

  // An invitation's link, opened from outside the app (a system notification with no window open).
  const invited = query.get('room') ?? ''
  const followed = useRef('')
  useEffect(() => {
    if (!invited || followed.current === invited || !info || !can.join) return
    followed.current = invited
    const at = seated()?.room
    if (at?.id === invited) void navigate('/party/' + encodeURIComponent(at.code), { replace: true })
    else join({ roomId: invited }, true, '')
  })

  // In a party, the app's one player is what shows it: handed over here, full on this address and in the corner elsewhere.
  const here = can.on ? seated() : null
  const inRoom = here && code && here.room.code === code ? here : null
  const offered = item && keptInStep(item.kind) ? { id: item.id, title: item.title } : undefined
  useEffect(() => {
    if (inRoom && info) player.register(partySpec(inRoom, info.limits, offered, () => void navigate(location.pathname, { replace: true })))
  })
  // Come for a title while already in a party: it is offered there.
  useEffect(() => {
    if (!code && itemId && here) void navigate('/party/' + encodeURIComponent(here.room.code) + location.search, { replace: true })
  }, [code, itemId, here?.room.id]) // eslint-disable-line react-hooks/exhaustive-deps

  if (inRoom) return null
  return (
    <div className="pt">
      <PageHead title={t('Watch party')} desc={t('Watch or listen together, each on their own screen, kept in step.')} />
      {problem && <p className="error" role="alert">{problem}</p>}
      {!info ? (failed ? <LoadFailed what={t('Watch parties')} why={why(failed)} retry={() => void reload()} /> : <Spinner />)
        : !can.on ? <p>{t('Watch parties are turned off on this server.')}</p>
          : (
            <Lobby info={info} me={me.id} code={code} invite={inviteIn(location.hash)} busy={busy} join={join} changed={() => void reload()}
              item={item} itemFailed={itemFailed}
              start={(o) => void enter(async () => {
                let items: string[], index = 0
                if (o.fromQueue) {
                  const q = await getQueue(http)
                  const now = Math.max(0, q.items.findIndex((x) => x.entryId === q.current))
                  ;({ queue: items, index } = queueWindow(q.items.map((x) => x.itemId), now, info.limits.queue))
                } else items = [itemId]
                return createSyncRoom(http, {
                  items, index, policy: o.everyone ? 'everyone' : 'host', waitForAll: o.wait, window: windowName(),
                  ...(!o.fromQueue && at > 0 ? { positionSec: at } : {}),
                })
                // Started with the title brought along, there is nothing left to offer.
              }, o.fromQueue ? location.search : '')} />
          )}
    </div>
  )
}

function Lobby({ info, me, code, invite, busy, join, start, changed, item, itemFailed }: {
  info: SyncplayInfo; me: string; code: string; invite: string; busy: boolean
  join: (how: SyncJoin) => void
  start: (o: { fromQueue: boolean; everyone: boolean; wait: boolean }) => void
  changed: () => void
  item: Item | null
  itemFailed: string
}) {
  const { http } = useSession()
  const can = allowed(info)
  const length = info.limits.codeLength || 6
  const [typed, setTyped] = useState(() => tidyCode(code, length))
  const [everyone, setEveryone] = useState(false)
  const [wait, setWait] = useState(true)
  const [queued, setQueued] = useState(0)
  useEffect(() => { if (can.start) getQueue(http).then((q) => setQueued(q.items.length), () => {}) }, [http, can.start])
  const no = declinedBy(me)
  const rooms = info.rooms.filter((r) => r.memberId || (r.invited && !no.includes(r.id)))
  const kept = keptRoom()
  const whole = typed.length === length
  const byCode = (e: FormEvent) => { e.preventDefault(); if (whole) join({ code: typed }) }
  const unfit = !!item && !keptInStep(item.kind)
  const sound = item?.kind === 'track' || item?.kind === 'album'
  const starts = can.start && ((item && !unfit) || queued > 0 || !!itemFailed)
  return (
    <div className="pt-cols">
      {code && can.join && (
        <Section title={t('Join watch party {code}', { code })}>
          <div className="pt-row"><Button variant="primary" size="big" busy={busy} onClick={() => join(invite ? { invite } : { code })}>{t('Join')}</Button></div>
        </Section>
      )}
      {!can.start && !can.join && <p>{t('This profile can’t join watch parties.')}</p>}
      {rooms.length > 0 && can.join && (
        <Section title={t('Your parties and invitations')}>
          <ul className="pt-list">
            {rooms.map((r) => (
              <li key={r.id}>
                <span className="pt-what"><strong>{r.name}</strong><span>{t('Hosted by {name}', { name: r.hostName })} · {tn('{count} person', '{count} people', r.members)}</span></span>
                <span className="pt-row">
                  <Button size="sm" variant={r.id === kept ? 'primary' : undefined} busy={busy} onClick={() => join({ roomId: r.id })}>{r.memberId ? t('Go back in') : t('Join')}</Button>
                  {!r.memberId && <Button size="sm" onClick={() => { keepDeclined(me, [...no, r.id]); changed(); partyChanged() }}>{t('Decline')}</Button>}
                </span>
              </li>
            ))}
          </ul>
        </Section>
      )}
      {unfit && <p role="status">{t('A watch party can’t play this kind of title.')}</p>}
      {starts && (
        <Section title={item && !unfit ? (sound ? t('Start a listening party') : t('Start a watch party')) : t('Start a party')} desc={unfit ? undefined : item?.title}>
          {itemFailed && <p className="error" role="alert">{itemFailed}</p>}
          <label className="pt-switch"><span>{t('Everyone can play, pause and seek')}</span><Switch label={t('Everyone can play, pause and seek')} checked={everyone} onChange={setEveryone} /></label>
          <label className="pt-switch"><span>{t('Wait for everyone when someone’s video stalls')}</span><Switch label={t('Wait for everyone when someone’s video stalls')} checked={wait} onChange={setWait} /></label>
          <div className="pt-row">
            {item && !unfit && <Button variant="primary" busy={busy} onClick={() => start({ fromQueue: false, everyone, wait })}>{t('Start')}</Button>}
            {queued > 0 && <Button busy={busy} onClick={() => start({ fromQueue: true, everyone, wait })}>{tn('Start with your queue ({count} title)', 'Start with your queue ({count} titles)', queued)}</Button>}
          </div>
        </Section>
      )}
      {can.join && (
        <Section title={t('Join with a code')} desc={t('Type the code the person who started the party sees on their screen.')}>
          <form className="pt-row" onSubmit={byCode}>
            <Field label={t('Party code')}><Input value={typed} dir="ltr" autoComplete="off" autoCapitalize="characters" spellCheck={false} maxLength={length + 4} onChange={(e) => setTyped(tidyCode(e.target.value, length))} /></Field>
            <Button type="submit" busy={busy} disabled={!whole}>{t('Join')}</Button>
          </form>
        </Section>
      )}
      {/* Nothing to start with yet: how one is started, rather than an empty half of the page. */}
      {can.start && !starts && !item && (
        <Section title={t('Start a party')} desc={t('A party starts from what you want to watch or hear.')}>
          <ol className="app-steps">
            <li>{t('Open a movie, a show or an album.')}</li>
            <li>{t('Open its menu and choose Watch party.')}</li>
            <li>{t('Give the others the code you see, or send them an invitation.')}</li>
          </ol>
          <div className="pt-row"><LinkButton to="/libraries">{t('Choose something')}</LinkButton></div>
        </Section>
      )}
    </div>
  )
}
