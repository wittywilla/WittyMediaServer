// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { Link } from 'react-router-dom'
import notices from '../../../internal/legal/notices.json'
import { useApp } from '../state'
import { useLegalNotesShown } from '../ui/legalNotesPref'
import { toast } from '../ui'
import { t, tx } from '../i18n'

// The short legal notices, in one place. The words live in
// internal/legal/notices.json (the server gives the same words to native apps), so
// a screen only says which notice it needs. docs/LEGAL-NOTICES-CHECKLIST.md
// says which one that is:
//
//   <LegalNote kind="webResults" />

export type LegalKind = keyof typeof notices.notices

// A screen can be seen signed out (a shared link, the setup wizard), where Settings can't be opened.
export function useLegalPath(section = '') {
  const { user } = useApp()
  return (user ? '/settings/legal' : '/legal') + (section ? '#' + section : '')
}

// The first-run acknowledgement's words.
export function legalAckText() { return tx(notices.ack) }

// newTab: for screens someone shouldn't be taken away from, like the setup wizard.
export default function LegalNote({ kind, className, newTab }: { kind: LegalKind; className?: string; newTab?: boolean }) {
  const n = notices.notices[kind]
  const to = useLegalPath(n.section)
  const { user } = useApp()
  const [shown, setShown] = useLegalNotesShown()
  // Signed out (a shared link, the setup wizard) there's no account to remember a choice, so it's always spelled out.
  const choose = user ? (on: boolean) => { setShown(on).catch(() => toast(t('Could not save that'), { tone: 'danger' })) } : null
  const cls = 'legal-note' + (className ? ' ' + className : '')
  if (choose && !shown) {
    return (
      <p className={cls + ' folded'} role="note" aria-label={t('Legal notice')} data-legal={kind}>
        <button type="button" className="legal-unfold" aria-expanded={false} onClick={() => choose(true)} title={t('Show the legal notices again')}>{t('Legal notice')}</button>
      </p>
    )
  }
  return (
    <p className={cls} role="note" aria-label={t('Legal notice')} data-legal={kind}>
      {tx(n.text)}{' '}
      <Link to={to} target={newTab ? '_blank' : undefined} aria-label={newTab ? t('Read the legal notes on this (opens in a new tab)') : t('Read the legal notes on this')}>{tx(notices.linkText)}</Link>
      {choose && <>{' '}<button type="button" className="legal-fold" aria-expanded={true} onClick={() => choose(false)} aria-label={t('Hide the legal notices')} title={t('Hide the legal notices, everywhere you sign in. Settings, Appearance brings them back.')}>{t('Hide')}</button></>}
    </p>
  )
}
