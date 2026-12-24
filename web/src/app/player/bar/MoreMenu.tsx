// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The bar's small menus: one box over the button that opened it, with focus on the choice in use, the arrows to move,
// Esc or Back to close (focus goes back to its button), and a press outside that closes it and does nothing else.
// SpeedMenu and MoreMenu are the two the bar opens by itself; the quality menu (QualityMenu.tsx) is built on the same box.
import { useEffect, useRef, type KeyboardEvent as ReactKey, type ReactNode } from 'react'
import { t } from '../../../i18n'
import { IconCheck } from '../../../icons'
import { isBackKey } from '../../../ui/spatial'

export function Menu({ label, className = '', heading = true, role = 'menu', onClose, children }: {
  label: string; className?: string; heading?: boolean; role?: 'menu' | 'dialog'
  /** refocus: closed by a key, so the focus goes back to the button. */
  onClose: (refocus: boolean) => void; children: ReactNode
}) {
  const box = useRef<HTMLDivElement | null>(null)
  const items = () => Array.from(box.current?.querySelectorAll<HTMLElement>('[role^="menuitem"]:not([disabled])') ?? []).filter((b) => b.getClientRects().length > 0)
  const close = useRef(onClose)
  close.current = onClose
  useEffect(() => {
    const all = items()
    ;(all.find((b) => b.getAttribute('aria-checked') === 'true') ?? all[0])?.focus({ preventScroll: true })
    // A press outside the menu and the bar closes the menu and is swallowed, so it doesn't also pause or play.
    const onDown = (e: PointerEvent) => {
      const el = e.target as Element | null
      if (!el || box.current?.contains(el) || el.closest('.pb-ctl')) return
      const swallow = (c: Event) => { c.stopPropagation(); c.preventDefault() }
      window.addEventListener('pointerup', swallow, { capture: true, once: true })
      window.addEventListener('click', swallow, { capture: true, once: true })
      window.setTimeout(() => { window.removeEventListener('click', swallow, { capture: true }); window.removeEventListener('pointerup', swallow, { capture: true }) }, 600)
      close.current(false)
    }
    window.addEventListener('pointerdown', onDown, true)
    return () => window.removeEventListener('pointerdown', onDown, true)
  }, [])
  const keys = (e: ReactKey) => {
    if (e.key === 'Escape' || isBackKey(e)) { e.preventDefault(); e.stopPropagation(); onClose(true); return }
    const tag = (e.target as HTMLElement).tagName
    if (tag === 'SELECT' || tag === 'INPUT') { e.stopPropagation(); return }
    const all = items()
    const i = all.indexOf(document.activeElement as HTMLElement)
    const to = e.key === 'ArrowDown' ? (i + 1) % all.length : e.key === 'ArrowUp' ? (i - 1 + all.length) % all.length : e.key === 'Home' ? 0 : e.key === 'End' ? all.length - 1 : -1
    if (to >= 0 && all.length) { e.preventDefault(); all[to]?.focus() }
    else if (e.key === 'Tab') { onClose(false); return }
    // Nothing typed in a menu steers the film.
    e.stopPropagation()
  }
  return (
    <div className={'pb-pop ' + className} ref={box} role={role} aria-label={label} onKeyDown={keys} onClick={(e) => e.stopPropagation()}>
      {heading && <h2 className="pb-pop-h" aria-hidden="true">{label}</h2>}
      {children}
    </div>
  )
}

/** One choice of several: the one in use is ticked and bold, not marked by colour alone. */
export function MenuChoice({ on, onPick, note, children }: { on: boolean; onPick: () => void; note?: string; children: ReactNode }) {
  return (
    <button type="button" role="menuitemradio" aria-checked={on} className={'pb-item' + (on ? ' pb-active' : '')} onClick={onPick}>
      <span className="pb-item-label">{children}</span>
      {note && <span className="pb-item-note">{note}</span>}
      <span className="pb-item-tick" aria-hidden="true">{on ? <IconCheck /> : null}</span>
    </button>
  )
}

export function SpeedMenu({ speeds, now, onPick, onClose }: { speeds: number[]; now: number; onPick: (x: number) => void; onClose: (refocus: boolean) => void }) {
  return (
    <Menu label={t('Playback speed')} className="pb-pop-speed" onClose={onClose}>
      {speeds.map((s) => <MenuChoice key={s} on={s === now} onPick={() => onPick(s)} note={s > 4 ? t('may be muted') : undefined}>{s === 1 ? t('Normal') : `${s}×`}</MenuChoice>)}
    </Menu>
  )
}

/** `fit`: a button of the bar's, listed here only while the bar has no room for it (PlayerBar.tsx). */
export type MoreRow = { key: string; icon?: ReactNode; label: string; value?: string; disabled?: boolean; fit?: string; run: () => void }
export type MoreSwitch = { key: string; label: string; on: boolean; set: (on: boolean) => void }
export type MorePick = { key: string; label: string; value: string; options: [string, string][]; set: (v: string) => void }

/**
 * "…": viewing settings, how this is playing, picture in picture and the keys; then this player's own extras: bookmarks,
 * how videos travel to this device, 3D, the chapter-marks switch, and what modules add for this title.
 */
export function MoreMenu({ rows, switches = [], picks = [], modules = [], onClose }: {
  rows: MoreRow[]; switches?: MoreSwitch[]; picks?: MorePick[]; modules?: MoreRow[]; onClose: (refocus: boolean) => void
}) {
  const row = (r: MoreRow) => (
    <button key={r.key} type="button" role="menuitem" className={r.fit ? `pb-item pb-fit pb-fit-${r.fit}` : 'pb-item'} disabled={r.disabled} onClick={r.run}>
      {r.icon !== undefined && <span className="pb-item-icon" aria-hidden="true">{r.icon}</span>}
      <span className="pb-item-label"><bdi>{r.label}</bdi></span>
      {r.value && <span className="pb-item-note">{r.value}</span>}
    </button>
  )
  return (
    <Menu label={t('More')} className="pb-pop-more" heading={false} onClose={onClose}>
      {rows.map(row)}
      {(switches.length > 0 || picks.length > 0) && <hr className="pb-rule" />}
      {switches.map((s) => (
        <button key={s.key} type="button" role="menuitemcheckbox" aria-checked={s.on} className="pb-item" onClick={() => s.set(!s.on)}>
          <span className="pb-item-label">{s.label}</span>
          <span className="pb-item-tick" aria-hidden="true">{s.on ? <IconCheck /> : null}</span>
        </button>
      ))}
      {picks.map((k) => (
        <label key={k.key} className="pb-item pb-pick"><span className="pb-item-label">{k.label}</span>
          <select className="input" value={k.value} onChange={(e) => k.set(e.target.value)}>{k.options.map(([v, name]) => <option key={v} value={v}>{name}</option>)}</select>
        </label>
      ))}
      {modules.length > 0 && <hr className="pb-rule" />}
      {modules.map(row)}
    </Menu>
  )
}
