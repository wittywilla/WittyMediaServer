// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A server page shown over another (an action with as: "layer"; an Answer's go): a folder picker, a follow-up form. It
// has an address of its own, apart from the window's: going on as a layer from it stays in it, and Back closes it.
// Whatever it sets goes to the page under it.

import { useMemo, useState } from 'react'
import { t } from '../../i18n'
import { resolve, ROUTES, withQuery } from '../../sdui/routes'
import { Dialog } from '../../ui/Overlay'
import { ModuleAddress } from '../modules/ModuleAddress'
import { MORE_ROUTES } from './natives'
import ScreenPage, { type Place } from './ScreenPage'

export function Layer({ to, onClose, onSet }: { to: string; onClose: () => void; onSet: (values: Record<string, unknown>) => void }) {
  const [trail, setTrail] = useState([to])
  const [title, setTitle] = useState('')
  const here = trail[trail.length - 1]
  const [pathname, query = ''] = here.split('?')
  const search = query && '?' + query
  const at = resolve(pathname, search, [...MORE_ROUTES, ...ROUTES])
  const place = useMemo<Place>(() => ({
    pathname, search,
    change: (q) => setTrail((was) => [...was.slice(0, -1), withQuery(pathname, search, q)]),
    layer: (next) => setTrail((was) => [...was, next]),
    back: () => { if (trail.length > 1) setTrail(trail.slice(0, -1)); else onClose() },
    close: onClose, set: onSet, title: setTitle,
  }), [pathname, search, trail, onClose, onSet])
  return (
    <Dialog title={title || t('Loading')} onClose={onClose} className="sdui-layer">
      {at?.kind === 'page' && at.page ? <ScreenPage key={at.page} page={at.page} params={at.params} place={place} /> : <ModuleAddress layer={{ pathname, search, place }} />}
    </Dialog>
  )
}
