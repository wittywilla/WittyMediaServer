// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Going back returns to where the page was left: as far down, and on the card that was opened.

import { useEffect, useRef } from 'react'
import { useLocation, useNavigationType } from 'react-router-dom'
import { bringCard } from '../../sdui/render/longGrid'

type Place = { y: number; card: string }

/** The last pages visited; older ones start at their top again. */
const MOST = 50
const places = new Map<string, Place>()
const at = (key: string): Place => {
  const place = places.get(key) || { y: 0, card: '' }
  places.delete(key)
  places.set(key, place)
  if (places.size > MOST) places.delete(places.keys().next().value as string)
  return place
}

/** What returns to the place this page was left at: true once there. null: it starts at its top. */
export function usePlace(): (() => boolean) | null {
  const { key } = useLocation()
  const back = useNavigationType() === 'POP'
  // As it was left, not as it is while the page is drawn again.
  const left = useRef<{ key: string; place: Place | null }>({ key: '', place: null })
  if (left.current.key !== key) {
    const was = back ? places.get(key) : undefined
    left.current = { key, place: was && (was.y > 0 || was.card) ? { ...was } : null }
  }
  useEffect(() => {
    history.scrollRestoration = 'manual'
    const scrolled = () => { at(key).y = window.scrollY }
    // Safari doesn't focus a link that is clicked, so a click counts as well.
    const held = (e: Event) => {
      const card = e.target instanceof Element ? e.target.closest('#main [data-sdui-focus]')?.getAttribute('data-sdui-focus') : ''
      if (card) at(key).card = card
    }
    window.addEventListener('scroll', scrolled, { passive: true })
    document.addEventListener('focusin', held)
    document.addEventListener('click', held, true)
    return () => { window.removeEventListener('scroll', scrolled); document.removeEventListener('focusin', held); document.removeEventListener('click', held, true) }
  }, [key])
  const place = left.current.place
  if (!place) return null
  return () => {
    if (document.documentElement.scrollHeight < place.y + window.innerHeight) return false
    if (!place.card) { window.scrollTo({ top: place.y }); return true }
    const find = () => document.querySelector<HTMLElement>(`#main [data-sdui-focus="${CSS.escape(place.card)}"]`)
    if (!find()) bringCard(place.card)
    const card = find()
    if (!card) return false
    window.scrollTo({ top: place.y })
    card.focus({ preventScroll: true })
    // The list may have changed meanwhile: the card is in view all the same.
    const { top, bottom } = card.getBoundingClientRect()
    if (bottom < 0 || top > window.innerHeight) card.scrollIntoView({ block: 'center' })
    return document.activeElement === card
  }
}
