// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A title's cover: its address, and the same stand-in where there is none or it won't load.
import { useState } from 'react'
import { getPicturePath, type GetPictureQuery } from '../api/client.generated'
import { BASE } from '../api/http'
import { artGround } from '../../ui/Placeholder'

export const coverUrl = (picture: string, query?: GetPictureQuery) => BASE + getPicturePath(picture, query)

/** `title` gives the stand-in the colour the pages draw it in. */
export function Cover({ src, title, className, lazy }: { src: string | undefined; title?: string; className?: string; lazy?: boolean }) {
  const [failed, setFailed] = useState('')
  return src && failed !== src
    ? <img className={className} src={src} alt="" loading={lazy ? 'lazy' : undefined} onError={() => setFailed(src)} />
    : <span className={(className ? className + ' ' : '') + 'mu-noart'} style={title ? { background: artGround(title), color: 'white' } : undefined} aria-hidden="true">♪</span>
}
