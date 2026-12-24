// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Draws one channel graphic (shared/TV-GRAPHICS.md) into a 16:9 stage. WittyTV's Channel studio keeps the same file
// (views/web/js/studio/draw.js): change both together.

const FONTS = {
  sans: 'system-ui, -apple-system, "Segoe UI", Roboto, "Noto Sans", sans-serif',
  serif: 'Georgia, "Times New Roman", "Noto Serif", serif',
  mono: 'ui-monospace, "SF Mono", Menlo, Consolas, "DejaVu Sans Mono", monospace',
  narrow: '"Arial Narrow", "Roboto Condensed", "Noto Sans", "Helvetica Neue", sans-serif',
}

// The lowest a graphic reaches while captions are up.
export const CAPTION_LINE = 68

const clock = (s) => new Date(s * 1000).toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' })
const span = (s) => {
  const n = Math.max(0, Math.round(s))
  const two = (v) => String(v).padStart(2, '0')
  return n >= 3600 ? `${Math.floor(n / 3600)}:${two(Math.floor(n / 60) % 60)}:${two(n % 60)}` : `${Math.floor(n / 60)}:${two(n % 60)}`
}

/** How far up a graphic moves to clear captions, percent of height; null when it can't be shown. */
export function captionLift(layers) {
  if (!layers.length) return 0
  const low = Math.max(...layers.map((l) => l.y + l.h))
  const high = Math.min(...layers.map((l) => l.y))
  if (low <= CAPTION_LINE) return 0
  const up = low - CAPTION_LINE
  return high - up >= 0 ? up : null
}

const AWAY = {
  fade: {},
  'slide-left': { transform: 'translateX(-12cqw)' },
  'slide-right': { transform: 'translateX(12cqw)' },
  'slide-up': { transform: 'translateY(-12cqh)' },
  'slide-down': { transform: 'translateY(12cqh)' },
  wipe: { clipPath: 'inset(0 100% 0 0)' },
  unfold: { clipPath: 'inset(50% 0 50% 0)' },
}
const HERE = { wipe: { clipPath: 'inset(0 0 0 0)' }, unfold: { clipPath: 'inset(0 0 0 0)' } }

function move(el, m, sec, out, opacity) {
  if (!m || !AWAY[m.as]) return null
  // A slide from "up" comes from above, from "down" from below; wipe and unfold only uncover.
  const away = { opacity: m.as === 'wipe' || m.as === 'unfold' ? opacity : 0, ...AWAY[m.as] }
  const here = { opacity, ...(AWAY[m.as].transform ? { transform: 'none' } : {}), ...(HERE[m.as]?.clipPath ? { clipPath: HERE[m.as].clipPath } : {}) }
  const ms = Math.min(1500, Math.max(200, m.ms || 400))
  const delay = out ? Math.max(0, sec * 1000 - ms) : m.delay || 0
  return el.animate(out ? [here, away] : [away, here], { duration: ms, delay, fill: out ? 'forwards' : 'both', easing: out ? 'ease-in' : 'ease-out' })
}

function words(el, l) {
  el.style.fontFamily = FONTS[l.font] || FONTS.sans
  if (l.font === 'narrow') el.style.fontStretch = 'condensed'
  el.style.fontSize = `${l.size || 4}cqh`
  el.style.lineHeight = '1.25'
  el.style.fontWeight = String(l.weight || 400)
  el.style.color = l.color || '#fff'
  el.style.textAlign = l.align || 'start'
  if (l.upper) el.style.textTransform = 'uppercase'
  if (l.shadow) el.style.textShadow = '0 0.08em 0.25em rgba(0,0,0,.85)'
}

/**
 * Puts a graphic on a stage (an element with `container-type: size` over the picture).
 * opts: { sec, reduced, captions, resolve(src) -> url, onImageError }.
 * Returns { root, seek(seconds), play(from seconds), pause(), tick(now in Unix seconds), remove() }.
 */
export function drawGraphic(stage, graphic, { sec = 10, reduced = false, captions = false, resolve = (s) => s } = {}) {
  const root = document.createElement('div')
  root.className = 'wg'
  root.setAttribute('aria-hidden', 'true')
  Object.assign(root.style, { position: 'absolute', inset: '0', pointerEvents: 'none', overflow: 'hidden' })
  const layers = graphic?.layers || []
  const lift = captions ? captionLift(layers) : 0
  const anims = []
  const live = []
  for (const l of lift === null ? [] : layers) {
    const el = document.createElement('div')
    el.dataset.layer = l.id || ''
    const opacity = (l.opacity ?? 100) / 100
    Object.assign(el.style, { position: 'absolute', boxSizing: 'border-box', left: `${l.x}%`, top: `${l.y - lift}%`, width: `${l.w}%`, height: `${l.h}%`, opacity: String(opacity) })
    if (l.radius) el.style.borderRadius = `${l.radius}cqh`
    if (l.type === 'box') {
      el.style.background = l.fill || 'transparent'
      if (l.edge && l.edgeWidth) el.style.border = `${l.edgeWidth}cqh solid ${l.edge}`
    } else if (l.type === 'image') {
      const img = document.createElement('img')
      img.src = l.src.startsWith('data:') ? l.src : resolve(l.src)
      img.alt = l.alt || ''
      img.draggable = false
      img.onerror = () => { el.style.display = 'none' }
      Object.assign(img.style, { width: '100%', height: '100%', objectFit: l.fit || 'contain', borderRadius: 'inherit', display: 'block' })
      el.append(img)
    } else if (l.type === 'progress') {
      el.style.background = l.fill || 'rgba(255,255,255,.35)'
      el.style.overflow = 'hidden'
      const done = document.createElement('div')
      Object.assign(done.style, { height: '100%', width: '0', background: l.color || '#fff' })
      el.append(done)
      live.push((now) => { done.style.width = `${l.to > l.from ? Math.min(100, Math.max(0, ((now - l.from) / (l.to - l.from)) * 100)) : 40}%` })
    } else {
      words(el, l)
      const line = document.createElement('div')
      line.dir = 'auto'
      Object.assign(line.style, { overflow: 'hidden', textOverflow: 'ellipsis', display: '-webkit-box', webkitBoxOrient: 'vertical', webkitLineClamp: String(l.lines || 1), overflowWrap: 'anywhere' })
      line.style.textAlign = l.align || 'start'
      line.textContent = l.text || ''
      el.append(line)
      if (l.type === 'clock') live.push((now) => { line.textContent = clock(now) })
      if (l.type === 'countdown') live.push((now) => { line.textContent = span(l.to - now) })
    }
    root.append(el)
    if (!reduced) anims.push(move(el, l.in, sec, false, opacity), move(el, l.out, sec, true, opacity))
  }
  stage.append(root)
  const tick = (now = Date.now() / 1000) => live.forEach((f) => f(now))
  tick()
  const all = () => anims.filter(Boolean)
  return {
    root,
    seek: (at) => all().forEach((a) => { a.pause(); a.currentTime = at * 1000 }),
    play: (from = 0) => all().forEach((a) => { a.currentTime = from * 1000; a.play() }),
    pause: () => all().forEach((a) => a.pause()),
    tick,
    remove: () => { all().forEach((a) => a.cancel()); root.remove() },
  }
}
