// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Small pieces the disc player is built on: the video's state, hiding the controls, full screen, a media query and
// moving focus between the player's own buttons.
import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { isBackKey } from '../../ui/spatial'
import { commandFor } from './plan'

/**
 * The video's state. `clock` off leaves the time and what is buffered alone, so a player that only needs to know whether
 * it plays or waits is not drawn again as the time goes by. Nothing is drawn for a page nobody sees.
 */
export function useVideoState(video: React.RefObject<HTMLVideoElement | null>, clock = true) {
  const [playing, setPlaying] = useState(false)
  const [time, setTime] = useState(0)
  const [buffered, setBuffered] = useState(0)
  const [waiting, setWaiting] = useState(false)
  useEffect(() => {
    const v = video.current
    if (!v) return
    const upd = () => {
      setPlaying(!v.paused && !v.ended)
      if (!clock || document.hidden) return
      setTime(v.currentTime)
      try { setBuffered(v.buffered.length ? v.buffered.end(v.buffered.length - 1) : 0) } catch { /* not ready */ }
    }
    const ev = ['play', 'pause', 'timeupdate', 'progress', 'ended', 'seeking', 'seeked', 'loadedmetadata']
    ev.forEach((e) => v.addEventListener(e, upd))
    document.addEventListener('visibilitychange', upd)
    const wait = () => setWaiting(true), go = () => setWaiting(false)
    v.addEventListener('waiting', wait); v.addEventListener('playing', go); v.addEventListener('canplay', go); v.addEventListener('seeked', go)
    upd()
    return () => {
      ev.forEach((e) => v.removeEventListener(e, upd))
      document.removeEventListener('visibilitychange', upd)
      v.removeEventListener('waiting', wait); v.removeEventListener('playing', go); v.removeEventListener('canplay', go); v.removeEventListener('seeked', go)
    }
  }, [video, clock])
  return { playing, time, buffered, waiting }
}

// Something open over the picture keeps the controls up: a menu or panel would fade away under the pointer.
const OVER_PICTURE = '.dp-picker, .dp-remote, .dp-remote-bar, .dp-pad:hover, .pb-pop, .pb-scenes, .pb-scrubbing'

/**
 * Hides the controls after `ms` without activity (0 or less: never): the class goes on the element itself. Pointer, touch
 * and keyboard count as activity. While the video is paused they stay, so a still picture always says it is paused; a
 * disc's menu is the exception, as the controls would cover its buttons.
 */
export function useIdle(ms: number, deps: unknown[] = []) {
  const ref = useRef<HTMLDivElement | null>(null)
  useEffect(() => {
    const el = ref.current
    if (!el) return
    let timer: ReturnType<typeof setTimeout>
    const hide = () => {
      const v = el.querySelector('video')
      if (v?.paused && !el.classList.contains('menu-mode')) return
      if (el.querySelector(OVER_PICTURE)) { timer = setTimeout(hide, ms); return }
      el.classList.add('controls-hidden', 'hide-cursor')
    }
    const show = () => {
      el.classList.remove('controls-hidden', 'hide-cursor')
      clearTimeout(timer)
      if (ms > 0) timer = setTimeout(hide, ms)
    }
    show()
    el.addEventListener('mousemove', show)
    el.addEventListener('mousedown', show)
    el.addEventListener('touchstart', show, { passive: true })
    el.addEventListener('touchend', show, { passive: true })
    window.addEventListener('keydown', show)
    // A video's play and pause don't bubble, so they are caught on the way down.
    el.addEventListener('pause', show, true)
    el.addEventListener('play', show, true)
    return () => {
      clearTimeout(timer)
      el.removeEventListener('mousemove', show); el.removeEventListener('mousedown', show); el.removeEventListener('touchstart', show); el.removeEventListener('touchend', show)
      window.removeEventListener('keydown', show); el.removeEventListener('pause', show, true); el.removeEventListener('play', show, true)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ms, ...deps])
  return ref
}

/** Every way a keyboard or a television's remote says Back. */
export const isBack = (e: { key: string; keyCode?: number }) => isBackKey(e) || commandFor(e.key) === 'back'

/** Whether the page is out of sight. */
export function useHidden(): boolean {
  const [hidden, setHidden] = useState(() => document.hidden)
  useEffect(() => {
    const change = () => setHidden(document.hidden)
    change()
    document.addEventListener('visibilitychange', change)
    return () => document.removeEventListener('visibilitychange', change)
  }, [])
  return hidden
}

/**
 * When something that opened over the player closes, focus goes back to what had it, else to the player: never nowhere.
 * Focus that has already gone somewhere else stays there.
 */
export function useFocusBack(open: boolean, player: React.RefObject<HTMLElement | null>) {
  useLayoutEffect(() => {
    if (!open) return
    const from = document.activeElement as HTMLElement | null
    return () => {
      requestAnimationFrame(() => {
        const at = document.activeElement
        if (at && at !== document.body) return
        const to = from?.isConnected && from !== document.body ? from : player.current
        to?.focus({ preventScroll: true })
      })
    }
  }, [open, player])
}

export function toggleFullscreen(el: HTMLElement | null) {
  if (!el) return
  if (document.fullscreenElement) { document.exitFullscreen().catch(() => {}); return }
  if (el.requestFullscreen) { el.requestFullscreen().catch(() => {}); return }
  // An iPhone's browser can only fill the screen with the video itself, in its own player.
  const v = el.querySelector('video') as (HTMLVideoElement & { webkitEnterFullscreen?: () => void }) | null
  try { v?.webkitEnterFullscreen?.() } catch { /* not ready yet */ }
}

export function useMedia(query: string): boolean {
  const [on, setOn] = useState(() => window.matchMedia(query).matches)
  useEffect(() => {
    const mq = window.matchMedia(query)
    const change = () => setOn(mq.matches)
    change()
    mq.addEventListener('change', change)
    return () => mq.removeEventListener('change', change)
  }, [query])
  return on
}

/** A television is far from the screen: the remote is a sheet there, and Back leaves the player. The server marks it on <html>. */
export const onTv = () => document.documentElement.classList.contains('tv-mode')

/** Phones, a window as short as one on its side, and a television: the remote is a sheet along the bottom. */
export const useSheetLayout = () => { const small = useMedia('(max-width: 700px), (max-height: 560px)'); return onTv() || small }

const NAV = '.dp-bigplay button, .dp-msg button, .dp-top button, .dp-bottom button, .dp-remote button, .dp-remote-bar button'
const usable = (e: HTMLElement) => !(e as HTMLButtonElement).disabled && e.tabIndex >= 0 && e.offsetParent !== null

/** The player's own buttons, in the order they are on screen. */
const controls = (root: HTMLElement | null) => (root ? [...root.querySelectorAll<HTMLElement>(NAV)].filter(usable) : [])

/** Puts focus on the player's controls: the first of the bottom bar (default), or the top bar's. */
export function focusControls(root: HTMLElement | null, where: 'first' | 'top' = 'first') {
  const sel = where === 'top' ? '.dp-top button' : '.dp-bottom button, .dp-remote button, .dp-remote-bar button'
  const list = root ? [...root.querySelectorAll<HTMLElement>(sel)].filter(usable) : []
  ;(list[0] ?? controls(root)[0])?.focus({ preventScroll: true })
}

/**
 * Arrow keys between the player's controls, as on a television: left and up go back one, right and down go on. Up from
 * the first returns false, so the key can go back to the picture.
 */
export function stepFocus(root: HTMLElement | null, from: HTMLElement, key: 'up' | 'down' | 'left' | 'right'): boolean {
  const list = controls(root)
  const i = list.findIndex((e) => e === from || e.contains(from))
  if (i < 0) return false
  const to = list[i + (key === 'left' || key === 'up' ? -1 : 1)]
  if (!to) return false
  to.focus({ preventScroll: true })
  return true
}
