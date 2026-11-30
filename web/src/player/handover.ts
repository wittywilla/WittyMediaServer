// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Moving a playing film to another stream without a black screen (VideoPlayer's step down to a smaller
// picture on a server that can't keep up). The new stream is asked for from a moment ahead and the old
// one plays on from what it holds; the player moves once the new one's first part is made, and the last
// picture stays on the screen over the change, until the new stream shows its first.
//
// No imports, so it can be tested on its own: the caller passes how to reach the server.

// partAt is the address of the part of a media playlist that holds the moment at (seconds), relative as
// written; '' when the playlist doesn't reach it.
export function partAt(playlist: string, at: number): string {
  let t = 0
  let dur = 0
  for (const raw of playlist.split('\n')) {
    const line = raw.trim()
    if (line.startsWith('#EXTINF:')) dur = Number.parseFloat(line.slice(8)) || 0
    else if (line && !line.startsWith('#')) {
      if (t + dur > at) return line
      t += dur
      dur = 0
    }
  }
  return ''
}

// firstMedia is the first media playlist a master playlist names, or '' for a media playlist itself.
export function firstMedia(playlist: string): string {
  if (!playlist.includes('#EXT-X-STREAM-INF')) return ''
  const lines = playlist.split('\n').map((l) => l.trim())
  const i = lines.findIndex((l) => l.startsWith('#EXT-X-STREAM-INF'))
  return lines.slice(i + 1).find((l) => l && !l.startsWith('#')) || ''
}

// partReady waits until the new stream's part holding the moment at is made (the server answers a part
// still being converted with 503 and a short wait), up to limitMs. It throws when it can't be had.
export async function partReady(url: string, at: number, headers: Record<string, string>, limitMs = 60000): Promise<void> {
  const until = Date.now() + limitMs
  // A server on the page's own address answers with addresses from its root.
  let base = new URL(url, globalThis.location?.href).href
  let text = await (await fetch(base, { headers })).text()
  const media = firstMedia(text)
  if (media) {
    base = new URL(media, base).href
    text = await (await fetch(base, { headers })).text()
  }
  const part = partAt(text, at)
  if (!part) throw new Error('the new stream does not reach the place')
  const href = new URL(part, base).href
  for (;;) {
    const r = await fetch(href, { headers })
    if (r.ok) { await r.arrayBuffer(); return }
    if (r.status !== 503 || Date.now() > until) throw new Error('the new stream is not ready: ' + r.status)
    await new Promise((d) => setTimeout(d, 1000))
  }
}

// holdPicture keeps the picture now on the screen, drawn over the video, until the video shows a picture
// again after it starts playing (or limitMs at most). Nothing happens when there is no picture to keep.
export function holdPicture(v: HTMLVideoElement, limitMs = 10000): void {
  const r = v.getBoundingClientRect()
  if (!v.videoWidth || !v.videoHeight || r.width < 2 || r.height < 2) return
  const dpr = window.devicePixelRatio || 1
  const c = document.createElement('canvas')
  c.width = Math.round(r.width * dpr)
  c.height = Math.round(r.height * dpr)
  const scale = Math.min(c.width / v.videoWidth, c.height / v.videoHeight)
  const w = v.videoWidth * scale, h = v.videoHeight * scale
  try {
    const cx = c.getContext('2d')
    if (!cx) return
    cx.fillStyle = '#000'
    cx.fillRect(0, 0, c.width, c.height)
    cx.drawImage(v, (c.width - w) / 2, (c.height - h) / 2, w, h)
  } catch { return }
  c.setAttribute('aria-hidden', 'true')
  c.dataset.held = '1'
  c.style.cssText = `position:absolute;left:${v.offsetLeft}px;top:${v.offsetTop}px;width:${r.width}px;height:${r.height}px;pointer-events:none`
  v.insertAdjacentElement('afterend', c)
  let gone = false
  const done = () => {
    if (gone) return
    gone = true
    c.remove()
    v.removeEventListener('playing', shown)
  }
  const shown = () => {
    const f = v as HTMLVideoElement & { requestVideoFrameCallback?: (cb: () => void) => number }
    if (f.requestVideoFrameCallback) f.requestVideoFrameCallback(done)
    else done()
  }
  v.addEventListener('playing', shown)
  setTimeout(done, limitMs)
}
