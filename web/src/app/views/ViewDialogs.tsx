// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// A module's dialog views (display: dialog), over the page the person is on, in the app's own Dialog: focus goes in and
// stays in, Escape and the browser's Back close it, and focus goes back to what opened it (a11y.tsx, backEntry.ts).
// Closing asks the view first, as Back does on a view's page; its close(result) settles openViewDialog's promise.
// Mounted once, inside the app's frame.

import type { Action } from '../modules/controls'
import { useViewKeys, useViewTarget } from '../modules/viewTarget'
import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { t } from '../../i18n'
import { toast } from '../../ui/Toast'
import { openBackEntry } from '../../ui/backEntry'
import { Dialog } from '../../ui/Overlay'
import type { ViewList } from '../api/client.generated'
import { useSession } from '../session'
import { Spinner } from '../ui/parts'
import { loadViews, onLimits } from './catalog'
import { finishDialog, onDialogs, openDialogs, type OpenDialog } from './open'
import { mayClose, ViewFrame, type ViewControl } from './ViewFrame'
import './views.css'

export function ViewDialogs() {
  const open = useSyncExternalStore(onDialogs, openDialogs, openDialogs)
  return <>{open.map((d) => <ViewDialog key={d.id} open={d} />)}</>
}

function ViewDialog({ open }: { open: OpenDialog }) {
  const { http } = useSession()
  const [list, setList] = useState<ViewList | null>(null)
  const control = useRef<ViewControl | null>(null)
  useEffect(() => {
    let gone = false
    loadViews(http).then((l) => { if (!gone) setList(l) }, () => {
      if (gone) return
      toast(t('This view can’t be opened.'), { tone: 'danger' })
      finishDialog(open.id)
    })
    return () => { gone = true }
  }, [http, open.id])
  useEffect(() => onLimits(setList), [])
  const module = list?.modules.find((m) => m.module === open.module)
  const view = module?.views.find((v) => v.name === open.view)
  useEffect(() => {
    if (!list || view) return
    toast(t('This view can’t be opened.'), { tone: 'danger' })
    finishDialog(open.id)
  }, [list, view, open.id])

  // The person asked to close it (×, Escape, a click outside, Back): the view may keep it open, as with Back on a page.
  // Resolves true when the view kept it open.
  const asking = useRef(false)
  const ask = useCallback(async () => {
    if (asking.current) return true
    asking.current = true
    const handled = await (control.current?.back() ?? Promise.resolve(false))
    const close = !handled && await mayClose(control, () => finishDialog(open.id))
    asking.current = false
    if (close) finishDialog(open.id)
    return !close
  }, [open.id])
  // One history entry while it is open, so the browser's and a phone's Back ask too; a view that keeps the dialog open
  // gets the entry again, so the next Back asks again.
  const [armed, setArmed] = useState(0)
  useEffect(() => openBackEntry(window.history, window, 'wittyViewDialog', () => {
    void ask().then((kept) => { if (kept) setArmed((n) => n + 1) })
  }), [armed, ask])

  // In a dialog only what the view itself says it takes is steered.
  const [actions, setActions] = useState<Action[] | null>(null)
  useViewTarget(actions ? module : undefined, open.view, open.params, control, () => finishDialog(open.id), actions)
  useViewKeys(control, () => !!actions && openDialogs().at(-1)?.id === open.id)

  const title = view?.title || view?.name || open.view
  return (
    <Dialog title={title} onClose={() => { void ask() }} size="wide" className="view-dialog">
      {module && view
        ? <ViewFrame key={list?.mark} module={module} view={view} params={open.params} onClose={(result) => finishDialog(open.id, result)} control={control} onControls={setActions} />
        : <Spinner />}
    </Dialog>
  )
}
