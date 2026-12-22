// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// All there is for someone the server holds back: setting up two-step sign-in, or, where it can't be set up away from
// home, being told so. The server refuses everything else, so nothing else of the app is drawn.
import { useState } from 'react'
import { t } from '../i18n'
import { Button } from '../ui/Button'
import { toast } from '../ui/Toast'
import { startTwoFactor, type TwoFactorSetup } from './api/client.generated'
import type { Held } from './api/http'
import { useMe, useSession } from './session'
import { CodesDialog, SetUpDialog } from './settings/YourAccount'
import { useHeadingFocus, useTitle } from './ui/a11y'
import { StandaloneCard } from './ui/parts'
import { why as said } from './words'

export default function TwoFactorGate({ why }: { why: Held }) {
  const { http, server, refresh, signOut } = useSession()
  const me = useMe()
  const [setup, setSetup] = useState<TwoFactorSetup | null>(null)
  const [codes, setCodes] = useState<string[] | null>(null)
  const [busy, setBusy] = useState<'' | 'start' | 'out'>('')
  const [failure, setFailure] = useState('')
  const title = why === 'setup' ? t('Set up two-step sign-in') : t('Only at home')
  useTitle(title)
  useHeadingFocus(why, true)
  const start = async () => {
    if (busy) return
    setBusy('start'); setFailure('')
    // Asks for the password again first, by itself.
    try { setSetup(await startTwoFactor(http)) } catch (e) { setFailure(said(e)) } finally { setBusy('') }
  }
  const out = async () => {
    if (busy) return
    setBusy('out'); setFailure('')
    try { await signOut() } catch (e) { setFailure(said(e)) } finally { setBusy('') }
  }
  // The server is read again only once the codes are put away: reading it lets the app in, and the codes are shown once.
  const done = () => { setCodes(null); refresh().catch((e) => toast(said(e), { tone: 'danger' })) }
  return (
    <StandaloneCard server={server}>
      <h1>{title}</h1>
      <p className="sa-lead">{t('Signed in as {name}.', { name: me.displayName || me.name })}</p>
      {why === 'setup' ? (
        <>
          <p className="sa-lead">{t('This server asks your account for two-step sign-in: a code from an authenticator app on your phone, as well as your password. Nothing else here can be used until it is set up.')}</p>
          <div className="sa-actions"><Button variant="primary" size="big" busy={busy === 'start'} onClick={() => void start()}>{t('Set it up')}</Button></div>
        </>
      ) : (
        <p className="sa-lead">{t('Away from home this server asks for two-step sign-in, which this account can’t use from here. It works on the home network. Ask an administrator of the server if you need it elsewhere.')}</p>
      )}
      {failure && <p className="error" role="alert">{failure}</p>}
      <div className="sa-links"><button type="button" className="sa-text-btn" disabled={!!busy} onClick={() => void out()}>{t('Sign out')}</button></div>
      {setup && <SetUpDialog setup={setup} close={() => setSetup(null)} done={(c) => { setSetup(null); setCodes(c) }} />}
      {codes && <CodesDialog codes={codes} close={done} />}
    </StandaloneCard>
  )
}
