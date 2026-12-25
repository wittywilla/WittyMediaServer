// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The cover in the chosen shape, its colour, and a small pulse with the low notes. All in CSS; motion is off for
// someone who asked for less.
import { useEffect, useRef, useState, type CSSProperties, type PointerEvent, type ReactNode } from 'react'
import { useMedia } from '../../ui/useMedia'
import { Cover } from './cover'
import type { Graph } from './graph'
import { ART_PARTS, type Look } from './look'
import './art.css'

const colours = new Map<string, string>()

/** The most colourful bright part of a picture, from a tiny copy. Empty where there is none to read. */
export function useArtColour(url: string) {
  const [colour, setColour] = useState(() => colours.get(url) ?? '')
  useEffect(() => {
    setColour(colours.get(url) ?? '')
    if (!url || colours.has(url)) return
    let live = true
    const img = new Image()
    img.crossOrigin = 'use-credentials'
    img.onload = () => {
      const c = document.createElement('canvas')
      c.width = c.height = 16
      const g = c.getContext('2d', { willReadFrequently: true })
      if (!g) return
      g.drawImage(img, 0, 0, 16, 16)
      let data: Uint8ClampedArray
      try { data = g.getImageData(0, 0, 16, 16).data } catch { return }
      let r = 0, gr = 0, b = 0, weight = 0
      for (let i = 0; i < data.length; i += 4) {
        const hi = Math.max(data[i], data[i + 1], data[i + 2]), lo = Math.min(data[i], data[i + 1], data[i + 2])
        const w = (hi - lo + 8) * (hi + 24)
        r += data[i] * w; gr += data[i + 1] * w; b += data[i + 2] * w; weight += w
      }
      const lift = Math.min(2.2, 190 / Math.max(r / weight, gr / weight, b / weight, 1))
      const to = `rgb(${[r, gr, b].map((v) => Math.round(Math.min(255, (v / weight) * lift))).join(' ')})`
      if (colours.size >= 400) colours.clear()
      colours.set(url, to)
      if (live) setColour(to)
    }
    img.src = url
    return () => { live = false }
  }, [url])
  return colour
}

export function ArtView({ src, look, playing, title, graph, canvas, songKey, progress = 0, next }: {
  src: string; look: Look; playing: boolean; title: string; graph: Graph | null
  /** Which song this is: a change of it slides the record in and out, also between songs with one cover. */
  songKey?: string
  /** A canvas in the cover's place. */
  canvas?: ReactNode
  /** How far the song is, 0 to 1, in whole seconds: an arm and a tape's reels follow it. */
  progress?: number
  /** The covers of the songs to come, the soonest first. */
  next?: string[]
}) {
  const box = useRef<HTMLDivElement>(null)
  const still = useMedia('(prefers-reduced-motion: reduce)')
  const pulse = look.pulse && playing && !still && !!graph
  useEffect(() => {
    const el = box.current
    if (!pulse || !el || !graph) return
    const tap = graph.ctx.createAnalyser()
    tap.fftSize = 256
    graph.output.connect(tap)
    const bins = new Uint8Array(tap.frequencyBinCount)
    // Twelve a second is enough for a swell, and costs next to nothing.
    const timer = window.setInterval(() => {
      if (document.hidden) return
      tap.getByteFrequencyData(bins)
      el.style.setProperty('--beat', String((bins[0] + bins[1] + bins[2]) / 765))
    }, 80)
    return () => { window.clearInterval(timer); try { graph.output.disconnect(tap) } catch { /* closed */ } el.style.removeProperty('--beat') }
  }, [pulse, graph])
  const tilt = (e: PointerEvent) => {
    const el = box.current
    if (look.art !== 'tilt' || still || !el) return
    const r = el.getBoundingClientRect()
    el.style.setProperty('--tx', String((e.clientX - r.left) / r.width - 0.5))
    el.style.setProperty('--ty', String((e.clientY - r.top) / r.height - 0.5))
  }
  const rest = () => { box.current?.style.removeProperty('--tx'); box.current?.style.removeProperty('--ty') }
  // A look made of parts (look.ts): a platter that turns, and a sleeve it stands out of. The platter is out once the
  // song has played, and goes in and comes out again around a change of song, the sleeve changing while it is in.
  const parts = ART_PARTS[look.art]
  const slides = !!parts?.sleeve && !still
  // A canvas in the cover's place lies over the cover, which stays until the video really plays.
  const moving = (under: ReactNode) => (canvas ? <span className="mu-moving">{under}{canvas}</span> : under)
  const [started, setStarted] = useState(playing)
  const song = songKey ?? src
  const [seated, setSeated] = useState({ song, src })
  useEffect(() => { if (playing || progress > 0) setStarted(true) }, [playing, progress])
  useEffect(() => {
    if (seated.song === song && seated.src === src) return
    // The same song with another picture (it came late), or no slide at all: change in place.
    if (!slides || seated.song === song) { setSeated({ song, src }); return }
    const timer = window.setTimeout(() => setSeated({ song, src }), 420)
    return () => window.clearTimeout(timer)
  }, [song, src, seated, slides])
  // In a stack the cover in front leaves when another song comes.
  const [gone, setGone] = useState('')
  const front = useRef({ song, src })
  const leaves = !!parts?.behind && !still
  useEffect(() => {
    const was = front.current
    front.current = { song, src }
    if (was.song !== song) setGone(leaves ? was.src : '')
  }, [song, src, leaves])
  if (parts) {
    const shown = slides ? seated.src : src
    const out = !slides || (started && seated.song === song)
    const at = Math.max(0, Math.min(1, progress))
    const sizes = { '--ar-out': parts.out, '--ar-size': parts.size, '--ar-label': parts.label, '--ar-hole': parts.hole, '--ar-turn': parts.turn + 's', '--ar-wide': parts.wide ?? 1 + parts.out * parts.size,
      // The arm lies on the record while it plays, further in as the song goes, and goes back to its rest on pause.
      ...(parts.arm && { '--ar-arm': (playing ? parts.arm[1] + (parts.arm[2] - parts.arm[1]) * at : parts.arm[0]) + 'deg' }),
      ...(parts.reels && { '--ar-full': parts.reels.full, '--ar-left': 1 - (1 - parts.reels.empty / parts.reels.full) * at, '--ar-right': parts.reels.empty / parts.reels.full + (1 - parts.reels.empty / parts.reels.full) * at }),
    } as CSSProperties
    const onPlatter = parts.sleeve ? <Cover className="mu-art" src={shown || undefined} title={title} /> : moving(<Cover key={src} className="mu-art" src={src || undefined} title={title} />)
    const picture = (url: string) => <Cover key={url} className="mu-art" src={url || undefined} title={title} />
    return (
      <div ref={box} style={sizes} className={'mu-cover ar ar-look-' + look.art + (out ? ' ar-out' : '') + (look.reflection ? ' mu-reflect' : '') + (playing ? ' mu-turning' : '') + (pulse ? ' mu-pulse' : '')}>
        <div className="mu-cover-in">
          {parts.platter && <div className="ar-slide" aria-hidden={parts.sleeve || undefined}>
            <div className={'ar-platter ar-' + parts.platter}>
              <div className="ar-label">{onPlatter}</div>
              <span className="ar-hole" aria-hidden="true" />
            </div>
            <span className="ar-sheen" aria-hidden="true" />
          </div>}
          {parts.sleeve && <div className="ar-sleeve-face">{moving(picture(shown))}</div>}
          {parts.arm && <span className="ar-arm" aria-hidden="true" />}
          {parts.reels && <>
            <div className="ar-shell">{moving(picture(src))}</div>
            <div className="ar-window" aria-hidden="true">
              {['left', 'right'].map((side) => <span key={side} className={'ar-reel ar-reel-' + side}><span className="ar-tape" /><span className="ar-hub" /></span>)}
            </div>
          </>}
          {!!parts.behind && <>
            {(next ?? []).slice(0, parts.behind).map((url, i) => <div key={i} className="ar-card ar-behind" style={{ '--ar-n': i + 1 } as CSSProperties} aria-hidden="true">{picture(url)}</div>).reverse()}
            <div className="ar-card">{moving(picture(src))}</div>
            {!!gone && <div key={'gone' + song} className="ar-card ar-gone" aria-hidden="true" onAnimationEnd={() => setGone('')}>{picture(gone)}</div>}
          </>}
        </div>
      </div>
    )
  }
  return (
    <div ref={box} className={'mu-cover mu-cover-' + look.art + (look.reflection ? ' mu-reflect' : '') + (playing ? ' mu-turning' : '') + (pulse ? ' mu-pulse' : '')}
      onPointerMove={tilt} onPointerLeave={rest}>
      <div className="mu-cover-in">
        {moving(<Cover key={src} className="mu-art" src={src || undefined} title={title} />)}
      </div>
      {look.art === 'polaroid' && <bdi className="mu-caption" aria-hidden="true">{title}</bdi>}
    </div>
  )
}
