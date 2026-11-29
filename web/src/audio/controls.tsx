// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { usableHeight } from '../ui/overlayFoot'
import { api, fmtTime, type Item } from '../api'
import { IconMute, IconPlus, IconVolume } from '../icons'
import { toast } from '../state'
import { IconAddList, IconHeart, IconHeartOn } from './icons'
import type { PlayerView } from './types'
import { t } from '../i18n'
import { scrubEnd, scrubInput, scrubShown, scrubStart, type Scrub } from './seekRule'

// Pieces the bar and the full player share.

// A button with something that opens from it. Escape and a press elsewhere close it, and
// Escape stops there: it shouldn't also close the player underneath. What opens is placed on
// the page itself, as these buttons are often inside rows that scroll and would cut it off.
export function Pop({ label, icon, children, className, on, up }: { label: string; icon: ReactNode; children: (close: () => void) => ReactNode; className?: string; on?: boolean; up?: boolean }) {
  const [open, setOpen] = useState(false)
  const box = useRef<HTMLDivElement>(null)
  const body = useRef<HTMLDivElement>(null)
  const [place, setPlace] = useState<{ left: number; top: number } | null>(null)
  useLayoutEffect(() => {
    if (!open) { setPlace(null); return }
    const b = box.current?.getBoundingClientRect(), m = body.current?.getBoundingClientRect()
    if (!b || !m) return
    const room = 8
    const left = Math.max(room, Math.min(innerWidth - m.width - room, b.right - m.width))
    const below = b.bottom + room
    const above = b.top - m.height - room
    const fitsBelow = below + m.height <= usableHeight() - room
    const top = up ? (above >= room ? above : below) : fitsBelow ? below : Math.max(room, above)
    setPlace({ left, top })
    body.current?.querySelector<HTMLElement>('[autofocus], input, button, a')?.focus({ preventScroll: true })
  }, [open, up])
  useEffect(() => {
    if (!open) return
    const out = (e: PointerEvent) => { if (!box.current?.contains(e.target as Node) && !body.current?.contains(e.target as Node)) setOpen(false) }
    const esc = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' && e.key !== 'GoBack' && e.key !== 'BrowserBack') return
      e.preventDefault()
      e.stopImmediatePropagation()
      setOpen(false)
      box.current?.querySelector<HTMLElement>(':scope > button')?.focus()
    }
    window.addEventListener('pointerdown', out)
    window.addEventListener('keydown', esc, true)
    return () => { window.removeEventListener('pointerdown', out); window.removeEventListener('keydown', esc, true) }
  }, [open])
  return (
    <div className="mp-pop" ref={box}>
      <button type="button" className={'mp-ibtn ' + (className || '') + (on ? ' on' : '')} aria-label={label} title={label} aria-haspopup="true" aria-expanded={open} onClick={() => setOpen(!open)}>{icon}</button>
      {open && createPortal(
        <div className="mp-pop-body" ref={body} role="group" aria-label={label} style={place ? { left: place.left, top: place.top } : { left: 0, top: 0, visibility: 'hidden' }}
          onBlur={(e) => { const to = e.relatedTarget as Node | null; if (to && !body.current?.contains(to) && !box.current?.contains(to)) setOpen(false) }}>
          {children(() => { setOpen(false); box.current?.querySelector<HTMLElement>(':scope > button')?.focus({ preventScroll: true }) })}
        </div>, box.current?.closest('.kar, .np') || document.body)}
    </div>
  )
}

export function Volume({ p, up }: { p: PlayerView; up?: boolean }) {
  const { volume, muted } = p.sound
  const shown = muted ? 0 : volume
  return (
    <Pop label={t('Volume')} up={up} icon={shown === 0 ? <IconMute /> : <IconVolume />}>
      {() => (
        <div className="mp-volume">
          <button type="button" className="mp-ibtn" aria-pressed={muted} aria-label={muted ? t('Turn the sound back on') : t('Mute')} onClick={() => p.setSound({ muted: !muted })}>{shown === 0 ? <IconMute /> : <IconVolume />}</button>
          <input className="range" type="range" autoFocus min={0} max={100} step={2} value={Math.round(shown * 100)} aria-label={t('Volume')} aria-valuetext={`${Math.round(shown * 100)}%`}
            style={{ '--pct': shown * 100 + '%' } as React.CSSProperties} onChange={(e) => p.setSound({ volume: Number(e.target.value) / 100, muted: false })} />
        </div>
      )}
    </Pop>
  )
}

export function Like({ p }: { p: PlayerView }) {
  if (!p.current || p.live || p.books) return null
  const id = p.current.id
  return <button type="button" className={'mp-ibtn' + (p.liked ? ' liked' : '')} aria-pressed={p.liked} aria-label={p.liked ? t('Remove from liked songs') : t('Add to liked songs')} title={p.liked ? t('Liked') : t('Like')} onClick={() => p.toggleLike(id)}>{p.liked ? <IconHeartOn /> : <IconHeart />}</button>
}

type Playlist = { id: number; name: string; kind: string; system?: string }

// Playlists are collections, which also hold rules and any other kind of media, so this is
// one list across the app and a playlist made here is on the Collections page too.
export function AddToPlaylist({ items, up, label = t('Add to a playlist') }: { items: Item[]; up?: boolean; label?: string }) {
  return (
    <Pop label={label} up={up} icon={<IconAddList />}>
      {(close) => <PlaylistPicker items={items} onDone={close} />}
    </Pop>
  )
}

export function PlaylistPicker({ items, onDone }: { items: Item[]; onDone: () => void }) {
  const [lists, setLists] = useState<Playlist[] | null>(null)
  const [making, setMaking] = useState(false)
  const [name, setName] = useState('')
  const [busy, setBusy] = useState(false)
  useEffect(() => { api.get<Playlist[]>('/collections').then((l) => setLists(l.filter((c) => c.kind === 'manual' && !c.system))).catch(() => setLists([])) }, [])
  const add = async (id: number, called: string) => {
    setBusy(true)
    try {
      await api.post(`/collections/${id}/items`, { items: items.map((i) => i.id) })
      toast(t('Added to {name}', { name: called }))
      onDone()
    } catch (e) { toast((e as Error).message) }
    setBusy(false)
  }
  const make = async () => {
    const n = name.trim()
    if (!n) return
    setBusy(true)
    try {
      const c = await api.post<Playlist>('/collections', { name: n, kind: 'manual' })
      await add(c.id, n)
    } catch (e) { toast((e as Error).message); setBusy(false) }
  }
  if (making) {
    return (
      <form className="mp-newlist" onSubmit={(e) => { e.preventDefault(); void make() }}>
        <input className="input" autoFocus aria-label={t('Name of the new playlist')} placeholder={t('Name')} maxLength={120} value={name} onChange={(e) => setName(e.target.value)} />
        <button className="btn sm primary" disabled={busy || !name.trim()}>{t('Make it')}</button>
      </form>
    )
  }
  return (
    <div className="mp-menu" role="menu">
      <button type="button" role="menuitem" autoFocus onClick={() => setMaking(true)}><IconPlus size={18} /> {t('New playlist')}</button>
      {!lists && <span className="muted mp-menu-note">{t('Loading…')}</span>}
      {lists?.map((l) => <button type="button" role="menuitem" key={l.id} disabled={busy} onClick={() => void add(l.id, l.name)}>{l.name}</button>)}
    </div>
  )
}

// The position, with a name for screen readers that says it as time. Held by a finger or a mouse, the knob and a
// time above it follow, and the place is asked for once, on release (seekRule.ts).
export function Seek({ p, slim }: { p: PlayerView; slim?: boolean }) {
  const { time, duration: dur } = p
  const [scrub, setScrub] = useState<Scrub>({ held: false, at: null })
  const ref = useRef(scrub)
  ref.current = scrub
  const seek = useRef(p.seek)
  seek.current = p.seek
  useEffect(() => {
    if (!scrub.held) return
    const end = () => { const r = scrubEnd(ref.current); setScrub(r.scrub); if (r.seek != null) seek.current(r.seek) }
    window.addEventListener('pointerup', end)
    window.addEventListener('pointercancel', end)
    return () => { window.removeEventListener('pointerup', end); window.removeEventListener('pointercancel', end) }
  }, [scrub.held])
  const shown = Math.min(scrubShown(scrub, time), dur)
  const pct = dur > 0 ? Math.min(100, (shown / dur) * 100) : 0
  return (
    <span className={'mp-seek' + (scrub.held ? ' held' : '')}>
      <input className={'range' + (slim ? ' mp-seek-slim' : '')} type="range" min={0} max={Math.max(1, dur)} step={1} value={shown} aria-label={t('Position')} aria-valuetext={t('{time} of {total}', { time: fmtTime(shown), total: fmtTime(dur) })}
        style={{ '--pct': pct + '%' } as React.CSSProperties} onPointerDown={() => setScrub(scrubStart())}
        onChange={(e) => { const r = scrubInput(ref.current, Number(e.target.value)); setScrub(r.scrub); if (r.seek != null) p.seek(r.seek) }} />
      {scrub.held && scrub.at != null && <output className="mp-seek-tip" style={{ left: pct + '%' }} aria-hidden="true">{fmtTime(scrub.at)}</output>}
    </span>
  )
}
