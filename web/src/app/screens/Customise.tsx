// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// "Customise": the page's sections put in order (dragged, or with the up and down buttons), hidden and shown again.
// Each change is saved at once to this person's arrangement, so it follows them to every device.

import { TvPart } from '../tv/OnAComputer'
import { useRef, useState } from 'react'
import { t } from '../../i18n'
import { ArrangeList } from '../../sdui/ArrangeList'
import type { Personal, PersonalInfo } from '../../sdui/screens'
import { Button } from '../../ui/Button'
import { Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { getPagePersonal, resetPagePersonal, savePagePersonal } from '../api/client.generated'
import { useSession } from '../session'

export function Customise({ page, info, label, changed }: { page: string; info: PersonalInfo; label: string; changed: () => void }) {
  const { http } = useSession()
  const [rows, setRows] = useState<PersonalInfo['sections'] | null>(null)
  // One save after the other, so an older one never lands last.
  const queue = useRef(Promise.resolve())
  const allow = info.allow ?? []
  const save = (work: () => Promise<void>) => {
    queue.current = queue.current.then(work).catch(() => { toast(t('Could not save the layout'), { tone: 'danger' }) })
  }
  const keep = (next: NonNullable<PersonalInfo['sections']>) => {
    setRows(next)
    save(async () => {
      // What else was chosen (a list instead of a grid, a card size) stays.
      const was = await (await getPagePersonal(http, page, { for: 'me' })).json() as Personal
      const personal = { ...was, order: next.map((s) => s.id), hidden: next.filter((s) => s.hidden).map((s) => s.id), pinned: next.filter((s) => s.pinned).map((s) => s.id) }
      await savePagePersonal(http, page, { personal }, { for: 'me' })
    })
  }
  const done = () => { setRows(null); void queue.current.then(changed) }
  const reset = () => { setRows(null); save(() => resetPagePersonal(http, page, { for: 'me' })); void queue.current.then(changed) }
  return (<TvPart id="page.customise">
    <Button size="sm" variant="ghost" data-tv-options="" onClick={() => setRows(info.sections ?? [])}>{label}</Button>
    {rows && (
      <Dialog title={label} onClose={done} description={t('Drag sections, or use the arrows. Hidden sections stay here until you show them again.')}
        actions={<><Button variant="ghost" onClick={reset}>{t('Reset')}</Button><Button variant="primary" onClick={done}>{t('Done')}</Button></>}>
        <ArrangeList label={t('Sections, in order')} canMove={allow.includes('reorder')} canHide={allow.includes('hide')} canPin={allow.includes('pin')}
          rows={rows.map((s) => ({ id: s.id, title: s.title, locked: s.locked, hidden: s.hidden, pinned: s.pinned }))}
          onMove={(id, to) => { const next = rows.filter((s) => s.id !== id); const one = rows.find((s) => s.id === id); if (one) { next.splice(to, 0, one); keep(next) } }}
          onHidden={(id, hidden) => keep(rows.map((s) => (s.id === id ? { ...s, hidden } : s)))}
          onPinned={(id, pinned) => keep(rows.map((s) => (s.id === id ? { ...s, pinned } : s)))} />
      </Dialog>
    )}
  </TvPart>)
}
