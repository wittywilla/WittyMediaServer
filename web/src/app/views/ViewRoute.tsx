// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// /views/:module/:view: a module's view over the whole window, with a bar holding Back and its name. Its params are in
// the address (bridge.ts: viewPath). Focus goes into the frame, so a remote or a keyboard drives the view at once.
//
// Back asks the view first, however it comes: the bar's Back, Escape or a remote's Back key outside the frame, the
// browser's Back and a phone's gesture. One history entry of its own is held while the view is open (as backEntry.ts
// does for what is over a page); when Back takes it away, the view has a second to say it handled it, and the entry is
// put back, or the app goes back itself.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useLocation, useNavigate, useParams } from 'react-router-dom'
import { t } from '../../i18n'
import { IconBack } from '../../icons'
import { isBackKey } from '../../ui/spatial'
import type { ViewList } from '../api/client.generated'
import { useSession } from '../session'
import { useTitle } from '../ui/a11y'
import { LoadFailed, NotFound, Spinner } from '../ui/parts'
import { why } from '../words'
import { paramsFromSearch, problemOf } from './bridge'
import { loadViews } from './catalog'
import { giveResult, OPENER } from './open'
import { ViewFrame, type ViewControl } from './ViewFrame'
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

  // The entry Back takes away first.
  const ready = !!view && !!opened.params
  useEffect(() => {
    if (!ready) return
    leaving.current = false
    const hold = () => window.history.pushState({ ...(window.history.state ?? {}), [MARK]: true }, '')
    if (!marked(window.history.state)) hold()
    let asking = false
    const pop = async () => {
      if (leaving.current || asking || marked(window.history.state)) return
      asking = true
      const handled = await (control.current?.back() ?? Promise.resolve(false))
      asking = false
      if (handled) { hold(); return }
      leaving.current = true
      if ((window.history.state?.idx ?? 0) > 0) nav(-1)
      else nav('/', { replace: true })
    }
    window.addEventListener('popstate', pop)
    return () => {
      window.removeEventListener('popstate', pop)
      // Gone some other way (a link, the view's navigate): the entry goes with it when it is still on top.
      if (!leaving.current && marked(window.history.state)) { leaving.current = true; window.history.back() }
    }
  }, [ready, key, nav])

  // Whoever opened it hears nothing more: it went without giving anything.
  useEffect(() => () => giveResult(opener, undefined), [opener])

  const back = () => window.history.back()
  // Escape or a remote's Back key while focus is outside the frame (on the bar); inside it, the keys are the view's.
  useEffect(() => {
    if (!ready) return
    const keys = (e: KeyboardEvent) => {
      if (e.defaultPrevented || !(e.key === 'Escape' || isBackKey(e))) return
      // First, and only here: the app's own Back keys (TV mode) would go back a second time.
      e.preventDefault()
      e.stopPropagation()
      window.history.back()
    }
    document.addEventListener('keydown', keys, true)
    return () => document.removeEventListener('keydown', keys, true)
  }, [ready])
  const close = (result: unknown) => {
    giveResult(opener, result)
    leave()
  }

  if (failed) return <LoadFailed what={t('This view')} why={why(failed)} retry={() => load(true)} />
  if (!list) return <Spinner />
  if (!module || !view) return <NotFound />
  if (!opened.params) return <LoadFailed what={t('This view')} why={opened.problem?.detail ?? opened.problem?.title ?? t('Something went wrong')} />
  const title = view.title || view.name
  return (
    <div className="view-page">
      <div className="view-bar">
        <button type="button" className="btn ghost sm" onClick={back}><IconBack />{t('Back')}</button>
        <h1 className="view-title" tabIndex={-1}>{title}</h1>
        <span className="view-from muted">{module.name || module.module}</span>
      </div>
      <ViewFrame key={key} module={module} view={view} params={opened.params} fill onClose={close} control={control} />
    </div>
  )
}
