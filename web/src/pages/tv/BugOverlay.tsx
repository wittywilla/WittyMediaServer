// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState } from 'react'
import { ChannelLogo } from './ChannelLogo'
import type { Look } from './look'
import type { GuideChannel } from './tvApi'
import type { LogoBug } from './logoBug'
import './bug.css'

// The channel's logo over the picture (logoBug.ts says when). BugMark is the logo itself, in its
// corner of whatever box it is in, sized by that box's height: the player's picture, or the
// editor's preview, so the two look the same. It is a picture, not a control: screen readers
// already hear the channel's name from the banner, so it's hidden from them.

type Mark = Pick<GuideChannel, 'logo' | 'name' | 'brand' | 'made'>

// fallback: what stands in when the channel has no logo (the editor's preview shows its name; the player, nothing).
export function BugMark({ bug, ch, look, shown, fallback = null }: { bug: LogoBug; ch: Mark; look: Look; shown: boolean; fallback?: React.ReactNode }) {
  const style = { '--bug-size': bug.size, opacity: shown ? bug.opacity / 100 : 0 } as React.CSSProperties
  return (
    <div className="ctv-bug" data-corner={bug.corner} data-shown={shown ? '' : undefined} style={style} aria-hidden="true">
      {/* Always the logo, whatever the guide's own "Channel logos" choice: this is the owner's. */}
      <ChannelLogo ch={ch} look={{ ...look, logos: true }} on="dark" fallback={fallback} />
    </div>
  )
}

// The rectangle the picture is drawn in inside its box: a video is fitted whole (contain), so
// on a screen of another shape it has bars, and the logo belongs on the picture, not the bars.
function pictureRect(box: DOMRect, vw: number, vh: number) {
  if (!vw || !vh || !box.width || !box.height) return { left: 0, top: 0, width: box.width, height: box.height }
  const scale = Math.min(box.width / vw, box.height / vh)
  const width = vw * scale, height = vh * scale
  return { left: (box.width - width) / 2, top: (box.height - height) / 2, width, height }
}

// Over the player: a box the size of the picture, following the window and the video's shape.
export function PictureBug({ bug, ch, look, shown, stage, video }: { bug: LogoBug; ch: Mark; look: Look; shown: boolean; stage: React.RefObject<HTMLDivElement | null>; video: HTMLVideoElement | null }) {
  const [rect, setRect] = useState<{ left: number; top: number; width: number; height: number } | null>(null)
  useEffect(() => {
    const el = stage.current
    if (!el) return
    const measure = () => {
      const r = pictureRect(el.getBoundingClientRect(), video?.videoWidth || 0, video?.videoHeight || 0)
      setRect({ ...r, left: r.left + el.offsetLeft, top: r.top + el.offsetTop })
    }
    measure()
    const ro = new ResizeObserver(measure)
    ro.observe(el)
    video?.addEventListener('loadedmetadata', measure)
    video?.addEventListener('resize', measure)
    return () => { ro.disconnect(); video?.removeEventListener('loadedmetadata', measure); video?.removeEventListener('resize', measure) }
  }, [stage, video])
  if (!rect) return null
  return (
    <div className="ctv-bugbox" style={{ left: rect.left, top: rect.top, width: rect.width, height: rect.height }}>
      <BugMark bug={bug} ch={ch} look={look} shown={shown} />
    </div>
  )
}
