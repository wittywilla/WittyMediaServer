// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What a fix on a library health row sends, with nothing drawn. Forgetting fails closed: only a title or a show, by id.
import type { HealthFix, HealthRow } from '../../api/client.generated'

/** The body of a fix the health route does itself, or null when this row can't be fixed that way. */
export function fixBody(fix: string, row: Pick<HealthRow, 'key' | 'target' | 'id' | 'members' | 'fixes'>): HealthFix | null {
  if (!row.fixes.includes(fix)) return null
  switch (fix) {
    case 'forget': return row.id && (row.target === 'item' || row.target === 'show') ? { action: 'forget', target: row.target, id: row.id } : null
    case 'probe': return row.id ? { action: 'probe', id: row.id } : null
    case 'versions': return row.members.length >= 2 && row.members.length <= 20 ? { action: 'versions', ids: row.members.map((m) => m.id) } : null
    case 'allow': return row.id ? { action: 'allow', id: row.id } : null
    case 'setaside': return row.key ? { action: 'setaside', key: row.key } : null
    default: return null
  }
}
