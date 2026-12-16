// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState } from 'react'
import { logoImageUrl, useLogo } from '../../components/BrandLogo'
import { mediaUrl } from '../../api'
import type { Look } from './look'
import { logoSrc, type GuideChannel } from './tvApi'
import { useTvDisplay } from './tvDisplay'
import { madeLogoUrl } from './madeLogo'

// A channel's picture: the owner's own upload first, then what the logo service has
// for its network or studio. The service gives nothing until the owner has agreed to
// the download or uploaded one; a library channel then wears the logo WittyTV draws for
// it (madeLogo.ts), and anything else simply goes by its name.

type Mark = Pick<GuideChannel, 'logo' | 'name' | 'brand'> & { made?: string }

// withName: the channel's name under its logo too, when the owner chose that (tvDisplay.ts).
// Logos are drawn in one colour unless the owner chose their own colours, or the logo has a
// background of its own that can't be taken off (opaque): those sit on a plate.
export function ChannelLogo({ ch, look, on, fallback = null, withName = false }: { ch: Mark; look: Look; on: 'dark' | 'light'; fallback?: React.ReactNode; withName?: boolean }) {
  const own = look.logos ? logoSrc(ch.logo) : ''
  const info = useLogo(ch.brand?.kind || 'studio', look.logos && !own && ch.brand ? ch.brand.name : '')
  const display = useTvDisplay()
  const [broken, setBroken] = useState(false)
  useEffect(() => setBroken(false), [own, info?.id, info?.version, ch.made])
  if (broken) return <>{fallback}</>
  let img: React.ReactNode
  if (own) img = <img className="ctv-logo" src={own} alt={withName ? '' : ch.name} loading="lazy" onError={() => setBroken(true)} />
  else if (!info?.has) {
    const made = look.logos ? madeLogoUrl(ch.made, on) : ''
    if (!made) return <>{fallback}</>
    img = <img className="ctv-logo made" src={mediaUrl(made)} alt={withName ? '' : ch.name} loading="lazy" onError={() => setBroken(true)} />
  } else {
    const colour = info.opaque || display.logoStyle === 'colour'
    const variant = colour ? 'original' : on === 'dark' ? 'white' : 'dark'
    img = <img className={'ctv-logo' + (colour ? ' plate' : '')} src={logoImageUrl(info, variant)} alt={withName ? '' : ch.name} loading="lazy" onError={() => setBroken(true)} />
  }
  if (!withName) return <>{img}</>
  return <span className="ctv-mark">{img}<span className="ctv-mark-name">{ch.name}</span></span>
}

// In the guide's rows the logo stands for the name, with the name under it if the owner chose.
export function ChannelMark({ ch, look, on }: { ch: Mark; look: Look; on: 'dark' | 'light' }) {
  const display = useTvDisplay()
  return <ChannelLogo ch={ch} look={look} on={on} withName={display.logoName} fallback={<span className="ctv-name">{ch.name}</span>} />
}
