// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// "Pause the film while the scenes are open" (viewPrefs.scenesPause): on a phone, a tablet or a TV, or on every screen.
import { useRef, type RefObject } from 'react'
import { useTvMode } from '../tvmode/mode'
import { useMedia } from '../ui/useMedia'
import type { ViewPrefs } from './viewPrefs'

/** What a scenes panel calls as it opens; what that returns, it calls as it closes. */
export type HoldFilm = () => (() => void) | undefined

/** hold pauses the film if the setting says so, and its return resumes it only if that pause is what stopped it.
 * forget: the viewer (or a disc) has asked to play or pause since, so closing the panel leaves the film as it is. */
export function useScenesPause(video: RefObject<HTMLVideoElement | null>, when: ViewPrefs['scenesPause'], may: () => boolean) {
  const tv = useTvMode()
  const finger = useMedia('(pointer: coarse)')
  const held = useRef(false)
  const hold: HoldFilm = () => {
    const m = video.current
    if (!(when === 'always' || tv || finger) || !m || m.paused || !may()) return
    m.pause()
    held.current = true
    // Started by anything else while the panel is open: that is no longer our pause to undo.
    const played = () => { if (!m.paused) held.current = false }
    m.addEventListener('play', played)
    return () => {
      m.removeEventListener('play', played)
      // Not once the player has gone: a video element taken off the page would go on sounding.
      if (held.current && m.isConnected) void m.play().catch(() => {})
      held.current = false
    }
  }
  return { hold, forget: () => { held.current = false } }
}
