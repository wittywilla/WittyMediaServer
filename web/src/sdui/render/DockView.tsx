// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useRef, useState } from 'react'
import { useApp } from '../../state'
import { Dialog, Sheet } from '../../ui/Overlay'
import { Dock, type DockAction } from '../../ui/Dock'
import { Select } from '../../ui/Field'
import { ServerKeyLegend } from '../../ui/KeyLegend'
import { firstOf, moreOf, type ViewOf } from '../model'
import { getList, letterOf, setList } from '../gridView'
import type { Action, Node } from '../screens'
import { drawn, focusOf, usePage } from './context'
import { sduiIcon } from './icons'
import { t, tx } from '../../i18n'

const find = (n: Node, id: string): Node | undefined => {
  if (n.id === id) return n
  for (const c of n.children || []) { const hit = find(c, id); if (hit) return hit }
  return undefined
}
const LETTERS = ['#', ...'ABCDEFGHIJKLMNOPQRSTUVWXYZ']
// At most this many pages are asked for on the way to a letter (docs/SDUI.md, `control.open`).
const MAX_PAGES = 20

// A Dock from the server: its own Buttons (sort, filter, view, jump, or any the page adds) in one row, with the key
// legend at the end. `control.open` is this client's: it opens the page's own choices for the grid it names.
export function DockView({ view }: { view: ViewOf<'Dock'> }) {
  const page = usePage()
  const { user } = useApp()
  const who = user?.id ?? 0
  const [open, setOpen] = useState<'' | 'sort' | 'filter' | 'jump'>('')
  const [sheet, setSheet] = useState(false)
  const [want, setWant] = useState<{ letter: string; grid: string; pages: number } | null>(null)
  const root = page.doc.root
  const { sort: sortField, fields = [] } = firstOf(root, 'FilterBar')?.props || {}
  const legend = view.children.find((c): c is ViewOf<'KeyLegend'> => c.type === 'KeyLegend')
  const control = (a: Action) => {
    const c = String(a.params?.control || ''), grid = String(a.params?.target || '')
    if (c === 'sort' || c === 'filter') setOpen(c)
    else if (c === 'jump') setOpen('jump')
    else if (c === 'view') setList(page.doc.page.id, grid, who, !getList(page.doc.page.id, grid, who))
  }
  const actions: DockAction[] = view.children.filter((c): c is ViewOf<'Button'> => c.type === 'Button').map((b) => {
    const a = b.node.action
    const p = b.node.props || {}
    return {
      id: b.id, label: b.label, icon: p.icon ? sduiIcon(p.icon) : undefined, primary: p.variant === 'primary', data: { ...drawn(b), 'data-native': a?.type === 'native' ? a.to : undefined, 'data-button': p.variant === 'primary' ? 'main' : '', ...focusOf(b.node) },
      onClick: () => { if (a?.type === 'command' && a.op === 'control.open') control(a); else page.act(a, b) },
    }
  })

  // Jump to a letter: ask for pages until a title with it has come, then go to it.
  const grid = want && find(root, want.grid)
  const busy = want ? page.busy(want.grid) : false
  const moved = useRef(false)
  useEffect(() => {
    if (!want || !grid || busy) return
    const hit = (grid.children || []).find((c) => c.type === 'Card' && letterOf(c.props?.title || '') === want.letter)
    if (hit) {
      const el = document.querySelector<HTMLElement>(`[data-card-id="${CSS.escape(hit.id)}"]`)
      setWant(null)
      if (el) { el.scrollIntoView({ block: 'center' }); el.focus({ preventScroll: true }) }
      return
    }
    if (!moreOf(grid) || want.pages >= MAX_PAGES) { setWant(null); return }
    moved.current = true
    setWant({ ...want, pages: want.pages + 1 })
    page.more(want.grid)
  }, [want, grid, busy, page.doc]) // eslint-disable-line react-hooks/exhaustive-deps

  const targetGrid = view.node.props?.target || ''
  const said = (o: { value: string; label: string }[]) => o.map((x) => ({ value: x.value, label: tx(x.label) }))
  const first = sortField?.options[0]?.value || ''
  return (
    <>
      {view.node.props?.placement === 'sheet' ? (
        // A phone has no bar: one Options button, and the same controls in a sheet, without the legend.
        <div className="sdui-dock-sheet" data-sheet>
          <button type="button" className="btn sm" aria-haspopup="dialog" onClick={() => setSheet(true)}>{view.label}</button>
          {sheet && (
            <Sheet title={view.label} onClose={() => setSheet(false)}>
              <div className="sdui-dock-sheet-list" {...drawn(view)} role="toolbar" aria-orientation="vertical" aria-label={view.label} data-nav-group>
                {actions.map((a) => <button key={a.id} type="button" {...a.data} className={'btn' + (a.primary ? ' primary' : '')} onClick={() => { setSheet(false); a.onClick?.() }}>{a.icon}<span className="sdui-clamp" data-part="title" style={{ WebkitLineClamp: 1 }}>{a.label}</span></button>)}
              </div>
            </Sheet>
          )}
        </div>
      ) : <Dock label={view.label} actions={actions} data={drawn(view)} className="sdui-dock" sticky legend={legend ? <ServerKeyLegend {...drawn(legend)} entries={legend.node.props?.entries || []} /> : false} />}
      {open === 'sort' && sortField && (
        <Dialog title={t('Sort')} size="sm" onClose={() => setOpen('')}>
          <Select aria-label={t('Sort')} value={sortField.value} options={said(sortField.options)} onChange={(e) => { page.setQuery({ sort: e.target.value === first ? '' : e.target.value }); setOpen('') }} />
        </Dialog>
      )}
      {open === 'filter' && (
        <Dialog title={t('Filter')} size="sm" onClose={() => setOpen('')}>
          {fields.map((f) => (
            <label key={f.id} className="sdui-filter"><span>{tx(f.label)}</span>
              <Select aria-label={tx(f.label)} value={f.value || ''} options={[{ value: '', label: t('Any') }, ...said(f.options)]} onChange={(e) => page.setQuery({ [f.id]: e.target.value })} />
            </label>
          ))}
          {fields.length === 0 && <p className="muted">{t('Nothing to filter by.')}</p>}
        </Dialog>
      )}
      {open === 'jump' && (
        <Dialog title={t('Jump to a letter')} size="sm" onClose={() => setOpen('')}>
          <div className="sdui-letters" role="group" aria-label={t('Letters')}>
            {LETTERS.map((l) => <button key={l} type="button" className="btn sm" onClick={() => { setOpen(''); setWant({ letter: l, grid: targetGrid, pages: 0 }) }}>{l}</button>)}
          </div>
        </Dialog>
      )}
    </>
  )
}
