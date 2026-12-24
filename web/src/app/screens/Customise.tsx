// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// "Customise": the page's sections put in order (dragged, or with the up and down buttons), hidden and shown again, and
// where the page allows it, its density, the size of a row's cards and the tab it opens on. Each change is saved at once to this person's arrangement, so it follows them to every device.

import { TvPart } from '../tv/OnAComputer'
import { useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { t } from '../../i18n'
import { IconEdit } from '../../icons'
import { setOver, useOver } from '../../sdui/overHead'
import { useDevice } from '../../sdui/useDevice'
import { ArrangeList } from '../../sdui/ArrangeList'
import type { Personal } from '../../sdui/answers'
import { allows, CARD_SIZES, DENSITIES } from '../../sdui/personal'
import type { Document, PersonalInfo } from '../../sdui/screens'
import { tx } from '../../sdui/words'
import { Button, IconButton } from '../../ui/Button'
import { Field, Select } from '../../ui/Field'
import { Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { getPagePersonal, resetPagePersonal, savePagePersonal } from '../api/client.generated'
import { useSession } from '../session'
import { choicesOf } from './personalExtras'

export function Customise({ page, info, root, label, changed }: { page: string; info: PersonalInfo; root: Document['root']; label: string; changed: () => void }) {
  const { http } = useSession()
  const [rows, setRows] = useState<PersonalInfo['sections'] | null>(null)
  // One save after the other, so an older one never lands last.
  const queue = useRef(Promise.resolve())
  const allow = info.allow ?? []
  // What is chosen beside the order, read when the dialog opens: the page doesn't say all of it.
  const [chosen, setChosen] = useState<Personal | null>(null)
  const { sized, tabbed } = rows ? choicesOf(root, info.sections) : { sized: [], tabbed: [] }
  const save = (work: () => Promise<void>) => {
    queue.current = queue.current.then(work).catch(() => { toast(t('Could not save the layout'), { tone: 'danger' }) })
  }
  // What else was chosen stays.
  const change = (part: (was: Personal) => Personal) => save(async () => {
    const was = await (await getPagePersonal(http, page, { for: 'me' })).json() as Personal
    await savePagePersonal(http, page, { personal: { ...part(was) } }, { for: 'me' })
  })
  const keep = (next: NonNullable<PersonalInfo['sections']>) => {
    setRows(next)
    change((was) => ({ ...was, order: next.map((s) => s.id), hidden: next.filter((s) => s.hidden).map((s) => s.id), pinned: next.filter((s) => s.pinned).map((s) => s.id) }))
  }
  const choose = (part: (was: Personal) => Personal) => { setChosen((c) => part(c ?? {})); change(part) }
  const without = (of: Record<string, string> | undefined, key: string, value: string) => {
    const next = { ...of }
    if (value) next[key] = value; else delete next[key]
    return next
  }
  const open = () => {
    setRows(info.sections ?? [])
    setChosen(null)
    void queue.current.then(() => getPagePersonal(http, page, { for: 'me' })).then((r) => r.json() as Promise<Personal>).then(setChosen, () => toast(t('Could not read the layout'), { tone: 'danger' }))
  }
  const names: Record<string, string> = { compact: t('Compact'), comfortable: t('Comfortable'), spacious: t('Spacious'), s: t('Small'), m: t('Medium'), l: t('Large') }
  const done = () => { setRows(null); void queue.current.then(changed) }
  const reset = () => { setRows(null); save(() => resetPagePersonal(http, page, { for: 'me' })); void queue.current.then(changed) }
  // On a phone over a view's own heading this is one button with Manage, or stands in its place.
  const first = root.children?.[0]
  const joined = useDevice().formFactor === 'phone' && first?.type === 'NativeView' && first.props?.ownHeading === true
  const { at, manage } = useOver()
  const opens = useRef(open)
  opens.current = open
  useEffect(() => {
    if (!joined) return
    setOver({ more: { label, open: () => opens.current() } })
    return () => setOver({ more: null })
  }, [joined, label])
  return (<TvPart id="page.customise">
    {!joined ? <Button size="sm" variant="ghost" data-tv-options="" data-customise="" onClick={open}>{label}</Button>
      : !manage && at && createPortal(<IconButton label={label} hideTip size="sm" onClick={open}><IconEdit size={16} /></IconButton>, at)}
    {rows && (
      <Dialog title={label} onClose={done} description={t('Drag sections, or use the arrows. Hidden sections stay here until you show them again.')}
        actions={<><Button variant="ghost" onClick={reset}>{t('Reset')}</Button><Button variant="primary" onClick={done}>{t('Done')}</Button></>}>
        <ArrangeList label={t('Sections, in order')} canMove={allow.includes('reorder')} canHide={allow.includes('hide')} canPin={allow.includes('pin')}
          rows={rows.map((s) => ({ id: s.id, title: s.title, locked: s.locked, hidden: s.hidden, pinned: s.pinned }))}
          onMove={(id, to) => { const next = rows.filter((s) => s.id !== id); const one = rows.find((s) => s.id === id); if (one) { next.splice(to, 0, one); keep(next) } }}
          onHidden={(id, hidden) => keep(rows.map((s) => (s.id === id ? { ...s, hidden } : s)))}
          onPinned={(id, pinned) => keep(rows.map((s) => (s.id === id ? { ...s, pinned } : s)))} />
        {chosen && <>
          {allows(info, 'density') && <Field label={t('Density')}>
            <Select value={chosen.density || info.density || 'comfortable'} onChange={(e) => { const density = e.target.value; choose((was) => ({ ...was, density })) }}
              options={DENSITIES.map((value) => ({ value, label: names[value] }))} />
          </Field>}
          {allows(info, 'cardSize') && sized.map((row) => <Field key={row.id} label={t('Card size: {row}', { row: tx(row.title) })}>
            <Select value={chosen.cardSize?.[row.id] ?? ''} onChange={(e) => { const size = e.target.value; choose((was) => ({ ...was, cardSize: without(was.cardSize, row.id, size) })) }}
              options={[{ value: '', label: t('As the page has it') }, ...CARD_SIZES.map((value) => ({ value, label: names[value] }))]} />
          </Field>)}
          {allows(info, 'defaultTab') && tabbed.map((strip) => <Field key={strip.id} label={strip.title ? t('Opens on: {row}', { row: tx(strip.title) }) : t('Opens on')}>
            <Select value={chosen.defaultTab?.[strip.id] ?? ''} onChange={(e) => { const tab = e.target.value; choose((was) => ({ ...was, defaultTab: without(was.defaultTab, strip.id, tab) })) }}
              options={[{ value: '', label: t('As the page has it') }, ...strip.tabs.map((x) => ({ value: x.id, label: tx(x.label) }))]} />
          </Field>)}
        </>}
      </Dialog>
    )}
  </TvPart>)
}
