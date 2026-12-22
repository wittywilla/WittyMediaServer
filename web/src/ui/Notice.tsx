// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import type { ReactNode } from 'react'

// A message that stays on the page until it no longer applies.
export function Notice({ tone = 'info', title, children, action }: { tone?: 'info' | 'ok' | 'warn' | 'danger'; title?: ReactNode; children?: ReactNode; action?: ReactNode }) {
  return (
    <div className={'ui-notice ' + tone} role={tone === 'danger' ? 'alert' : 'status'}>
      <div className="ui-notice-text">{title && <strong>{title}</strong>}{children}</div>
      {action}
    </div>
  )
}
