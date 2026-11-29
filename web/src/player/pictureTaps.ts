// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useRef, useState } from 'react'
import { DOUBLE_TAP_MS, isFinger, pictureTap, sideOf, tapRun, type TapRun } from './gestures'

// The height of the control bar along the bottom (with the seek bar above it), for a click while it has faded.
const BAR_ZONE = 96
// What counts as a menu, sheet or panel open over the picture: the controls don't fade under one (useIdle), and a tap
// doesn't hide them.
export const OVER_PICTURE = '.popover, .qmenu, .scene-panel, .view-settings, .picker-backdrop, .psheet-backdrop'

type Press = { pointerType: string; hidden: boolean; onBar: boolean }
// The mark a double tap leaves over the side of the picture it skipped on: which way, and how far the run has gone.
export type SkipMark = { dir: -1 | 1; total: number; n: number }

// usePictureTaps: the picture's own press, for every player. Spread `root` on the player's root (the element useIdle
// watches). What a press does is gestures.ts: a finger or a pen shows or hides the controls and never pauses; a mouse
// plays and pauses; a finger's double tap on the left or right third skips (onSkip), and leaves a mark to draw.
// The press is read when it begins, on the way down: by the time the click arrives, "were the controls hidden?" may
// have changed.
export function usePictureTaps(root: React.RefObject<HTMLElement | null>, video: React.RefObject<HTMLVideoElement | null>,
  opts: { togglePlay: () => void; bar?: boolean; onShow?: () => void; onSkip?: (dir: -1 | 1) => void }) {
  const press = useRef<Press | null>(null)
  const run = useRef<TapRun | null>(null)
  const finger = useRef(false)
  const guard = useRef(0)
  const [mark, setMark] = useState<SkipMark | null>(null)
  useEffect(() => {
    if (!mark) return
    const t = setTimeout(() => setMark(null), 700)
    return () => clearTimeout(t)
  }, [mark])
  useEffect(() => () => clearTimeout(guard.current), [])
  const hiddenNow = () => !!root.current?.classList.contains('controls-hidden')
  const show = (el: HTMLElement) => {
    // Shown, and counted as something done, so they stay for the usual few seconds (useIdle listens for this).
    el.classList.remove('controls-hidden', 'hide-cursor')
    el.dispatchEvent(new MouseEvent('mousemove'))
  }
  const hide = (el: HTMLElement) => { if (!video.current?.paused) el.classList.add('controls-hidden', 'hide-cursor') }
  const onPointerDownCapture = (e: React.PointerEvent) => {
    const r = root.current?.getBoundingClientRect()
    finger.current = isFinger(e.pointerType)
    press.current = { pointerType: e.pointerType, hidden: hiddenNow(), onBar: !!r && opts.bar !== false && r.bottom - e.clientY < BAR_ZONE }
  }
  const onClick = (e: React.MouseEvent) => {
    const el = root.current
    if (!el) return
    const began = press.current
    press.current = null
    // A click says what made it in today's browsers; an older one leaves that to the press before it. A click with no
    // pointer at all (Enter, a script) is nobody's finger.
    const native = (e.nativeEvent as PointerEvent).pointerType as string | undefined
    const pointerType = native !== undefined ? native : began?.pointerType ?? ''
    const from = began && began.pointerType === pointerType ? began : null
    const hidden = from ? from.hidden : hiddenNow()
    if (isFinger(pointerType) && opts.onSkip) {
      const r = el.getBoundingClientRect()
      const step = tapRun(run.current, { at: performance.now(), side: sideOf((e.clientX - r.left) / Math.max(1, r.width)), hidden })
      run.current = step.run
      if (step.skip) {
        if (step.restoreHidden === true) hide(el)
        else if (step.restoreHidden === false) show(el)
        opts.onSkip(step.skip)
        setMark((m) => ({ dir: step.skip as -1 | 1, total: step.total, n: (m?.n || 0) + 1 }))
        return
      }
    }
    const action = pictureTap({ pointerType, hidden, onBar: !!from?.onBar, paused: video.current?.paused ?? true, menuOpen: !!el.querySelector(OVER_PICTURE) })
    if (action === 'toggle-play') opts.togglePlay()
    else if (action === 'hide') hide(el)
    else if (action === 'show') {
      show(el)
      // For the length of a double tap the controls it brought take no presses: the second tap of a double tap is
      // meant for the picture, not for a button that has just appeared under the finger.
      if (isFinger(pointerType)) {
        el.classList.add('tap-guard')
        clearTimeout(guard.current)
        guard.current = window.setTimeout(() => el.classList.remove('tap-guard'), DOUBLE_TAP_MS + 50)
      }
      opts.onShow?.()
    }
  }
  // A long press on the picture is nothing: no browser menu (save video, copy), no selection.
  const onContextMenu = (e: React.MouseEvent) => {
    if (finger.current && (e.target as HTMLElement).closest?.('.stage, video')) e.preventDefault()
  }
  return {
    root: { onPointerDownCapture, onClick, onContextMenu },
    // What a mouse's double click does (full screen) is not what a finger's double tap does.
    twice: (f: (e: React.MouseEvent) => void) => (e: React.MouseEvent) => { if (!finger.current) f(e) },
    mark,
  }
}

// useOutsidePress: a press outside a panel that is open over the picture closes it, and does nothing else (it doesn't
// also pause, or hide the controls). The button that opened it toggles it itself.
export function useOutsidePress(box: React.RefObject<HTMLElement | null>, onClose: () => void, on = true) {
  const closeRef = useRef(onClose)
  closeRef.current = onClose
  useEffect(() => {
    if (!on) return
    const away = (e: PointerEvent) => {
      const el = e.target as Element | null
      if (!el || box.current?.contains(el) || el.closest('[aria-haspopup], .modal-backdrop, .modal')) return
      const swallow = (c: Event) => { c.stopPropagation(); c.preventDefault() }
      window.addEventListener('click', swallow, { capture: true, once: true })
      setTimeout(() => window.removeEventListener('click', swallow, { capture: true }), 600)
      closeRef.current()
    }
    document.addEventListener('pointerdown', away, true)
    return () => document.removeEventListener('pointerdown', away, true)
  }, [box, on])
}
