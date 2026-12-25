// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the full-window readers share: the bar with Back, keeping the place, the keys and the swipe.

import { useCallback, useEffect, useRef, type PointerEvent, type ReactNode } from 'react'
import { useNavigate } from 'react-router-dom'
import { t } from '../../i18n'
import { IconBack } from '../../icons'
import { isBackKey } from '../../ui/spatial'
import { saveProgress } from '../api/client.generated'
import { useSession } from '../session'
import { readerAt } from './readPlace'
import './read.css'

/** Back to where the person came from when that is inside the app, else the title's own page. */
export function useLeave(item: string): () => void {
  const nav = useNavigate()
  return useCallback(() => {
    if ((window.history.state?.idx ?? 0) > 0) nav(-1)
    else nav(`/item/${encodeURIComponent(item)}`, { replace: true })
  }, [nav, item])
}

export function Shell({ title, leave, tools, foot, children, theme = 'app' }: {
  title: string; leave: () => void; tools?: ReactNode; foot?: ReactNode; children: ReactNode; theme?: string
}) {
  return (
    <div className={'rd-page rd-theme-' + theme}>
      <div className="rd-bar">
        <button type="button" className="btn ghost sm rd-back" onClick={leave}><IconBack />{t('Back')}</button>
        <h1 className="rd-title" tabIndex={-1}>{title}</h1>
        <div className="rd-tools">{tools}</div>
      </div>
      <div className="rd-body">{children}</div>
      {foot && <div className="rd-foot">{foot}</div>}
    </div>
  )
}

/** Keeps the place a moment after the last turn, and on leaving. A place is in thousandths of a chapter or page. */
export function usePlace(item: string): (position: number, watched: boolean) => void {
  const { http } = useSession()
  const waiting = useRef<{ positionMs: number; watched?: boolean } | null>(null)
  const timer = useRef(0)
  const opened = useRef<number | null>(null)
  const send = useCallback(() => {
    window.clearTimeout(timer.current)
    const body = waiting.current
    waiting.current = null
    if (body) void saveProgress(http, item, body).catch(() => { /* the next turn tries again */ })
  }, [http, item])
  useEffect(() => {
    const hidden = () => { if (document.hidden) send() }
    document.addEventListener('visibilitychange', hidden)
    return () => { document.removeEventListener('visibilitychange', hidden); send() }
  }, [send])
  return useCallback((position: number, watched: boolean) => {
    readerAt(item, Math.round(position * 1000))
    // The place it opened at isn't news: a finished book looked at again stays finished until a page is turned.
    opened.current ??= position
    if (position === opened.current && !watched) return
    opened.current = NaN
    waiting.current = { positionMs: Math.round(position * 1000), ...(watched ? { watched: true } : {}) }
    window.clearTimeout(timer.current)
    timer.current = window.setTimeout(send, 1000)
  }, [item, send])
}

export type Turns = { next: () => void; previous: () => void; first: () => void; last: () => void; leave: () => void }

/** Arrows, space, Page keys, Home and End turn pages; Escape leaves. A right-to-left book's arrows are turned round. */
export function useReadingKeys(turns: Turns, rtl: boolean, scrolling = false) {
  const live = useRef({ turns, rtl, scrolling })
  live.current = { turns, rtl, scrolling }
  useEffect(() => {
    const on = (e: KeyboardEvent) => {
      const { turns: to, rtl: back, scrolling: scroll } = live.current
      if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey) return
      const at = e.target as HTMLElement | null
      // A panel or dialog has its own keys, and so has a field.
      if (at?.closest?.('[role=dialog], [role=alertdialog], input, select, textarea')) return
      if (e.key === 'Escape' || isBackKey(e)) { e.preventDefault(); to.leave(); return }
      if (e.key === ' ' && at?.closest?.('button, a')) return
      // A zoomed picture is moved about with the arrows.
      if (e.key.startsWith('Arrow') && at?.closest?.('[data-pans]')) return
      let go: (() => void) | null = null
      if (e.key === 'ArrowRight') go = back ? to.previous : to.next
      else if (e.key === 'ArrowLeft') go = back ? to.next : to.previous
      else if (!scroll && (e.key === 'PageDown' || (e.key === ' ' && !e.shiftKey))) go = to.next
      else if (!scroll && (e.key === 'PageUp' || (e.key === ' ' && e.shiftKey))) go = to.previous
      else if (e.key === 'Home') go = to.first
      else if (e.key === 'End') go = to.last
      if (go) { e.preventDefault(); go() }
    }
    window.addEventListener('keydown', on)
    return () => window.removeEventListener('keydown', on)
  }, [])
}

/** A finger's sideways swipe turns the page. */
export function useSwipe(next: () => void, previous: () => void, rtl: boolean) {
  const from = useRef<{ x: number; y: number } | null>(null)
  return {
    onPointerDown: (e: PointerEvent) => { from.current = e.pointerType === 'mouse' ? null : { x: e.clientX, y: e.clientY } },
    onPointerCancel: () => { from.current = null },
    onPointerUp: (e: PointerEvent) => {
      const was = from.current
      from.current = null
      if (!was) return
      const dx = e.clientX - was.x, dy = e.clientY - was.y
      if (Math.abs(dx) < 50 || Math.abs(dx) < Math.abs(dy)) return
      if ((dx < 0) !== rtl) next(); else previous()
    },
  }
}
