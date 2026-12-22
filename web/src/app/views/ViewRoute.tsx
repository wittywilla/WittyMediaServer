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
// A player view (one that extends.players names) is asked about the player's keys: a remote's or keyboard's play,
// pause, stop, next and previous (bridge.ts: CONTROL_KEYS) go to it as `control`. When it says it didn't handle one, or
// says nothing within a second, the key goes on to the app as if it had never been held back.

import { useViewTarget } from '../modules/viewTarget'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useLocation, useNavigate, useParams } from 'react-router-dom'
import { t } from '../../i18n'
import { IconBack } from '../../icons'
import { toast } from '../../ui/Toast'
import { isBackKey } from '../../ui/spatial'
import type { ViewList } from '../api/client.generated'
import { useSession } from '../session'
import { useTitle } from '../ui/a11y'
import { LoadFailed, NotFound, Spinner } from '../ui/parts'
import { why } from '../words'
import { controlOfKey, isPlayerView, paramsFromSearch, problemOf } from './bridge'
import { loadViews, onLimits } from './catalog'
import { giveResult, OPENER, openDialogs, openViewDialog } from './open'
import { mayClose, ViewFrame, type ViewControl, handedBack } from './ViewFrame'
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

  // The entry Back takes away first.
  const ready = !!view && !!opened.params && !asDialog
  useEffect(() => {
    if (!ready) return
    leaving.current = false
    const hold = () => window.history.pushState({ ...(window.history.state ?? {}), [MARK]: true }, '')
    if (!marked(window.history.state)) hold()
    let asking = false
    const pop = async () => {
      if (leaving.current || marked(window.history.state)) return
      // Back again while the view is still asked: the entry is kept, and the first Back decides.
      if (asking) { hold(); return }
      asking = true
      const handled = await (control.current?.back() ?? Promise.resolve(false))
      // Held again while the view stops, so that another Back can't take the page from under it.
      if (!marked(window.history.state)) hold()
      const close = !handled && await mayClose(control)
      asking = false
      if (close) leave()
    }
    window.addEventListener('popstate', pop)
    return () => {
      window.removeEventListener('popstate', pop)
      // Gone some other way (a link, the view's navigate): the entry goes with it when it is still on top.
      if (!leaving.current && marked(window.history.state)) { leaving.current = true; window.history.back() }
    }
  }, [ready, key, nav, leave])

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
  // The player's keys go to a player view first.
  const isPlayer = !!module && !!view && isPlayerView(module, view.name)
  useEffect(() => {
    if (!ready || !isPlayer) return
    // Whether the view is playing, as far as its answers say: it was opened to play.
    let playing = true
    const ours = new WeakSet<Event>()
    const keys = (e: KeyboardEvent) => {
      if (ours.has(e) || handedBack.has(e) || e.defaultPrevented || openDialogs().length) return
      const asked = controlOfKey(e.key, playing)
      if (!asked) return
      e.preventDefault()
      e.stopPropagation()
      const target: EventTarget = (e.target as Node | null)?.isConnected ? e.target as EventTarget : document
      void (control.current?.control(asked) ?? Promise.resolve(false)).then((handled) => {
        if (handled === 'refused') { toast(t('This view can’t do that yet.'), { tone: 'warn' }); return }
        if (handled) {
          if (asked.action === 'play') playing = true
          else if (asked.action === 'pause' || asked.action === 'stop') playing = false
          return
        }
        // Not the view's: the same key again, for the app's own handlers, which this listener lets by.
        const again = new KeyboardEvent('keydown', {
          key: e.key, code: e.code, location: e.location, repeat: e.repeat, bubbles: true, cancelable: true, composed: true,
          altKey: e.altKey, ctrlKey: e.ctrlKey, metaKey: e.metaKey, shiftKey: e.shiftKey,
        })
        ours.add(again)
        target.dispatchEvent(again)
      })
    }
    document.addEventListener('keydown', keys, true)
    return () => document.removeEventListener('keydown', keys, true)
  }, [ready, isPlayer])

  useViewTarget(module, viewName, opened.params, control, leave)
  const close = (result: unknown) => {
    giveResult(opener, result)
    leave()
  }

  if (failed) return <LoadFailed what={t('This view')} why={why(failed)} retry={() => load(true)} />
  if (!list || asDialog) return <Spinner />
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
      {/* Opened anew once the person's limits changed (list.mark), so that the view and its module go by the new ones. */}
      <ViewFrame key={key + list.mark} module={module} view={view} params={opened.params} fill onClose={close} control={control} />
    </div>
  )
}
