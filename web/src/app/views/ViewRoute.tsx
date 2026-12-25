// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// /views/:module/:view: a module's view over the whole window, with a bar holding Back and its name. Its params are in
// the address (bridge.ts: viewPath). Focus goes into the frame, so a remote or a keyboard drives the view at once.
//
// Back asks the view first, however it comes: the bar's Back, Escape or a remote's Back key outside the frame, the
// browser's Back and a phone's gesture. One history entry of its own is held while the view is open (as backEntry.ts
// does for what is over a page); when Back takes it away, the view has a second to say it handled it, and the entry is
// put back, or the app goes back itself.
//
// A link or the view's own navigate that leads away asks it to stop first, as Back and closing do.
//
// The player's keys and a remote go to the view first, as far as it takes them (modules/viewTarget.ts).

import { ReadAloudButton } from '../read/ReadAloud'
import { leavesView, type Action } from '../modules/controls'
import { useViewKeys, useViewTarget } from '../modules/viewTarget'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useBlocker, useLocation, useNavigate, useParams, type BlockerFunction } from 'react-router-dom'
import { t } from '../../i18n'
import { IconBack } from '../../icons'
import { isBackKey } from '../../ui/spatial'
import type { ViewList } from '../api/client.generated'
import { useSession } from '../session'
import { useTitle } from '../ui/a11y'
import { LoadFailed, NotFound, Spinner } from '../ui/parts'
import { why } from '../words'
import { paramsFromSearch, problemOf } from './bridge'
import { loadViews, onLimits } from './catalog'
import { giveResult, OPENER, openDialogs, openViewDialog } from './open'
import { mayClose, ViewFrame, type ViewControl } from './ViewFrame'
import './views.css'

const MARK = 'wittyView'
const marked = (state: unknown) => !!state && typeof state === 'object' && (state as Record<string, unknown>)[MARK] === true

export default function ViewRoute() {
  const { module: moduleId = '', view: viewName = '' } = useParams()
  const { search, state, key } = useLocation()
  const { http } = useSession()
  const nav = useNavigate()
  const [list, setList] = useState<ViewList | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const control = useRef<ViewControl | null>(null)
  const opener = (state as Record<string, unknown> | null)?.[OPENER]

  const load = useCallback((again = false) => {
    setFailed(null)
    loadViews(http, again).then(setList, setFailed)
  }, [http])
  useEffect(() => load(), [load])
  useEffect(() => onLimits(setList), [])

  const module = list?.modules.find((m) => m.module === moduleId)
  const view = module?.views.find((v) => v.name === viewName)
  const opened = useMemo(() => {
    try { return { params: paramsFromSearch(search), problem: undefined } } catch (e) { return { params: undefined, problem: problemOf(e) } }
  }, [search])
  useTitle(view?.title || viewName)

  // Leaves the view: back to where the person came from when that is inside the app, else home.
  const leaving = useRef(false)
  const leave = useCallback(() => {
    if (leaving.current) return
    leaving.current = true
    const steps = marked(window.history.state) ? 2 : 1
    if ((window.history.state?.idx ?? 0) > 0) window.history.go(-steps)
    else nav('/', { replace: true })
  }, [nav])

  // A dialog view reached by its address from inside the app, such as a title page's button, opens over that page
  // instead: back there, then the dialog. Opened some other way (a link typed or reloaded), it is a page.
  const asDialog = view?.display === 'dialog' && !!opened.params && typeof opener !== 'string' && (window.history.state?.idx ?? 0) > 0
  const dialogued = useRef('')
  useEffect(() => {
    const params = opened.params
    if (!asDialog || !params || dialogued.current === key) return
    dialogued.current = key
    window.addEventListener('popstate', () => { void openViewDialog(moduleId, viewName, params) }, { once: true })
    window.history.go(-1)
  }, [asDialog, key, moduleId, viewName, opened])

  const [actions, setActions] = useState<Action[] | null>(null)
  // One question at a time, however the person tries to leave; `away` while a navigation elsewhere is held.
  const asking = useRef(false)
  const away = useRef(false)

  // The entry Back takes away first.
  const ready = !!view && !!opened.params && !asDialog
  useEffect(() => {
    if (!ready) return
    leaving.current = false
    const hold = () => window.history.pushState({ ...(window.history.state ?? {}), [MARK]: true }, '')
    if (!marked(window.history.state)) hold()
    const at = window.location.pathname
    const pop = async () => {
      // Another address is the blocker's, below.
      if (leaving.current || away.current || window.location.pathname !== at || marked(window.history.state)) return
      // Back again while the view is still asked: the entry is kept, and the first Back decides.
      if (asking.current) { hold(); return }
      asking.current = true
      const handled = await (control.current?.back() ?? Promise.resolve(false))
      // Held again while the view stops, so that another Back can't take the page from under it.
      if (!marked(window.history.state)) hold()
      const close = !handled && await mayClose(control, leave)
      asking.current = false
      if (close) leave()
    }
    window.addEventListener('popstate', pop)
    return () => {
      window.removeEventListener('popstate', pop)
      // Gone some other way (a link, the view's navigate): the entry goes with it when it is still on top.
      if (!leaving.current && marked(window.history.state)) { leaving.current = true; window.history.back() }
    }
  }, [ready, key, nav, leave])

  // A link away, the view's navigate, or a Back that goes further than this view: it stops first.
  const blocker = useBlocker(useCallback<BlockerFunction>(({ currentLocation, nextLocation }) => {
    const held = ready && !leaving.current && leavesView(currentLocation, nextLocation)
    if (held) away.current = true
    return held
  }, [ready]))
  useEffect(() => {
    if (blocker.state !== 'blocked') return
    const to = blocker.location
    const stay = () => { away.current = false; blocker.reset() }
    if (asking.current) { stay(); return }
    asking.current = true
    void mayClose(control, () => { leaving.current = true; nav(to.pathname + to.search + to.hash, { state: to.state }) }).then((yes) => {
      asking.current = false
      if (!yes) { stay(); return }
      leaving.current = true
      away.current = false
      blocker.proceed()
    })
  }, [blocker.state]) // eslint-disable-line react-hooks/exhaustive-deps

  // Whoever opened it hears nothing more: it went without giving anything.
  useEffect(() => () => giveResult(opener, undefined), [opener])

  const back = () => window.history.back()
  // Escape or a remote's Back key while focus is outside the frame (on the bar); inside it, the keys are the view's.
  useEffect(() => {
    if (!ready) return
    const keys = (e: KeyboardEvent) => {
      if (e.defaultPrevented || !(e.key === 'Escape' || isBackKey(e))) return
      // A dialog over the view closes first (a11y.tsx and ViewDialogs.tsx).
      if (openDialogs().length || (e.target as Element | null)?.closest?.('[role=dialog], [role=alertdialog]')) return
      // First, and only here: the app's own Back keys (TV mode) would go back a second time.
      e.preventDefault()
      e.stopPropagation()
      window.history.back()
    }
    document.addEventListener('keydown', keys, true)
    return () => document.removeEventListener('keydown', keys, true)
  }, [ready])
  useViewKeys(control, () => ready && !openDialogs().length)
  useViewTarget(module, viewName, opened.params, control, leave, actions)
  const close = (result: unknown) => {
    giveResult(opener, result)
    leave()
  }

  if (failed) return <LoadFailed what={t('This view')} why={why(failed)} retry={() => load(true)} />
  if (!list || asDialog) return <Spinner />
  if (!module || !view) return <NotFound />
  if (!opened.params) return <LoadFailed what={t('This view')} why={opened.problem?.detail ?? opened.problem?.title ?? t('Something went wrong')} />
  const title = view.title || view.name
  const book = module.readers.some((r) => r.view === view.name) && typeof opened.params.item === 'string' ? opened.params.item : ''
  // The whole window is for a world, a book, a player, and a view that asks for it. Any other keeps the app's own bar
  // above it, as the guide does.
  const whole = !!book || view.display === 'full' || module.players.some((p) => p.view === view.name)
  return (
    <div className={'view-page' + (view.name === 'world' ? ' own' : whole ? '' : ' under')}>
      <div className="view-bar">
        <button type="button" className="btn ghost sm" onClick={back}><IconBack />{t('Back')}</button>
        <h1 className="view-title" tabIndex={-1}>{title}</h1>
        <span className="view-from muted">{module.name || module.module}</span>
        {/* A book in a module's reader can be read aloud: the pages are turned by asking the view to go there. */}
        {book && <ReadAloudButton item={book} turnTo={(ms) => void control.current?.control({ action: 'seek', value: ms / 1000 })} />}
      </div>
      {/* Opened anew once the person's limits changed (list.mark), so that the view and its module go by the new ones. */}
      <ViewFrame key={key + list.mark} module={module} view={view} params={opened.params} fill onClose={close} control={control} onControls={setActions} />
    </div>
  )
}
