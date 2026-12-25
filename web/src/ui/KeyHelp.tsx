// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// "?" and a TV's Keys button, wherever no player has a list of its own in front.
import { lazy, Suspense, useEffect, useState } from 'react'
import { HELP_EVENT, helpTaken } from './KeyHelp.event'

const KeysDialog = lazy(() => import('./KeysDialog'))

export default function KeyHelp() {
  const [open, setOpen] = useState(false)
  useEffect(() => {
    const ask = () => { if (!helpTaken() && !document.querySelector('.pb')) setOpen(true) }
    window.addEventListener(HELP_EVENT, ask)
    return () => window.removeEventListener(HELP_EVENT, ask)
  }, [])
  return open ? <Suspense fallback={null}><KeysDialog grid={location.pathname.startsWith('/library')} onClose={() => setOpen(false)} /></Suspense> : null
}
