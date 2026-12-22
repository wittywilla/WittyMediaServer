// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The short legal notice a dialog needs, in the words every app shows (internal/legal/notices.json).

import { LegalFold } from '../screens/LegalFold'
import { Link } from 'react-router-dom'
import notices from '../../../../internal/legal/notices.json'
import { t, tx } from '../../i18n'

export function Note({ kind }: { kind: keyof typeof notices.notices }) {
  const n = notices.notices[kind]
  return (
    <LegalFold>
      <p className="legal-note muted" role="note" aria-label={t('Legal notice')}>
        {tx(n.text)}{' '}
        <Link to={'/settings/legal#' + n.section} target="_blank" aria-label={t('Read the legal notes on this (opens in a new tab)')}>{tx(notices.linkText)}</Link>
      </p>
    </LegalFold>
  )
}
