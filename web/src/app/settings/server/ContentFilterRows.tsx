// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { t } from '../../../i18n'
import { Select } from '../../../ui/Field'
import type { ContentFilters, ContentFiltersChange } from '../../api/client.generated'
import { Row } from '../../ui/parts'
import { CATEGORIES } from './skip.fields'

/** One row for each kind of content: what to do, and from how strong a mark. */
export function ContentFilterRows({ value, change }: { value: ContentFilters; change: (c: ContentFiltersChange) => void }) {
  const acts = [{ value: 'off', label: t('Off') }, { value: 'warn', label: t('Warn') }, { value: 'mute', label: t('Mute') }, { value: 'skip', label: t('Skip') }]
  const strengths = [{ value: '1', label: t('Mild and stronger') }, { value: '2', label: t('Moderate and stronger') }, { value: '3', label: t('Strong only') }]
  return CATEGORIES.map((c) => (
    <div key={c.key} id={c.id} className="sf-field">
      <Row label={c.title()}>
        <Select aria-label={c.title()} value={value[c.key].action} options={acts} onChange={(e) => change({ [c.key]: { action: e.target.value } })} />
        <Select aria-label={t('{name}: how strong', { name: c.title() })} value={String(value[c.key].from)} options={strengths} disabled={value[c.key].action === 'off'} onChange={(e) => change({ [c.key]: { from: Number(e.target.value) } })} />
      </Row>
    </div>
  ))
}
