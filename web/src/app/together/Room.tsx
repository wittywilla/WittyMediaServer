// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Inside a watch party: what plays, who is here, how to ask others in, the queue, and the host's controls.
import { useEffect, useRef, useState, type KeyboardEvent } from 'react'
import { t, tn } from '../../i18n'
import { IconCopy, IconDown, IconTrash, IconUp } from '../../icons'
import { Button, IconButton } from '../../ui/Button'
import { Field, Input, Switch } from '../../ui/Field'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import {
  changeSyncRoom, closeSyncRoom, handOverSyncRoom, inviteToSyncRoom, kickSyncMember, leaveSyncRoom, listProfiles, sendSyncCommand,
  type Profile, type SyncLimits, type SyncMember, type SyncRoom,
} from '../api/client.generated'
import { Failed } from '../api/http'
import { copyText } from '../screens/files'
import { useMe, useSession } from '../session'
import { Section } from '../ui/parts'
import { added, moved, removed, whole, type Edit } from './party'
import { partyWhy } from './seat'
import { Stage, type Send } from './Stage'
import { useRoom } from './useRoom'
import { useTitles } from './useTitles'

const stateWords = (m: SyncMember) => {
  switch (m.state) {
    case 'ready': return t('Ready')
    case 'loading': return t('Loading')
    case 'buffering': return t('Catching up')
    case 'lagging': return t('Behind')
    case 'away': return t('Away')
    case 'blocked': return t('Can’t watch this')
    case 'time-up': return t('Screen time over')
    default: return ''
  }
}

async function copy(text: string, show: (text: string) => void) {
  if (await copyText(text)) toast(t('Copied')); else show(text)
}

export default function Room({ first, limits, offered, onOffered, onOut, held }: {
  first: SyncRoom; limits: SyncLimits
  /** A title brought along, to play or queue here. */
  offered?: { id: string; title: string }
  onOffered: () => void
  /** Out of the room: left, ended, or taken out (why). */
  onOut: (why: string) => void
  /** Joined by itself: its player waits for a press. */
  held?: boolean
}) {
  const { http } = useSession()
  const { room, take, over, lost, serverNow } = useRoom(first, limits)
  const [problem, setProblem] = useState('')
  const titles = useTitles(room.queue)
  const me = room.members.find((m) => m.you)
  const host = room.hostId === room.you
  // The party beside its player, part of it when it fills the screen. Escape, or a remote's Back, shuts the panel only.
  const [panel, setPanel] = useState(true)
  const view = useRef<HTMLDivElement | null>(null)
  const toggle = useRef<HTMLSpanElement | null>(null)
  const shut = (e: KeyboardEvent) => {
    if (e.defaultPrevented || !['Escape', 'GoBack', 'BrowserBack'].includes(e.key)) return
    e.preventDefault(); e.stopPropagation()
    setPanel(false)
    toggle.current?.querySelector('button')?.focus()
  }
  useEffect(() => { if (over) onOut(over) }, [over]) // eslint-disable-line react-hooks/exhaustive-deps

  const run = async (what: () => Promise<unknown>) => {
    setProblem('')
    try { await what(); return true } catch (e) { setProblem(partyWhy(e)); return false }
  }
  const send: Send = async (command, quiet) => {
    try { take(await sendSyncCommand(http, room.id, { member: room.you, ...command })); if (!quiet) setProblem('') } catch (e) {
      // Someone else came first: the room as it is now arrives on the stream.
      if (!(e instanceof Failed && e.code === 'stale')) { if (!quiet) setProblem(partyWhy(e)) }
      else if (!quiet) setProblem(t('Someone else changed it first. Try again.'))
    }
  }
  const edit = (e: Edit | null) => { if (e) void send({ type: 'queue', queue: e.queue, index: e.index, ifSeq: room.state.seq }) }
  const leave = () => void run(async () => { await leaveSyncRoom(http, room.id, { member: room.you }); onOut('') })
  const end = async () => {
    // A question can't show over something that fills the screen.
    if (document.fullscreenElement) await document.exitFullscreen().catch(() => {})
    if (!await ask({ title: t('End the party for everyone?'), body: t('Everyone in it stops watching together.'), confirm: t('End party'), danger: true })) return
    void run(async () => { await closeSyncRoom(http, room.id, { member: room.you }); onOut('') })
  }
  const editable = room.canControl && whole(room.queue)
  const addTitle = (at: 'now' | 'next' | 'end') => {
    const e = added(room.queue, room.state.index, offered!.id, at, limits.queue)
    if (!e) { setProblem(t('The party’s queue is full.')); return }
    edit(e); onOffered()
  }

  return (
    <>
      <div className="pt-head">
        <h2>{room.name}</h2>
        <span ref={toggle}><Button size="sm" aria-expanded={panel} aria-controls="pt-panel" onClick={() => setPanel(!panel)}>{t('Party panel')}</Button></span>
        <Button size="sm" onClick={leave}>{t('Leave')}</Button>
        {host && <Button size="sm" variant="danger" onClick={() => void end()}>{t('End party for everyone')}</Button>}
      </div>
      {lost && <p role="status">{t('Connection lost. Joining again…')}</p>}
      {problem && <p className="error" role="alert">{problem}</p>}
      <div ref={view} className="pt-room" data-panel={panel ? '' : undefined}>
      <Stage room={room} limits={limits} serverNow={serverNow} send={send} held={held} full={view}
        lagging={me?.state === 'lagging'} />
      {panel && <aside id="pt-panel" className="pt-panel" aria-label={t('Party panel')} onKeyDown={shut}>

      {offered && room.canControl && whole(room.queue) && (
        <Section title={offered.title}>
          <div className="pt-row">
            <Button variant="primary" onClick={() => addTitle('now')}>{t('Play in the party now')}</Button>
            <Button onClick={() => addTitle('next')}>{t('Play next')}</Button>
            <Button onClick={() => addTitle('end')}>{t('Add to the end')}</Button>
            <Button variant="ghost" onClick={onOffered}>{t('Not now')}</Button>
          </div>
        </Section>
      )}

      <Section title={t('Who is here')} desc={tn('{count} person', '{count} people', room.members.length)}>
        <ul className="pt-list">
          {room.members.map((m) => (
            <li key={m.id}>
              <span className="pt-what"><strong>{m.you ? t('{name} (you)', { name: m.name }) : m.name}</strong><span>{[m.host ? t('Host') : '', stateWords(m)].filter(Boolean).join(' · ')}</span></span>
              {host && !m.you && <span className="pt-row">
                <Button size="sm" aria-label={t('Make {name} the host', { name: m.name })} onClick={() => void run(() => handOverSyncRoom(http, room.id, { member: room.you, to: m.id }))}>{t('Make host')}</Button>
                <Button size="sm" aria-label={t('Remove {name} from the party', { name: m.name })} onClick={() => void run(() => kickSyncMember(http, room.id, { member: room.you, whom: m.id }))}>{t('Remove')}</Button>
              </span>}
            </li>
          ))}
        </ul>
      </Section>

      <Invite room={room} host={host} />

      <Section title={t('Party queue')} desc={tn('{count} title', '{count} titles', room.queue.length)}>
        <ol className="pt-list">
          {room.queue.map((id, i) => {
            const name = id ? titles[id] ?? t('Loading…') : t('Something you can’t see')
            const current = i === room.state.index
            return (
              <li key={i + ':' + id}>
                <button type="button" className="pt-entry" aria-current={current ? 'true' : undefined} disabled={!room.canControl || current || !id} onClick={() => void send({ type: 'select', index: i, ifSeq: room.state.seq })}>{name}</button>
                {editable && <span className="pt-row">
                  <IconButton label={t('Move {title} up', { title: name })} disabled={i === 0} onClick={() => edit(moved(room.queue, room.state.index, i, -1))}><IconUp /></IconButton>
                  <IconButton label={t('Move {title} down', { title: name })} disabled={i === room.queue.length - 1} onClick={() => edit(moved(room.queue, room.state.index, i, 1))}><IconDown /></IconButton>
                  <IconButton label={t('Take {title} out', { title: name })} disabled={current} onClick={() => edit(removed(room.queue, room.state.index, i))}><IconTrash /></IconButton>
                </span>}
              </li>
            )
          })}
        </ol>
      </Section>

      {host && <HostSettings room={room} change={(c) => void run(async () => take(await changeSyncRoom(http, room.id, { member: room.you, ...c })))} />}
      </aside>}
      </div>
    </>
  )
}

function Invite({ room, host }: { room: SyncRoom; host: boolean }) {
  const { http } = useSession()
  const me = useMe()
  const [profiles, setProfiles] = useState<Profile[]>([])
  const [picked, setPicked] = useState<string[]>([])
  const [byHand, setByHand] = useState('')
  const [said, setSaid] = useState('')
  const [problem, setProblem] = useState('')
  const [busy, setBusy] = useState(false)
  // The server names profiles only where it shows them on the sign-in page; elsewhere the code and links invite.
  useEffect(() => { if (host) listProfiles(http).then((p) => setProfiles(p.shown ? p.profiles : []), () => {}) }, [http, host])
  const here = new Set([me.id, ...room.members.map((m) => m.userId)])
  const others = profiles.filter((p) => !here.has(p.id))
  const link = `${window.location.origin}/party/${encodeURIComponent(room.code)}`
  const make = async (accounts: string[]) => {
    setBusy(true); setProblem(''); setSaid('')
    try {
      const made = await inviteToSyncRoom(http, room.id, { member: room.you, ...(accounts.length ? { accounts } : {}) })
      if (accounts.length) { setPicked([]); setSaid(t('Invitations sent.')) }
      else await copy(`${link}#invite=${encodeURIComponent(made.secret)}`, setByHand)
    } catch (e) { setProblem(partyWhy(e)) } finally { setBusy(false) }
  }
  return (
    <Section title={t('Ask others in')}>
      <p className="pt-code"><span>{t('Party code')}</span> <strong dir="ltr">{room.code}</strong></p>
      <div className="pt-row">
        <Button icon={<IconCopy />} onClick={() => void copy(room.code, setByHand)}>{t('Copy code')}</Button>
        <Button icon={<IconCopy />} onClick={() => void copy(link, setByHand)}>{t('Copy link')}</Button>
        {host && <Button icon={<IconCopy />} busy={busy} onClick={() => void make([])}>{t('Copy a one-time link')}</Button>}
      </div>
      {byHand && <Field label={t('Copy this')}><Input readOnly value={byHand} onFocus={(e) => e.target.select()} /></Field>}
      {host && others.length > 0 && (
        <fieldset className="pt-people">
          <legend>{t('Invite people on this server')}</legend>
          {others.map((p) => (
            <label key={p.id}><input type="checkbox" checked={picked.includes(p.id)} onChange={(e) => setPicked(e.target.checked ? [...picked, p.id] : picked.filter((x) => x !== p.id))} /> {p.displayName || p.name}</label>
          ))}
          <Button size="sm" disabled={!picked.length} busy={busy} onClick={() => void make(picked)}>{t('Send invitations')}</Button>
        </fieldset>
      )}
      <p role="status">{said}</p>
      {problem && <p className="error" role="alert">{problem}</p>}
    </Section>
  )
}

function HostSettings({ room, change }: { room: SyncRoom; change: (c: { name?: string; policy?: 'host' | 'everyone'; waitForAll?: boolean }) => void }) {
  const [name, setName] = useState(room.name)
  useEffect(() => setName(room.name), [room.name])
  return (
    <Section title={t('Host settings')}>
      <label className="pt-switch"><span>{t('Everyone can play, pause and seek')}</span><Switch label={t('Everyone can play, pause and seek')} checked={room.policy === 'everyone'} onChange={(v) => change({ policy: v ? 'everyone' : 'host' })} /></label>
      <label className="pt-switch"><span>{t('Wait for everyone when someone’s video stalls')}</span><Switch label={t('Wait for everyone when someone’s video stalls')} checked={room.waitForAll} onChange={(v) => change({ waitForAll: v })} /></label>
      <form className="pt-row" onSubmit={(e) => { e.preventDefault(); if (name.trim()) change({ name: name.trim() }) }}>
        <Field label={t('Party name')}><Input value={name} maxLength={60} onChange={(e) => setName(e.target.value)} /></Field>
        <Button type="submit" disabled={!name.trim() || name.trim() === room.name}>{t('Rename')}</Button>
      </form>
    </Section>
  )
}
