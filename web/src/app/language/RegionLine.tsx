// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { t, useRegion } from '../../i18n'
import { regionChoice } from '../../i18n/formats'
import { Button } from '../../ui/Button'
import { Dialog } from '../../ui/Overlay'
import { RegionExample, RegionForm } from './RegionForm'

/** One line under the languages: how dates and the rest are written, with a live example, and Change. */
export default function RegionLine() {
  useRegion()
  const [open, setOpen] = useState(false)
  return (
    <div className="region-line">
      <p><b>{regionChoice().match ? t('Match this device') : t('Your own choices')}</b><RegionExample /></p>
      <Button size="sm" aria-haspopup="dialog" onClick={() => setOpen(true)}>{t('Change')}</Button>
      {open && (
        <Dialog title={t('Dates, times and numbers')} onClose={() => setOpen(false)}>
          <RegionForm />
          <div className="actions app-actions"><Button variant="primary" onClick={() => setOpen(false)}>{t('Done')}</Button></div>
        </Dialog>
      )}
    </div>
  )
}
