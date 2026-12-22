// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What a match or a refresh would change, field by field, each with a tick to take it or keep what is there.

import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import type { MatchPreview } from '../api/client.generated'
import { picture } from './common'
import { isArtField } from './rules.ts'

export function PreviewTable({ preview, picked, setPicked, apply, applyLabel, back, busy }: {
  preview: MatchPreview; picked: Set<string>; setPicked: (s: Set<string>) => void
  apply?: () => void; applyLabel: string; back: () => void; busy: boolean
}) {
  const toggle = (f: string) => { const n = new Set(picked); if (n.has(f)) n.delete(f); else n.add(f); setPicked(n) }
  const shown = (field: string, v: string) => (!v ? <span className="muted">{t('Empty')}</span>
    : isArtField(field) ? <img className="te-thumb" src={picture(v)} alt="" loading="lazy" /> : <bdi>{v.replace(/\|/g, ', ')}</bdi>)
  return (
    <div className="te-stack">
      <p role="status"><b><bdi>{preview.title}</bdi></b> <span className="muted">{t('From {source}', { source: preview.sourceLabel })}</span></p>
      {preview.changes.length === 0 ? <p className="muted">{t('Nothing would change: everything already says what this says.')}</p> : (
        <ul className="te-list te-pick">
          {preview.changes.map((c) => (
            <li key={c.field}>
              <label className="te-grow">
                <input type="checkbox" disabled={c.locked} checked={picked.has(c.field)} onChange={() => toggle(c.field)} /> <b>{c.label}</b>
                {c.locked && <span className="muted"> {t('Locked')}</span>}
                <span className="te-row"><span><span className="sr-only">{t('Now:')} </span>{shown(c.field, c.current)}</span><span aria-hidden="true">→</span><span><span className="sr-only">{t('New:')} </span>{shown(c.field, c.incoming)}</span></span>
                {c.note && <span className="muted">{c.note}</span>}
              </label>
            </li>
          ))}
        </ul>
      )}
      {preview.episodes && <p className="muted">{t('It knows {known} of the {total} numbered episodes here.', { known: preview.episodes.known, total: preview.episodes.total })}</p>}
      <div className="te-row">
        {apply && <Button variant="primary" busy={busy} onClick={apply}>{applyLabel}</Button>}
        <Button variant="ghost" onClick={back}>{t('Back')}</Button>
      </div>
    </div>
  )
}
