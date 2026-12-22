// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { Component, lazy, Suspense, useEffect, useRef, useState, type ErrorInfo, type ReactNode } from 'react'
import { BrowserRouter, useNavigate } from 'react-router-dom'
import { t } from '../i18n'
import { Button } from '../ui/Button'
import { AskHost } from '../ui/Overlay'
import { ConfirmHost } from './Confirm'
import { ToastHost } from '../ui/Toast'
import { Failed } from './api/http'
import Frame from './Frame'
import { SessionProvider, useSession } from './session'
import SignIn from './SignIn'
import { setSiteName, useDialogs, useHeadingFocus, useTitle } from './ui/a11y'
import { Spinner, StandaloneCard } from './ui/parts'
import { why } from './words'

// Only someone setting a server up for the first time needs these.
const Setup = lazy(() => import('./setup/Setup'))
const AfterUpdate = lazy(() => import('./AfterUpdate'))

// The first thing a visit sees: the server isn't known yet, or can't be reached.
function Waiting({ failed, retry }: { failed: unknown; retry: () => void }) {
  useTitle(failed ? t('Can’t reach your server.') : t('Loading'))
  useHeadingFocus(failed ? 'failed' : 'waiting', !!failed)
  // The network coming back is worth a try at once, without waiting to be asked.
  useEffect(() => {
    if (!failed) return
    window.addEventListener('online', retry)
    return () => window.removeEventListener('online', retry)
  }, [failed, retry])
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
  const { server, me } = useSession()
  const navigate = useNavigate()
  // Setup carries on after the account exists, until the person finishes or reloads: the server stops asking for it
  // the moment the account is made, and the page would otherwise change under them.
  const [setup, setSetup] = useState(server.setupRequired)
  // Whether the page came from signing in or setup: then it is the first of a new visit to the app, and takes the focus.
  const arrived = useRef(false)
  if (setup || !me) arrived.current = true
  setSiteName(server.name)
  // After an update nobody else gets in until an administrator has seen to the modules, so that comes first for them.
  const held = !!server.afterUpdate
  const first = held && me?.role === 'admin'
  useEffect(() => { if (first) navigate('/page/admin%2Fafter-update', { replace: true }) }, [first, navigate])
  if (setup) {
    return (
      <Suspense fallback={<StandaloneCard server={server}><Spinner /></StandaloneCard>}>
        <Setup onFinish={() => { setSetup(false); navigate('/', { replace: true }) }} />
      </Suspense>
    )
  }
  if (me && held && me.role !== 'admin') {
    return <Suspense fallback={<StandaloneCard server={server}><Spinner /></StandaloneCard>}><AfterUpdate /></Suspense>
  }
  return me ? <Frame arrived={arrived.current} /> : <SignIn />
}

// A page that fails to draw says so in the app's own words, and offers a fresh start.
class Boundary extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false }
  static getDerivedStateFromError() { return { failed: true } }
  componentDidCatch(error: Error, info: ErrorInfo) { console.error(error, info.componentStack) }
  render() {
    if (!this.state.failed) return this.props.children
    return (
      <StandaloneCard>
        <h1>{t('Something went wrong')}</h1>
        <div className="sa-actions"><Button variant="primary" size="big" onClick={() => window.location.reload()}>{t('Try again')}</Button></div>
      </StandaloneCard>
    )
  }
}

export default function App() {
  useDialogs()
  return (
    <Boundary>
      <BrowserRouter>
        <SessionProvider waiting={(failed, retry) => <Waiting failed={failed} retry={retry} />}>
          <Root />
          <ConfirmHost />
        </SessionProvider>
        <ToastHost />
        <AskHost />
      </BrowserRouter>
    </Boundary>
  )
}
