// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useRef, useState } from 'react'
import { serverBase } from '../api'
import { useApp } from '../state'
import { t } from '../i18n'
import { StandaloneCard } from './StandaloneCard'
import { useSignOut } from '../shell/Account'

const EVERY = 15

// What everyone but an administrator sees while post-update setup waits (the server answers 503
// post_update_required): the server was just updated, and an admin has to finish setting it up. It asks the server
// every 15 seconds and, once it's done, carries on where the person was. There's no way to dismiss it; signing out
// is there for someone else, an administrator, to sign in on this device. Check again comes first, so that across the
// room the remote starts on it: its first OK asks the server, rather than signing out.
export default function PostUpdateWait() {
  const { brandName, postUpdateServer } = useApp()
  const [checking, setChecking] = useState(false)
  const signOut = useSignOut()
  const lookNow = useRef<() => Promise<void>>(async () => {})
  useEffect(() => {
    let gone = false
    const look = lookNow.current = async () => {
      setChecking(true)
      try {
        const r = await fetch(serverBase() + '/api/capabilities', { cache: 'no-store', credentials: 'same-origin' })
        const c = await r.json() as { setupState?: string }
        if (!gone && c.setupState === 'done') { location.reload(); return }
      } catch { /* not there for a moment, as during a restart: ask again */ }
      if (!gone) setChecking(false)
    }
    const id = setInterval(() => void look(), EVERY * 1000)
    return () => { gone = true; clearInterval(id) }
  }, [])
  const name = postUpdateServer || brandName || t('This server')
  return (
    <StandaloneCard page label={t('{server} was just updated', { server: name })}>
      <h1>{t('{server} was just updated', { server: name })}</h1>
      <p className="sa-lead">{t('An admin needs to finish setting it up before you can use it. This page will carry on by itself once they have.')}</p>
      <button type="button" className="btn primary" aria-busy={checking} onClick={() => void lookNow.current()}>{t('Check again')}</button>
      <button type="button" className="sa-text-btn" onClick={() => void signOut()}>{t('Sign in as someone else')}</button>
      <p className="sa-foot" aria-live="polite">{checking ? t('Checking…') : t('Checks again every {seconds} seconds', { seconds: EVERY })}</p>
    </StandaloneCard>
  )
}
