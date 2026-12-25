// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The filters a film or show library takes that the server page's filter bar doesn't draw: TV network, year, what is on
// disc, and film series. Their choices are read when the dialog opens; choosing puts them in the page's address.

import { useEffect, useState } from 'react'
import { num, t, tx } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Select } from '../../ui/Field'
import { Dialog } from '../../ui/Overlay'
import { getBrowseFilters, type BrowseFilters, type BrowseValue } from '../api/client.generated'
import { useSession } from '../session'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'

const MINE = ['network', 'year', 'kind', 'series'] as const
type Mine = typeof MINE[number]

/** The kinds of library whose page has these filters. */
export const SHELVED = ['movies', 'shows', 'anime', 'discs', 'videos']

/** A filter of the page's own bar that has no room on its row. */
export type BarFilter = { id: string; label: string; value?: string; options: { value: string; label: string }[] }

export function MoreFilters({ library, search, go, bar = [] }: { library: string; search: string; go: (to: string) => void; bar?: BarFilter[] }) {
  const [open, setOpen] = useState(false)
  const q = new URLSearchParams(search)
  const set = [...MINE, ...bar.map((f) => f.id)].filter((k) => q.get(k)).length
  return (<>
    <Button size="sm" variant="ghost" className="screen-more-filters" onClick={() => setOpen(true)}>{set ? t('More filters · {count}', { count: num(set) }) : t('More filters')}</Button>
    {open && <Filters library={library} search={search} go={go} bar={bar} close={() => setOpen(false)} />}
  </>)
}

function Filters({ library, search, go, bar, close }: { library: string; search: string; go: (to: string) => void; bar: BarFilter[]; close: () => void }) {
  const { http } = useSession()
  const [found, setFound] = useState<BrowseFilters | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [tries, setTries] = useState(0)
  const [chosen, setChosen] = useState<Record<Mine, string>>(() => {
    const q = new URLSearchParams(search)
    return Object.fromEntries(MINE.map((k) => [k, q.get(k) ?? ''])) as Record<Mine, string>
  })
  useEffect(() => {
    let on = true
    setFailed(null)
    getBrowseFilters(http, { library }).then((f) => { if (on) setFound(f) }, (e) => { if (on) setFailed(e) })
    return () => { on = false }
  }, [http, library, tries])
  const [rest, setRest] = useState<Record<string, string>>(() => {
    const q = new URLSearchParams(search)
    return Object.fromEntries(bar.map((f) => [f.id, q.get(f.id) ?? f.value ?? '']))
  })
  const apply = () => {
    const q = new URLSearchParams(search)
    for (const k of MINE) { if (chosen[k]) q.set(k, chosen[k]); else q.delete(k) }
    for (const [k, v] of Object.entries(rest)) { if (v) q.set(k, v); else q.delete(k) }
    // With nothing left to ask, the library's whole grid rather than its shelves.
    if (![...q.keys()].length) q.set('tab', 'titles')
    close()
    go('/library/' + encodeURIComponent(library) + '?' + q.toString())
  }
  const choices = (list: BrowseValue[]) => [{ value: '', label: t('Any') }, ...list.map((v) => ({ value: v.value, label: `${v.label} (${num(v.count)})` }))]
  const pick = (key: Mine, label: string, options: { value: string; label: string }[]) => (
    <Field label={label}><Select value={chosen[key]} options={options} onChange={(e) => { const value = e.target.value; setChosen((c) => ({ ...c, [key]: value })) }} /></Field>
  )
  return (
    <Dialog title={t('More filters')} onClose={close}
      actions={<><Button variant="ghost" onClick={close}>{t('Cancel')}</Button><Button variant="primary" disabled={!found} onClick={apply}>{t('Show')}</Button></>}>
      {failed ? <LoadFailed what={t('The filters')} why={why(failed)} retry={() => setTries((n) => n + 1)} /> : !found ? <Spinner /> : (
        <div className="screen-filters-two">
          {bar.map((f) => <Field key={f.id} label={tx(f.label)}><Select value={rest[f.id] ?? ''} options={[{ value: '', label: t('Any') }, ...f.options.map((o) => ({ value: o.value, label: tx(o.label) }))]} onChange={(e) => { const value = e.target.value; setRest((r) => ({ ...r, [f.id]: value })) }} /></Field>)}
          {found.networks.length > 0 && pick('network', t('TV network'), choices(found.networks))}
          {found.years.length > 0 && pick('year', t('Year'), choices(found.years))}
          {pick('kind', t('On disc'), [{ value: '', label: t('Any') }, { value: 'disc', label: t('On any disc') }, { value: 'dvd', label: t('On DVD') }, { value: 'bluray', label: t('On Blu-ray') }, { value: 'video', label: t('Not on a disc') }])}
          {found.series.length > 0 && pick('series', t('Movie series'), choices(found.series))}
        </div>
      )}
    </Dialog>
  )
}
