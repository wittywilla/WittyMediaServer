// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { lazy, Suspense, useEffect, useRef, useState } from 'react'
import { createBrowserRouter, RouterProvider, useLocation, useNavigate } from 'react-router-dom'
import { t } from '../i18n'
import { Button } from '../ui/Button'
import { AskHost } from '../ui/Overlay'
import { getFirstRun } from './api/client.generated'
import { ConfirmHost } from './Confirm'
import { ErrorBoundary } from './report/ErrorBoundary'
import { Reporting } from './report/Reporting'
import KeyHelp from '../ui/KeyHelp'
import { ToastHost } from '../ui/Toast'
import { Failed } from './api/http'
import Frame from './Frame'
import { keptHere } from './kept/flag'
import { setupLeft } from './setup/left'
import { SessionProvider, useSession } from './session'
import SignIn from './SignIn'
import { setSiteName, useDialogs, useHeadingFocus, useTitle } from './ui/a11y'
import { secretIn } from './share/links'
import { Spinner, StandaloneCard } from './ui/parts'
import { why } from './words'

// Only someone setting a server up for the first time needs these.
const Setup = lazy(() => import('./setup/Setup'))
const AfterUpdate = lazy(() => import('./AfterUpdate'))
// The guides, for anyone: signed in or not, set up or not.
const PublicLegal = lazy(() => import('./Legal').then((m) => ({ default: m.PublicLegal })))
const PublicAway = lazy(() => import('./Away').then((m) => ({ default: m.PublicAway })))
// Only for someone the server holds back until two-step sign-in is seen to.
const TwoFactorGate = lazy(() => import('./TwoFactorGate'))
const PublicHelp = lazy(() => import('./help/Help').then((m) => ({ default: m.PublicHelp })))
// What a share link opens, for whoever has it.
const SharedPage = lazy(() => import('./share/SharedPage'))

// With titles kept on this device: what there is to watch while the server can't be reached.
const Unreachable = lazy(() => import('./kept/Unreachable'))
const SLOW_MS = 6000

// The first thing a visit sees: the server isn't known yet, or can't be reached.
function Waiting({ failed, retry }: { failed: unknown; retry: () => void }) {
  // A network that answers nothing, as on a train, says no more than none.
  const [slow, setSlow] = useState(false)
  useEffect(() => { const timer = window.setTimeout(() => setSlow(true), SLOW_MS); return () => window.clearTimeout(timer) }, [])
  // A gateway in front of a server that is off answers in its place (502 to 504).
  const kept = (failed ? failed instanceof Failed && (failed.code === 'unreachable' || (failed.status >= 502 && failed.status <= 504)) : slow) && keptHere()
  useTitle(failed ? t('Can’t reach your server.') : t('Loading'))
  useHeadingFocus(failed ? 'failed' : 'waiting', !!failed)
  // The network coming back is worth a try at once, without waiting to be asked.
  // It is also asked again every five seconds: a server that is starting again comes back by itself. Quietly, so what is
  // on the page stays until there is an answer.
  useEffect(() => {
    if (!failed || kept) return
    const timer = window.setTimeout(retry, 5000)
    window.addEventListener('online', retry)
    return () => { window.clearTimeout(timer); window.removeEventListener('online', retry) }
  }, [failed, kept, retry])
  if (kept) return <Suspense fallback={null}><Unreachable retry={retry} /></Suspense>
  if (!failed) return <StandaloneCard><h1 className="sr-only">{t('Loading')}</h1><Spinner /></StandaloneCard>
  const unreachable = failed instanceof Failed && failed.code === 'unreachable'
  return (
    <StandaloneCard>
      <h1>{unreachable ? t('Can’t reach your server.') : t('Something went wrong')}</h1>
      {!unreachable && <p className="sa-lead" role="alert">{why(failed)}</p>}
      <div className="sa-actions"><Button variant="primary" size="big" onClick={retry}>{t('Try again')}</Button></div>
    </StandaloneCard>
  )
}

// Where the person is, once the server is known.
function Root() {
  const { server, me, held: kept, http } = useSession()
  const navigate = useNavigate()
  const { pathname } = useLocation()
  // Setup carries on after the account exists, until the person finishes, also when the page is loaded again: the server stops asking for it
  // the moment the account is made, and the page would otherwise change under them.
  const [setup, setSetup] = useState(server.setupRequired || (me?.role === 'admin' && !!setupLeft()))
  // Setup that was left unfinished opens again for an administrator in any browser, not only the one that began it.
  useEffect(() => {
    if (me?.role !== 'admin') return
    getFirstRun(http).then((r) => { if (!r.complete) setSetup(true) }, () => {})
  }, [http, me?.id, me?.role])
  // Whether the page came from signing in or setup: then it is the first of a new visit to the app, and takes the focus.
  const arrived = useRef(false)
  if (setup || !me) arrived.current = true
  setSiteName(server.name)
  // After an update nobody else gets in until an administrator has seen to the modules, so that comes first for them.
  const held = !!server.afterUpdate
  const first = held && me?.role === 'admin'
  useEffect(() => { if (first) navigate('/page/admin%2Fafter-update', { replace: true }) }, [first, navigate])
  const secret = secretIn(pathname)
  if (secret) return <Suspense fallback={<StandaloneCard server={server}><Spinner /></StandaloneCard>}><SharedPage key={secret} secret={secret} /></Suspense>
  // Before setup, updates and every page: nothing else is usable until the server lets them on.
  if (me && kept) return <Suspense fallback={<StandaloneCard server={server}><Spinner /></StandaloneCard>}><TwoFactorGate why={kept} /></Suspense>
  if ((setup || !me) && /^\/help(\/|$)/.test(pathname)) return <Suspense fallback={<StandaloneCard server={server}><Spinner /></StandaloneCard>}><PublicHelp /></Suspense>
  if ((setup || !me) && /^\/legal\/?$/.test(pathname)) return <Suspense fallback={<StandaloneCard server={server}><Spinner /></StandaloneCard>}><PublicLegal /></Suspense>
  if (!setup && !me && /^\/away\/?$/.test(pathname)) return <Suspense fallback={<StandaloneCard server={server}><Spinner /></StandaloneCard>}><PublicAway /></Suspense>
  if (setup) {
    return (
      <Suspense fallback={<StandaloneCard server={server}><Spinner /></StandaloneCard>}>
        <Setup onFinish={(to = '/') => { setSetup(false); navigate(to, { replace: true }) }} />
      </Suspense>
    )
  }
  if (me && held && me.role !== 'admin') {
    return <Suspense fallback={<StandaloneCard server={server}><Spinner /></StandaloneCard>}><AfterUpdate /></Suspense>
  }
  return me ? <Frame arrived={arrived.current} /> : <SignIn />
}

// The whole app is one route, with its own Routes inside (Frame.tsx). A data router, because only that one can hold a
// navigation back (a module's view stops before it is left). The boundary is inside it too: the router would otherwise
// catch what a page throws.
function Shell() {
  return (
    <ErrorBoundary>
      <SessionProvider waiting={(failed, retry) => <Waiting failed={failed} retry={retry} />}>
        <Root />
        <ConfirmHost />
        <Reporting />
      </SessionProvider>
      <ToastHost />
      <KeyHelp />
      <AskHost />
    </ErrorBoundary>
  )
}

export default function App() {
  useDialogs()
  const [router] = useState(() => createBrowserRouter([{ path: '*', element: <Shell /> }]))
  return (
    <ErrorBoundary>
      <RouterProvider router={router} />
    </ErrorBoundary>
  )
}
