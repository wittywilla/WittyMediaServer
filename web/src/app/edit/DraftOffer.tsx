// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { date, t } from '../../i18n'
import { Button } from '../../ui/Button'

/** An edit left half done: go on with it, or start from what is saved. */
export function DraftOffer({ at, goOn, startOver }: { at: number; goOn: () => void; startOver: () => void }) {
  return (
    <div className="draft-offer" role="status">
      <p>{t('You left this half done on {time}. Nothing of it was lost.', { time: date(new Date(at).toISOString(), { dateStyle: 'medium', timeStyle: 'short' }) })}</p>
      <div className="draft-offer-do">
        <Button variant="primary" onClick={goOn}>{t('Go on where you left off')}</Button>
        <Button onClick={startOver}>{t('Start from what is saved')}</Button>
      </div>
    </div>
  )
}
