// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The app's player in a watch party: keeps the seat (useRoom), plays what the room plays in the main player (this
// member's own playback, so their limits apply as if they watched alone), and puts the party's panel beside it.
import { useEffect, useRef, useState, type KeyboardEvent } from 'react'
import { t } from '../../i18n'
import { IconNext, IconPrev } from '../../icons'
import { Button } from '../../ui/Button'
import { isBackKey } from '../../ui/spatial'
import { toast } from '../../ui/Toast'
import { closeSyncRoom, getItem, leaveSyncRoom, sendSyncCommand, type SyncCommand, type SyncLimits, type SyncRoom } from '../api/client.generated'
import { Failed } from '../api/http'
import MediaPlayer from '../player/MediaPlayer'
import type { PartyLink } from '../player/party'
import type { PlayerView } from '../player/PlayerHost'
import { useSession } from '../session'
import { keepInStep } from './inStep'
import { mayControl, mayPlay, roomPlace } from './party'
import Room, { type Run } from './Room'
import { keepRoom, partyChanged, partyWhy, seat } from './seat'
import { useRoom } from './useRoom'
import './together.css'

export default function PartyPlayer({ first, held, limits, offered, onOffered, view }: {
  first: SyncRoom; held: boolean; limits: SyncLimits
  offered?: { id: string; title: string }
  onOffered: () => void
  view: PlayerView
}) {
  const { http } = useSession()
  const { room, take, over, lost, serverNow } = useRoom(first, limits)
  const [problem, setProblem] = useState('')
  const [needsPress, setNeedsPress] = useState(held)
  const press = useRef(held)
  const wants = (yes: boolean) => { press.current = yes; setNeedsPress(yes) }
  const [panel, setPanel] = useState(true)
  const [ending, setEnding] = useState(false)
  const toggle = useRef<HTMLSpanElement | null>(null)
  const now = useRef(room)
  now.current = room

  // While this player is here it is the party's, so nothing offers the way back to it.
  useEffect(() => {
    seat({ room: first, held })
    partyChanged()
    return () => { seat(null); partyChanged() }
  }, []) // eslint-disable-line react-hooks/exhaustive-deps

  // A party of music is a listening party, and says so as it is left.
  const listening = useRef(false)
  const playing = room.state.itemId
  useEffect(() => {
    if (!playing) return
    let on = true
    getItem(http, playing).then((i) => { if (on) listening.current = i.kind === 'track' || i.kind === 'album' }, () => {})
    return () => { on = false }
  }, [http, playing])

  const out = (said: string) => {
    keepRoom(''); seat(null)
    toast(said || (listening.current ? t('You’ve left the listening party.') : t('You’ve left the watch party.')))
    // From the party's own page to the lobby, letting go of the player; from the corner it is only taken away.
    if (view.docked) view.close(); else view.handOver('/party')
  }
  useEffect(() => { if (over) out(over) }, [over]) // eslint-disable-line react-hooks/exhaustive-deps

  const run: Run = async (what) => {
    setProblem('')
    try { await what(); return true } catch (e) { setProblem(partyWhy(e)); return false }
  }
  const command = async (c: Omit<SyncCommand, 'member'>, quiet = false) => {
    try { take(await sendSyncCommand(http, room.id, { member: room.you, ...c })); if (!quiet) setProblem('') } catch (e) {
      if (quiet) return
      // Someone else came first: the room as it is now arrives on the stream.
      const text = e instanceof Failed && e.code === 'stale' ? t('Someone else changed it first. Try again.') : partyWhy(e)
      setProblem(text)
      if (!panel) toast(text, { tone: 'warn' })
    }
  }
  // Play, pause, seek, speed and the queue: only for who may.
  const steer = (c: Omit<SyncCommand, 'member'>) => {
    if (!mayControl(now.current)) { toast(t('Only the host controls this watch party.'), { tone: 'warn' }); return }
    void command(c)
  }
  const send = (c: Omit<SyncCommand, 'member'>) => void command(c)
  const step = (type: 'next' | 'previous') => { if (now.current.canControl) void command({ type, ifSeq: now.current.state.seq }) }

  const leave = () => void run(async () => { await leaveSyncRoom(http, room.id, { member: room.you }); out('') })
  const end = () => void run(async () => { await closeSyncRoom(http, room.id, { member: room.you }); out(t('This watch party has ended.')) })

  const shutPanel = () => { setPanel(false); requestAnimationFrame(() => toggle.current?.querySelector('button')?.focus()) }
  const keys = (e: KeyboardEvent) => {
    if (e.defaultPrevented || !(e.key === 'Escape' || isBackKey(e))) return
    e.preventDefault(); e.stopPropagation()
    shutPanel()
  }

  const me = room.members.find((m) => m.you)
  const holding = room.members.filter((m) => !m.you && (m.state === 'loading' || m.state === 'buffering')).map((m) => m.name)
  const waiting = lost ? t('Connection lost. Joining again…')
    : !room.state.waiting ? (me?.state === 'lagging' ? t('The party isn’t waiting for you. You will catch up.') : '')
      : holding.length ? t('Waiting for {names}', { names: holding.join(', ') }) : t('Waiting for everyone to be ready')

  const host = room.hostId === room.you
  const panelBody = panel && !view.docked ? (
    <aside id="pt-panel" className="pt-panel" aria-label={t('Party panel')} onKeyDown={keys}>
      <div className="pt-row">
        <Button size="sm" onClick={shutPanel}>{t('Close')}</Button>
        <Button size="sm" onClick={leave}>{t('Leave')}</Button>
        {host && !ending && <Button size="sm" variant="danger" onClick={() => setEnding(true)}>{t('End party for everyone')}</Button>}
      </div>
      {host && ending && (
        <div className="pt-row" role="group" aria-label={t('End the party for everyone?')}>
          <span>{t('End the party for everyone?')}</span>
          <Button size="sm" variant="danger" onClick={end}>{t('End party')}</Button>
          <Button size="sm" onClick={() => setEnding(false)}>{t('Cancel')}</Button>
        </div>
      )}
      <Room room={room} limits={limits} offered={offered} onOffered={onOffered} send={send} run={run} take={take} problem={problem} setProblem={setProblem} />
    </aside>
  ) : null
  const buttons = (
    <>
      {room.queue.length > 1 && room.canControl && <>
        <button type="button" className="ap-pill" aria-label={t('Previous')} disabled={room.state.index === 0} onClick={() => step('previous')}><IconPrev /></button>
        <button type="button" className="ap-pill" aria-label={t('Next')} disabled={room.state.index + 1 >= room.queue.length} onClick={() => step('next')}><IconNext /></button>
      </>}
      <span ref={toggle}><button type="button" className="ap-pill" aria-expanded={panel} aria-controls="pt-panel" onClick={() => setPanel(!panel)}>{t('Party panel')}</button></span>
    </>
  )

  const item = mayPlay(room) ? room.state.itemId! : ''
  if (!item) {
    // Nothing this member may play: said, with the party still beside it.
    const text = room.timeUp ? t('Your screen time is over for now. The party goes on without you.') : room.blocked ? t('This profile may not watch what is playing now.') : t('Nothing is playing.')
    return view.docked ? (
      <div className="ap ap-docked"><div className="ap-bar">
        <span className="ap-bar-title">{text}</span>
        <button type="button" className="ap-pill" onClick={view.expand}>{t('Back to the player')}</button>
      </div></div>
    ) : (
      <div className="ap ap-full" role="dialog" aria-modal="true" aria-label={room.name} data-panel={panel ? '' : undefined}>
        <p className="ap-sound-title" role="status">{text}</p>
        <div className="ap-controls"><div className="ap-top">
          <button type="button" className="ap-pill" onClick={view.dock}>{t('Back')}</button>
          <h1 className="ap-title">{room.name}</h1>
          {buttons}
        </div></div>
        {panelBody}
      </div>
    )
  }

  const link: PartyLink = {
    at: () => roomPlace(now.current.state, serverNow()).at,
    paused: room.state.paused,
    rate: room.state.rate || 1,
    canControl: mayControl(room),
    needsPress,
    join: () => wants(false),
    send: steer,
    follow: (video, playback, clock) => keepInStep(video, playback, {
      http, limits, serverNow, room: () => now.current,
      needsPress: () => press.current, refused: () => wants(true),
      next: (seq) => void command({ type: 'next', ifSeq: seq }, true),
    }, clock),
    waiting,
    buttons,
    aside: panelBody,
  }
  return <MediaPlayer key={item} http={http} source={{ item, atMs: Math.round(link.at() * 1000) }} view={view} party={link} />
}
