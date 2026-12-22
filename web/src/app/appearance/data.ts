// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the Look and Theme sections both read: the looks and their wireframes, the themes, and the theme in force.

import { useEffect, useState } from 'react'
import type { WireMap } from '../../ui/layoutSpecs'
import { getLook, getTheme, listLooks, listThemes } from '../api/client.generated'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { useSession } from '../session'
import type { Resolved } from './apply'

export function useLooks(formFactor: string) {
  const { http } = useSession()
  const all = useReload(async () => {
    const [looks, themes, theme] = await Promise.all([
      listLooks(http),
      listThemes(http),
      getTheme(http, { formFactor }).then((r) => r.json() as Promise<Resolved>),
    ])
    return { looks, themes: themes.themes, theme }
  })
  useChanges(['me', 'server'], all.reload)
  return all
}

/** Each look's wireframe, read once. One that can't be read is drawn as the plain layout. */
export function useWires(ids: string[]): Record<string, WireMap> {
  const { http } = useSession()
  const [wires, setWires] = useState<Record<string, WireMap>>({})
  const key = ids.join(',')
  useEffect(() => {
    let live = true
    for (const id of key ? key.split(',') : []) {
      getLook(http, id).then((r) => r.json()).then((v: { wire?: WireMap }) => { if (live && v.wire) setWires((w) => ({ ...w, [id]: v.wire! })) }, () => undefined)
    }
    return () => { live = false }
  }, [http, key])
  return wires
}
