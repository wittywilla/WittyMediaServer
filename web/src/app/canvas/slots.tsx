// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The canvas behind a title's or an album's page: what the server-drawn detail pages ask the app for (sdui host
// slots titleCanvas and albumCanvas).
import { useSession } from '../session'
import { CanvasVideo } from './CanvasVideo'
import { useAlbumCanvas, useCanvas } from './useCanvas'

export function TitleCanvas({ itemId }: { itemId: number | undefined }) {
  const { http } = useSession()
  const id = itemId === undefined ? null : String(itemId)
  const c = useCanvas(http, id)
  return id && c.info?.available && !c.blocked ? <CanvasVideo itemId={id} info={c.info} stamp={c.stamp} className="cv-behind" /> : null
}

export function AlbumCanvas({ trackIds }: { trackIds: number[] }) {
  const { http } = useSession()
  const c = useAlbumCanvas(http, trackIds.map(String))
  return c.itemId && c.info && !c.blocked ? <CanvasVideo itemId={c.itemId} info={c.info} className="cv-behind" /> : null
}
