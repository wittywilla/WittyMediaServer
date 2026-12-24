// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { Link } from 'react-router-dom'
import './shared/settings/settings.css'
import { t } from '../i18n'
import { LinkButton } from '../ui/Button'
import { Approve, Invite } from './settings/YourAccount'
import { useMe, useSession } from './session'
import { useHeadingFocus, useTitle } from './ui/a11y'
import { PageHead, Section, StandaloneCard } from './ui/parts'

// Signing another device in (/away and /pair). Whoever is signed in types the code that device shows, or arrives with it
// already filled in from its QR code. Signed out, the page says how it goes.

const steps = () => [
  t('Sign in on a device you already use.'),
  t('Open Connect a device, and choose Make a code under Show a code.'),
  t('On the new device, open this server’s address, choose “Type a code” and type it. Or choose “Sign in with your phone” there, and approve the code it shows.'),
]

export function ConnectDevice() {
  const me = useMe()
  const adult = me.role === 'admin' || me.role === 'adult'
  // After the #, so that the code never reaches a server's log.
  const code = decodeURIComponent(window.location.hash.slice(1)).replace(/[^\p{L}\p{N}-]/gu, '').slice(0, 16)
  return (
    <div className="app-connect">
      <PageHead title={t('Connect a device')} desc={t('Sign in another phone, tablet, TV or computer with a code or a QR code, at home or away.')} />
      {adult ? (
        <>
          <div className="app-pair-cols"><Approve code={code} /><Invite /></div>
          <Section title={t('Away from home')} desc={t('Connecting from away, its QR code, and turning it on are under Away from home in the settings.')}>
            <div className="app-pad"><LinkButton size="sm" to="/settings/p2p">{t('Away from home')}</LinkButton></div>
          </Section>
        </>
      ) : <Section><p className="set-prose">{t('Ask whoever looks after your account to connect a device.')}</p></Section>}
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
