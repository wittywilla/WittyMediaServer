// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The word a title's module has for what it is, asked for only when an action is for a kind of that sort.
import { useEffect, useState } from 'react'
import { getItem, type ModuleAction } from '../api/client.generated'
import type { Http } from '../api/http'
import { wantsModuleKind, type Subject } from './actionModel.ts'

export function useModuleKind(http: Http, about: Subject, actions: ModuleAction[]): Subject {
  const [found, setFound] = useState<{ id: string; kind?: string }>({ id: '' })
  const wanted = wantsModuleKind(actions, about) ? about.id : ''
  useEffect(() => {
    if (!wanted) return
    let on = true
    getItem(http, wanted).then((i) => { if (on) setFound({ id: wanted, kind: i.moduleKind }) }, () => {})
    return () => { on = false }
  }, [http, wanted])
  return found.id === about.id && found.kind ? { ...about, moduleKind: found.kind } : about
}
