// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A title's cover: its address, and the same stand-in where there is none or it won't load.
import { useState } from 'react'
import { getPicturePath, type GetPictureQuery } from '../api/client.generated'
import { BASE } from '../api/http'

export const coverUrl = (picture: string, query?: GetPictureQuery) => BASE + getPicturePath(picture, query)

export function Cover({ src, className, lazy }: { src: string | undefined; className?: string; lazy?: boolean }) {
  const [failed, setFailed] = useState('')
  return src && failed !== src
    ? <img className={className} src={src} alt="" loading={lazy ? 'lazy' : undefined} onError={() => setFailed(src)} />
    : <span className={(className ? className + ' ' : '') + 'mu-noart'} aria-hidden="true">♪</span>
}
