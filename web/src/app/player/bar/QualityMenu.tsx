// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The quality menu: a small box over its own chip, with the film going on beside it undimmed. Auto (Recommended),
// Original, the sizes with their data rate and what an hour weighs, then Advanced… and where the choice is remembered.
import { t } from '../../../i18n'
import { IconClose } from '../../../icons'
import type { Where } from '../quality'
import { Menu } from './MoreMenu'
import type { QualityRow } from './words'

export function QualityMenu({ rows, where, onPick, onAdvanced, onClose }: {
  rows: QualityRow[]; where: Where
  onPick: (value: string) => void
  /** Opens the advanced choices (streaming on this device, limits); left out, there is no such row. */
  onAdvanced?: () => void
  onClose: (refocus: boolean) => void
}) {
  return (
    <Menu label={t('Quality')} className="pb-pop-quality" heading={false} role="dialog" onClose={onClose}>
      <div className="pb-q-head">
        <h2 className="pb-pop-h">{t('Quality')}</h2>
        <button type="button" className="pb-ibtn pb-q-close" onClick={() => onClose(true)} aria-label={t('Close quality')}><IconClose /></button>
      </div>
      <div className="pb-q-list" role="menu" aria-label={t('Quality')}>
        {rows.map((r) => (
          <button key={r.value} type="button" role="menuitemradio" aria-checked={r.on} className={'pb-item pb-q-item' + (r.on ? ' pb-active' : '')} onClick={() => onPick(r.value)}>
            <span className="pb-q-label">{r.label}{r.badge && <span className="pb-q-badge">{r.badge}</span>}</span>
            <span className="pb-item-note">{r.note}</span>
          </button>
        ))}
      </div>
      {onAdvanced && <button type="button" role="menuitem" className="pb-item pb-q-more" onClick={onAdvanced}>{t('Advanced…')}</button>}
      <p className="pb-q-small">{where === 'away' ? t('Remembered on this device away from home.') : t('Remembered on this device at home.')}</p>
    </Menu>
  )
}
