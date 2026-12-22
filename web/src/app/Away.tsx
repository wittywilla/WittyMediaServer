// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { Link } from 'react-router-dom'
import '../pages/settings/settings.css'
import { t } from '../i18n'
import { LinkButton } from '../ui/Button'
import { Approve } from './settings/YourAccount'
import { useMe, useSession } from './session'
import { useHeadingFocus, useTitle } from './ui/a11y'
import { PageHead, Section, StandaloneCard } from './ui/parts'

// Signing another device in (/away and /pair). Whoever is signed in types the code that device shows, or arrives with it
// already filled in from its QR code. Signed out, the page says how it goes.

const steps = () => [
  t('On the new device, open this server’s address and choose “Sign in with your phone”. It shows a code.'),
  t('On a device that is already signed in, open Settings, then Your account.'),
  t('Type the code under Approve a device, and check that it is the device you mean.'),
]

export function ConnectDevice() {
  const me = useMe()
  const adult = me.role === 'admin' || me.role === 'adult'
  // After the #, so that the code never reaches a server's log.
  const code = decodeURIComponent(window.location.hash.slice(1)).replace(/[^\p{L}\p{N}-]/gu, '').slice(0, 16)
  return (
    <div className="app-connect">
      <PageHead title={t('Connect a device')} desc={t('Sign in another phone, tablet, TV or computer with a code or a QR code, at home or away.')} />
      {adult ? <Approve code={code} /> : <Section><p className="set-prose">{t('Ask whoever looks after your account to connect a device.')}</p></Section>}
    </div>
  )
}

export function PublicAway() {
  const { server } = useSession()
  useTitle(t('Connect a device'))
  useHeadingFocus('away')
  return (
    <StandaloneCard server={server}>
      <h1>{t('Connect a device')}</h1>
      <ol className="app-steps">{steps().map((s) => <li key={s}>{s}</li>)}</ol>
      <div className="sa-actions"><LinkButton variant="primary" size="big" to="/">{t('Sign in')}</LinkButton></div>
      <div className="sa-links"><Link to="/help" className="sa-text-btn">{t('Help')}</Link><Link to="/legal" className="sa-text-btn">{t('Legal')}</Link></div>
    </StandaloneCard>
  )
}
