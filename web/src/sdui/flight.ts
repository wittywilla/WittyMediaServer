// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// No blank cut between what was pressed and what it opens. A card's poster flies into its place on the title's page;
// a press on Play holds the title's wide picture and name over the player until the film is running. Loaded lazily
// by PageView, and does nothing with reduced motion or a look whose screens cut. Only transform and opacity move.
import './flight.css'

/** The same picture, whatever width it was asked in. */
export const pictureKey = (src: string): string => src.replace(/([?&])w=\d+(&|$)/, '$1').replace(/[?&]$/, '')

const root = () => document.documentElement
const still = () => window.matchMedia('(prefers-reduced-motion: reduce)').matches || root().dataset.motion === 'reduced' || root().dataset.screen === 'cut'

let installed = false
let cancel: (() => void) | null = null

export function install() {
  if (installed || typeof document.body.animate !== 'function') return
  installed = true
  // In capture: what was pressed is measured before the page it is on goes away.
  document.addEventListener('click', pressed, true)
}

function pressed(e: MouseEvent) {
  // Whatever an earlier press was waiting for, this one is the newer wish.
  cancel?.()
  if (still() || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return
  const el = (e.target as Element | null)?.closest?.('a, button')
  if (!el) return
  const img = el.matches('.card') ? el.querySelector<HTMLImageElement>('.poster img') : null
  const scene = el.closest('.sdui-hero, .sdui-detail')
  if (img && img.naturalWidth) fly(img)
  else if (scene) open(scene)
}

/** Calls `look` every frame until it says it is done, or for `ms`; `end` runs once either way. */
function watch(ms: number, look: () => boolean, end: () => void): () => void {
  const until = performance.now() + ms
  let frame = 0, over = false
  const stop = () => { if (over) return; over = true; cancelAnimationFrame(frame); end() }
  const tick = () => { if (look() || performance.now() > until) stop(); else frame = requestAnimationFrame(tick) }
  frame = requestAnimationFrame(tick)
  return stop
}

const leave = (el: HTMLElement) => {
  const done = () => el.remove()
  el.animate([{ opacity: getComputedStyle(el).opacity }, { opacity: 0 }], { duration: 240, fill: 'forwards' }).finished.then(done, done)
}

function fly(img: HTMLImageElement) {
  const from = img.getBoundingClientRect()
  if (!from.width || !from.height) return
  const was = location.pathname
  const key = pictureKey(img.src)
  const radius = getComputedStyle(img.closest('.poster') ?? img).borderRadius
  let ghost: HTMLElement | null = null
  let zoom = 1
  let landed = false
  const box = (r: DOMRect) => Object.assign(ghost!.style, { left: r.left / zoom + 'px', top: r.top / zoom + 'px', width: r.width / zoom + 'px', height: r.height / zoom + 'px' })
  cancel = watch(1800, () => {
    if (location.pathname === was) return false
    if (location.pathname.startsWith('/play/')) return true
    if (!ghost) {
      ghost = document.createElement('div')
      ghost.className = 'flight-card'
      ghost.setAttribute('aria-hidden', 'true')
      ghost.style.borderRadius = radius
      const copy = img.cloneNode() as HTMLImageElement
      copy.removeAttribute('class'); copy.loading = 'eager'
      ghost.appendChild(copy)
      // A page drawn at a zoom of its own measures in other units than it is styled in.
      ghost.style.width = '100px'
      document.body.appendChild(ghost)
      zoom = ghost.getBoundingClientRect().width / 100 || 1
      box(from)
    }
    const to = document.querySelector<HTMLImageElement>('.sdui-detail > .detail .poster img')
    if (!to) return false
    if (pictureKey(to.src) !== key) return true
    const poster = to.closest<HTMLElement>('.poster')!
    // Measured where it ends up: the page's own arrival (finish.css) may still be sliding it in.
    if (document.getAnimations().some((a) => { const t = (a.effect as KeyframeEffect | null)?.target; return !!t && t.contains(poster) })) { poster.style.opacity = '0'; return false }
    const r = poster.getBoundingClientRect()
    poster.style.opacity = ''
    if (!r.width || !r.height) return true
    landed = true
    const g = ghost
    poster.style.opacity = '0'
    box(r)
    const a = g.animate([{ transform: `translate(${(from.left - r.left) / zoom}px, ${(from.top - r.top) / zoom}px) scale(${from.width / r.width}, ${from.height / r.height})` }, { transform: 'none' }], { duration: 420, easing: 'cubic-bezier(.2, .8, .2, 1)', fill: 'both' })
    const show = () => { poster.style.opacity = ''; leave(g) }
    // Stays until the page's own picture can be seen under it.
    Promise.all([a.finished, to.decode()]).then(show, show)
    return true
  }, () => {
    if (landed || !ghost) return
    document.querySelectorAll<HTMLElement>('.sdui-detail .poster[style]').forEach((p) => { p.style.opacity = '' })
    leave(ghost)
  })
}

function open(scene: Element) {
  const bg = scene.querySelector<HTMLElement>('.bg[data-slide="now"], .detail-hero .bg')
  const picture = bg?.style.backgroundImage
  if (!picture) return
  const logo = scene.querySelector<HTMLImageElement>('.sdui-logo img')
  const name = scene.querySelector('h1[data-part="title"]')?.textContent || logo?.alt || ''
  const was = location.pathname
  const at = performance.now()
  let cover: HTMLElement | null = null
  let shown = 0, ready = 0
  const away = new AbortController()
  const on = (type: string, f: () => void) => document.addEventListener(type, f, { capture: true, signal: away.signal })
  cancel = watch(6000, () => {
    if (!cover) {
      // A press that opened no player (a dot, Watch later) is forgotten.
      if (location.pathname === was || !location.pathname.startsWith('/play/')) return performance.now() > at + 1500
      cover = document.createElement('div')
      cover.className = 'flight-open'
      cover.setAttribute('aria-hidden', 'true')
      const art = cover.appendChild(document.createElement('div'))
      art.className = 'flight-art'
      art.style.backgroundImage = picture
      const words = cover.appendChild(document.createElement(logo ? 'img' : 'p'))
      words.className = 'flight-name'
      if (words instanceof HTMLImageElement) { words.src = logo!.src; words.alt = '' } else words.textContent = name
      document.body.appendChild(cover)
      shown = performance.now()
      // The film is running, or can't; or the person wants at the player now.
      on('playing', () => { ready ||= performance.now() })
      on('canplay', () => { ready ||= performance.now() + 800 })
      for (const type of ['error', 'keydown', 'pointerdown']) on(type, () => cancel?.())
    }
    if (!location.pathname.startsWith('/play/') || document.querySelector('.ap-failed, .ap-over, .ap [role="alertdialog"], .modal-backdrop')) return true
    // Long enough to be seen as an opening, never a wait of its own.
    return ready > 0 && performance.now() >= Math.max(ready, shown + 700)
  }, () => {
    away.abort()
    if (cover) leave(cover)
  })
}
