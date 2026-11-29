// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useRef } from 'react'
import { pictureTap } from './gestures'

// The height of the control bar along the bottom (with the seek bar above it), for a click while it has faded.
const BAR_ZONE = 96
// What counts as a menu, sheet or panel open over the picture: the controls don't fade under one (useIdle), and a tap
// doesn't hide them.
export const OVER_PICTURE = '.popover, .qmenu, .scene-panel, .view-settings, .picker-backdrop, .psheet-backdrop'

type Press = { pointerType: string; hidden: boolean; onBar: boolean }

// usePictureTaps: the picture's own press, for every player. Spread what it returns on the player's root (the element
// useIdle watches). What a press does is gestures.ts's pictureTap: a finger or a pen shows or hides the controls and
// never pauses; a mouse plays and pauses.
// The press is read when it begins, on the way down: by the time the click arrives the press itself has already
// brought faded controls back (useIdle), and "were they hidden?" is the whole question.
export function usePictureTaps(root: React.RefObject<HTMLElement | null>, video: React.RefObject<HTMLVideoElement | null>,
  opts: { togglePlay: () => void; bar?: boolean; onShow?: () => void }) {
  const press = useRef<Press | null>(null)
  const hiddenNow = () => !!root.current?.classList.contains('controls-hidden')
  const onPointerDownCapture = (e: React.PointerEvent) => {
    const r = root.current?.getBoundingClientRect()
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
    const action = pictureTap({
      pointerType, hidden: from ? from.hidden : hiddenNow(), onBar: !!from?.onBar,
      paused: video.current?.paused ?? true, menuOpen: !!el.querySelector(OVER_PICTURE),
    })
    if (action === 'toggle-play') opts.togglePlay()
    else if (action === 'hide') el.classList.add('controls-hidden', 'hide-cursor')
    else if (action === 'show') {
      // Shown, and counted as something done, so they stay for the usual few seconds (useIdle listens for this).
      el.classList.remove('controls-hidden', 'hide-cursor')
      el.dispatchEvent(new MouseEvent('mousemove'))
      opts.onShow?.()
    }
  }
  return { onPointerDownCapture, onClick }
}
