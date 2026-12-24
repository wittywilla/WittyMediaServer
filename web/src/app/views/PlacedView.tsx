// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// A module's view in a page the server draws (NativeView). One that plays something (a game, a disc, live TV) opens over
// the whole window instead, on the view's own page, which has Back, stopping and the remote (ViewRoute.tsx). Any other
// stands in the page: as tall as it asks to be, or what is left of the window until it has asked.
//
// With a remote the view is one stop of the page: OK goes into it, and a Back it has no use for comes out again, since a
// view never says that an arrow led out of it. Escape comes out of it the same way on a computer.
//
// Leaving the page asks the view first, as its own page does: a Back it uses itself (an open picture closes) stays here.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties } from 'react'
import { Navigate, useBlocker, useNavigate, type BlockerFunction } from 'react-router-dom'
import { t } from '../../i18n'
import type { ViewList } from '../api/client.generated'
import { leavesView, type Action } from '../modules/controls'
import { useViewKeys, useViewTarget } from '../modules/viewTarget'
import { useSession } from '../session'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { fillsWindow, viewPath } from './bridge'
import { useDevice } from '../../sdui/useDevice'
import { loadViews, onLimits } from './catalog'
import { openDialogs } from './open'
import { mayClose, ViewFrame, type ViewControl } from './ViewFrame'
import './views.css'

export default function PlacedView({ view: id, params, inert }: { view: string; params: Record<string, unknown>; inert: boolean }) {
  const { http } = useSession()
  const tv = useDevice().formFactor === 'tv'
  const nav = useNavigate()
  const [list, setList] = useState<ViewList | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const load = useCallback((again = false) => { setFailed(null); loadViews(http, again).then(setList, setFailed) }, [http])
  useEffect(() => load(), [load])
  useEffect(() => onLimits(setList), [])

  const dot = id.indexOf('.')
  const module = list?.modules.find((m) => m.module === id.slice(0, dot))
  const view = module?.views.find((v) => v.name === id.slice(dot + 1))
  // A page drawn again with the same words doesn't start the view over.
  const told = JSON.stringify(params)
  const opened = useMemo(() => JSON.parse(told) as Record<string, unknown>, [told])

  const over = !!module && !!view && fillsWindow(module, view)
  const placed = !!view && !over && !inert
  const control = useRef<ViewControl | null>(null)
  const [actions, setActions] = useState<Action[] | null>(null)
  const leaving = useRef(false)
  const leave = useCallback(() => {
    leaving.current = true
    if ((window.history.state?.idx ?? 0) > 0) nav(-1)
    else nav('/', { replace: true })
  }, [nav])
  // Whether the page is being left by going back: a link isn't the view's to use.
  const back = useRef(false)
  const blocker = useBlocker(useCallback<BlockerFunction>(({ currentLocation, nextLocation, historyAction }) => {
    back.current = historyAction === 'POP'
    return placed && !leaving.current && !!control.current && leavesView(currentLocation, nextLocation)
  }, [placed]))
  const asking = useRef(false)
  useEffect(() => {
    if (blocker.state !== 'blocked') return
    if (asking.current) { blocker.reset(); return }
    asking.current = true
    const to = blocker.location
    void (async () => {
      const used = back.current && await (control.current?.back() ?? Promise.resolve(false))
      const go = !used && await mayClose(control, () => { leaving.current = true; nav(to.pathname + to.search + to.hash, { state: to.state }) })
      asking.current = false
      if (go) blocker.proceed()
      else blocker.reset()
    })()
  }, [blocker.state]) // eslint-disable-line react-hooks/exhaustive-deps
  const box = useRef<HTMLDivElement | null>(null)
  useViewKeys(control, () => placed && !openDialogs().length && !!box.current?.contains(document.activeElement))
  useViewTarget(placed ? module : undefined, view?.name ?? '', opened, control, leave, actions)

  // What is left of the window below the page's head, so that the view and its own scrolling fit in it.
  const [room, setRoom] = useState(0)
  useLayoutEffect(() => {
    if (!placed) return
    const measure = () => {
      if (!box.current) return
      const top = box.current.getBoundingClientRect().top + window.scrollY
      const main = box.current.closest('main')
      const below = main ? parseFloat(getComputedStyle(main).paddingBottom) || 0 : 0
      setRoom(Math.max(320, Math.floor(window.innerHeight - top - below)))
    }
    measure()
    window.addEventListener('resize', measure)
    return () => window.removeEventListener('resize', measure)
  }, [placed])

  // A television's page with nothing else on it began outside it while this was loading: it begins here.
  useEffect(() => {
    const at = document.activeElement
    if (placed && tv && (!at || at === document.body || at.closest('.mu-bar'))) box.current?.focus({ preventScroll: true })
  }, [placed]) // eslint-disable-line react-hooks/exhaustive-deps

  if (failed) return <LoadFailed what={t('This view')} why={why(failed)} retry={() => load(true)} />
  if (!list) return <Spinner />
  if (!module || !view) return <LoadFailed what={t('This view')} why={t('Something went wrong')} retry={() => load(true)} />
  if (inert) return <div className="view-placed idle muted">{view.title || view.name}</div>
  if (over) return <Navigate to={viewPath(module.module, view.name, opened)} replace />
  return (
    <div
      ref={box} className="view-placed" style={{ '--view-room': `${room}px` } as CSSProperties}
      role="group" aria-label={view.title || view.name} tabIndex={tv ? 0 : -1}
      onKeyDown={(e) => {
        if (e.target !== e.currentTarget || e.key !== 'Enter') return
        e.preventDefault()
        e.currentTarget.querySelector('iframe')?.focus()
      }}
      onClick={(e) => { if (e.target === e.currentTarget) e.currentTarget.querySelector('iframe')?.focus() }}
    >
      <ViewFrame key={list.mark + told} module={module} view={view} params={opened} placed stop={!tv} onOut={() => box.current?.focus()} onClose={leave} control={control} onControls={setActions} />
    </div>
  )
}
