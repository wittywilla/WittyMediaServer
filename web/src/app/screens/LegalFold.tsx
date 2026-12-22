// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A legal notice shown in full, or folded to a small "Legal notice" button that opens it, as the profile chose
// (preferences: legalNotes).
import { useId, useState, type ReactNode } from 'react'
import { t } from '../../i18n'
import { useUserPref } from '../../ui/userPrefs'
import { Button } from '../../ui/Button'

export function LegalFold({ children }: { children: ReactNode }) {
  const [shown] = useUserPref('legalNotes', true)
  const [open, setOpen] = useState(false)
  const id = useId()
  if (shown) return <>{children}</>
  return (
    <div>
      <Button size="sm" variant="ghost" aria-expanded={open} aria-controls={id} onClick={() => setOpen(!open)}>{t('Legal notice')}</Button>
      <div id={id} hidden={!open}>{children}</div>
    </div>
  )
}
