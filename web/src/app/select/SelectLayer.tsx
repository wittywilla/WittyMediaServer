// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Choosing many titles of a library's grid, and doing something with them.
//
// Mouse: Ctrl or Cmd and click chooses one, Shift and click everything up to it, a drag draws a box.
// Touch: a long press starts, then a tap chooses. Keys: Space chooses, Shift and the arrows stretch, Ctrl+A takes
// everything, Esc ends. Remote and controller: the menu button (or a held OK) chooses, then OK chooses more, the menu
// button goes to the actions and Back ends.

import { useCallback, useEffect, useRef, useState, useSyncExternalStore, type FormEvent } from 'react'
import { announce } from '../../announce'
import { num, t, tn } from '../../i18n'
import { IconCheck, IconClose, IconEdit, IconFolder, IconImage, IconPlus, IconStack } from '../../icons'
import type { Picked, Selection } from '../../sdui/selection'
import { Button, IconButton } from '../../ui/Button'
import { Input } from '../../ui/Field'
import { tapFelt } from '../../ui/haptic'
import { Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { createCollection, getTitleEditor, undoMetaBatch, type Collection, type MoveOption } from '../api/client.generated'
import { ArtworkPicker } from '../edit/ArtworkPicker'
import { BulkChange } from '../edit/BulkEdit'
import { mayMakeCollection, mayManage } from '../edit/rules.ts'
import { useReload } from '../forms'
import { useMe, useSession } from '../session'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { allMatching, collect, markWatched, move, ownLists, queryOf, type Outcome, type Run } from './actions'
import '../edit/edit.css'
import './select.css'

const UNDO_MS = 10_000
const HOLD_MS = 500
const SLACK = 8

// patch: the cards on the page take on what was done, at once; what it returns puts them back.
type Props = { store: Selection; library: string; search: string; onChanged: () => void; patch: (ids: string[], how: 'gone' | boolean) => () => void }
type Busy = { label: string; done: number; of: number; stop: { stopped: boolean } }

const typing = (el: Element | null) => !!el?.closest('input:not([type=checkbox]):not([type=radio]), textarea, select, [contenteditable=true]')
const over = () => !!document.querySelector('[role=dialog], [role=alertdialog], [role=menu]')
const cellOf = (target: EventTarget | null) => (target instanceof Element ? target.closest<HTMLElement>('[data-pick]') : null)

export default function SelectLayer({ store, library, search, onChanged, patch }: Props) {
  const { http } = useSession()
  const me = useMe()
  useSyncExternalStore(store.subscribe, store.snapshot)
  const { active, size } = store
  const chosen = () => [...store.chosen.values()]
  const admin = mayManage(me)
  const [busy, setBusy] = useState<Busy | null>(null)
  const [dialog, setDialog] = useState<'collect' | 'move' | 'edit' | null>(null)
  const [series, setSeries] = useState<{ list: Picked[]; at: number } | null>(null)
  const bar = useRef<HTMLDivElement | null>(null)
  const back = useRef<HTMLElement | null>(null)
  const undo = useRef<{ run: () => void; until: number } | null>(null)

  // Where titles can be moved, as the server says for one of the grid's: asked before anything is chosen, so the bar
  // doesn't grow a button under the pointer. No other library, no button.
  const first = admin ? store.order[0] : undefined
  const [moves, setMoves] = useState<MoveOption[]>([])
  const asked = !!first && moves.length === 0
  useEffect(() => {
    if (!asked || !first) return
    let live = true
    getTitleEditor(http, first.show ? 'show' : 'item', first.id).then((e) => { if (live) setMoves(e.moveInfo.options) }, () => {})
    return () => { live = false }
  }, [http, asked]) // eslint-disable-line react-hooks/exhaustive-deps

  // Room for the bar under the last row, and above it for the messages: the page doesn't move.
  useEffect(() => {
    if (!active) return
    const root = document.documentElement
    // A page's Dock of keys stands at the foot: the bar stands on it.
    root.style.setProperty('--pick-foot', (document.querySelector('.sdui-dock')?.getBoundingClientRect().height ?? 0) + 'px')
    root.classList.add('has-pick-bar')
    return () => { root.classList.remove('has-pick-bar'); root.style.removeProperty('--pick-foot') }
  }, [active])

  // How many, said once a run of changes has settled.
  const said = useRef(0)
  useEffect(() => {
    if (said.current === size) return
    const wait = window.setTimeout(() => { said.current = size; announce(tn('{count} title selected', '{count} titles selected', size)) }, 400)
    return () => window.clearTimeout(wait)
  }, [size])

  const offer = useCallback((text: string, take?: () => Promise<void>, tone: 'ok' | 'warn' = 'ok') => {
    if (!take) { toast(text, { tone, ms: 6000, now: true }); return }
    let used = false
    const run = () => {
      if (used) return
      used = true
      undo.current = null
      // The message that held the focus goes with its button: the focus goes back to where the choosing was.
      requestAnimationFrame(() => requestAnimationFrame(() => {
        if (document.activeElement === document.body) (back.current?.isConnected ? back.current : bar.current?.querySelector<HTMLElement>('button'))?.focus({ preventScroll: true })
      }))
      take().then(() => { onChanged(); toast(t('Put back as it was.'), { now: true }) }, (e) => { onChanged(); toast(why(e), { tone: 'danger', now: true }) })
    }
    undo.current = { run, until: Date.now() + UNDO_MS }
    toast(text, { tone, ms: UNDO_MS, now: true, action: { label: t('Undo'), run } })
  }, [onChanged])

  const running = useRef<Busy | null>(null)
  // One long thing at a time, with how far it has got and a way to stop it.
  const long = async <T,>(label: string, work: (run: Run) => Promise<T>): Promise<T | undefined> => {
    if (running.current) return undefined
    const now: Busy = { label, done: 0, of: 0, stop: { stopped: false } }
    running.current = now
    setBusy(now)
    try {
      return await work({ stop: now.stop, step: (done, of) => setBusy({ ...now, done, of }) })
    } catch (e) {
      toast(why(e), { tone: 'danger' })
      return undefined
    } finally { running.current = null; setBusy(null) }
  }
  const report = (got: Outcome, words: (n: number) => string, how?: 'gone' | boolean) => {
    const restore = how !== undefined && got.ids?.length ? patch(got.ids, how) : null
    const take = got.undo && (restore ? async () => { try { await got.undo!() } finally { restore() } } : got.undo)
    const failed = got.failed ? ' ' + tn('{count} couldn’t be changed: {why}', '{count} couldn’t be changed: {why}', got.failed, { why: why(got.why) }) : ''
    offer(words(got.done) + failed, take, got.failed ? 'warn' : 'ok')
    if (!restore) onChanged()
  }

  const selectAll = () => void long(t('Selecting'), async (run) => {
    const query = queryOf(library, search)
    const all = store.order.length >= store.total ? store.order : query ? await allMatching(http, query, store.total, run) : null
    if (all) store.set(run.stop.stopped ? [...store.chosen.values(), ...all] : all)
    else { store.set(store.order); toast(t('Only the titles read so far are selected. Scroll further to add more.'), { tone: 'warn', ms: 8000 }) }
  })
  const watched = (on: boolean) => void long(on ? t('Marking watched') : t('Marking not watched'), async (run) => {
    report(await markWatched(http, chosen(), on, run), (n) => (on
      ? tn('{count} title marked watched.', '{count} titles marked watched.', n)
      : tn('{count} title marked not watched.', '{count} titles marked not watched.', n)), on)
  })
  const save = (list: Collection | null, name: string) => void long(t('Adding'), async (run) => {
    const got = await collect(http, list, chosen(), run)
    if (!got.done && !got.failed && !run.stop.stopped) { toast(t('Already in {name}.', { name }), { now: true }); return }
    report(got, (n) => tn('{count} title added to {name}.', '{count} titles added to {name}.', n, { name }))
  })
  const moveTo = (to: MoveOption) => void long(t('Moving'), async (run) => {
    const got = await move(http, chosen(), library, to.id, run)
    store.drop(got.ids ?? [])
    // The card that had the focus may be gone: it goes to one that stayed.
    requestAnimationFrame(() => requestAnimationFrame(() => (back.current?.isConnected ? back.current : document.querySelector<HTMLElement>('[data-pick] > :is(a, button)'))?.focus({ preventScroll: true })))
    report(got, (n) => tn('{count} title moved to {name}.', '{count} titles moved to {name}.', n, { name: to.name }), 'gone')
  })
  const edited = (done: number, failed: number, batches: string[]) => {
    onChanged()
    offer(tn('{count} title changed', '{count} titles changed', done) + (failed ? ' · ' + tn('{count} couldn’t be changed', '{count} couldn’t be changed', failed) : ''),
      batches.length ? async () => { for (const batch of [...batches].reverse()) await undoMetaBatch(http, { batch }) } : undefined, failed ? 'warn' : 'ok')
  }

  // ---------------------------------------------------------------- pointer, keys, remote

  const now = useRef({ selectAll })
  now.current = { selectAll }
  useEffect(() => {
    const say = (one: Picked) => announce((store.chosen.has(one.id) ? t('{title}, selected.', { title: one.title }) : t('{title}, not selected.', { title: one.title }))
      + ' ' + tn('{count} title selected', '{count} titles selected', store.size))
    const oneOf = (cell: HTMLElement | null) => store.order.find((x) => x.id === cell?.dataset.pick)
    const toggle = (one: Picked) => { store.toggle(one); say(one) }
    const rtl = () => document.documentElement.dir === 'rtl'
    let pointer = '', swallow = 0
    let hold = 0, held = false
    let drag: null | { x: number; y: number; sx: number; sy: number; grid: HTMLElement; on: boolean; base: Picked[]; seen: Map<string, DOMRect>; box?: HTMLDivElement; frame: number } = null

    const stopHold = () => { window.clearTimeout(hold); hold = 0 }
    const end = () => {
      if (!drag) return
      cancelAnimationFrame(drag.frame)
      drag.box?.remove()
      if (drag.on) { swallow = performance.now() + 300; document.documentElement.classList.remove('pick-dragging') }
      drag = null
    }
    // The box is kept in the grid's own places, so scrolling under it loses nothing: cards seen once stay counted.
    const sweep = () => {
      if (!drag?.box) return
      const g = drag.grid.getBoundingClientRect()
      const x = drag.x - g.left, y = drag.y - g.top
      const left = Math.min(x, drag.sx), top = Math.min(y, drag.sy), right = Math.max(x, drag.sx), bottom = Math.max(y, drag.sy)
      Object.assign(drag.box.style, { left: left + g.left + 'px', top: top + g.top + 'px', width: right - left + 'px', height: bottom - top + 'px' })
      for (const c of drag.grid.querySelectorAll<HTMLElement>('[data-pick]')) {
        const r = c.getBoundingClientRect()
        drag.seen.set(c.dataset.pick!, new DOMRect(r.left - g.left, r.top - g.top, r.width, r.height))
      }
      const hit = store.order.filter((o) => { const r = drag!.seen.get(o.id); return r && r.left < right && r.right > left && r.top < bottom && r.bottom > top })
      const next = [...drag.base, ...hit]
      if (next.length !== store.size || next.some((o) => !store.chosen.has(o.id))) store.set(next)
    }
    // Near the top or the foot of the window the page scrolls on.
    const creep = () => {
      if (!drag?.on) return
      const by = drag.y < 90 ? -Math.ceil((90 - drag.y) / 5) : drag.y > innerHeight - 90 ? Math.ceil((drag.y - innerHeight + 90) / 5) : 0
      if (by) { window.scrollBy(0, by); sweep() }
      drag.frame = requestAnimationFrame(creep)
    }

    const down = (e: PointerEvent) => {
      pointer = e.pointerType
      held = false
      const el = e.target as Element
      const cell = cellOf(el)
      if (e.pointerType !== 'mouse') {
        const one = oneOf(cell)
        if (!one || !e.isPrimary || el.closest('.sdui-item-actions')) return
        const x = e.clientX, y = e.clientY
        const moved = (m: PointerEvent) => { if (Math.hypot(m.clientX - x, m.clientY - y) > SLACK) let_go() }
        const let_go = () => { stopHold(); removeEventListener('pointermove', moved); removeEventListener('pointerup', let_go); removeEventListener('pointercancel', let_go) }
        addEventListener('pointermove', moved); addEventListener('pointerup', let_go); addEventListener('pointercancel', let_go)
        stopHold()
        hold = window.setTimeout(() => { let_go(); held = true; tapFelt(); store.from(one); toggle(one) }, HOLD_MS)
        return
      }
      if (e.button !== 0 || over() || !el.closest('.sdui, .screen-state, main') || el.closest('.sdui-item-actions, button, input, select, textarea, label, .pick-bar, .sdui-title-row')) return
      if (!cell && el.closest('a')) return
      const grid = document.querySelector<HTMLElement>('.sdui-grid [data-pick]')?.closest<HTMLElement>('.sdui-grid')
      if (!grid) return
      const g = grid.getBoundingClientRect()
      drag = { x: e.clientX, y: e.clientY, sx: e.clientX - g.left, sy: e.clientY - g.top, grid, on: false, base: e.shiftKey || e.ctrlKey || e.metaKey ? [...store.chosen.values()] : [], seen: new Map(), frame: 0 }
    }
    const moving = (e: PointerEvent) => {
      if (!drag || e.pointerType !== 'mouse') return
      drag.x = e.clientX; drag.y = e.clientY
      if (!drag.on) {
        const g = drag.grid.getBoundingClientRect()
        if (Math.hypot(e.clientX - g.left - drag.sx, e.clientY - g.top - drag.sy) < SLACK) return
        drag.on = true
        drag.box = document.body.appendChild(Object.assign(document.createElement('div'), { className: 'pick-box' }))
        document.documentElement.classList.add('pick-dragging')
        window.getSelection()?.removeAllRanges()
        drag.frame = requestAnimationFrame(creep)
      }
      sweep()
    }
    const click = (e: MouseEvent) => {
      if (performance.now() < swallow || held) { held = false; swallow = 0; e.preventDefault(); e.stopPropagation(); return }
      const cell = cellOf(e.target)
      const one = oneOf(cell)
      if (!one || (e.target as Element).closest('.sdui-item-actions')) return
      const stretch = e.shiftKey, more = e.ctrlKey || e.metaKey
      if (!stretch && !more && !store.active) return
      e.preventDefault()
      e.stopPropagation()
      if (stretch) {
        const at = cellOf(document.activeElement)
        const was = oneOf(at)
        if (was) store.from(was)
        store.from(one)
        store.range(one)
        window.getSelection()?.removeAllRanges()
      } else toggle(one)
      cell?.querySelector<HTMLElement>('a, button, [tabindex]')?.focus({ preventScroll: true })
    }
    const dragstart = (e: DragEvent) => { if (drag || cellOf(e.target)) e.preventDefault() }
    // The menu key, a controller's menu button and a held OK all ask a card for its menu (ui/shortcuts.ts): here that
    // chooses it, and once choosing, goes to the actions and back.
    const menu = (e: MouseEvent) => {
      const el = e.target as Element
      const one = oneOf(cellOf(el))
      const inBar = !!el.closest('.pick-bar')
      const touch = pointer === 'touch' || pointer === 'pen'
      const keys = !e.isTrusted || (e.button !== 2 && !touch)
      if (!one && !(keys && inBar)) return
      if (!keys && !touch && !store.active) return
      e.preventDefault()
      e.stopPropagation()
      if (keys) {
        if (inBar) back.current?.focus()
        else if (!store.active) { store.from(one!); toggle(one!); announce(t('Press OK to select more, the menu button for what to do, Back to finish.')) }
        else bar.current?.querySelector<HTMLElement>('.pick-actions button:not([disabled])')?.focus()
      } else if (touch && hold) { stopHold(); held = true; tapFelt(); toggle(one!) }
    }

    const focusCard = (id: string) => {
      const card = document.querySelector<HTMLElement>(`[data-pick="${id}"] > :is(a, button, [tabindex])`)
      card?.focus({ preventScroll: true })
      card?.scrollIntoView({ block: 'nearest' })
      return !!card
    }
    const key = (e: KeyboardEvent) => {
      pointer = ''
      if (e.defaultPrevented || e.altKey || over()) return
      const at = document.activeElement
      const inBar = !!at?.closest('.pick-bar')
      const cell = cellOf(at)
      const one = oneOf(cell)
      const take = () => { e.preventDefault(); e.stopImmediatePropagation() }
      const command = e.ctrlKey || e.metaKey
      if (command && e.key.toLowerCase() === 'z' && !e.shiftKey && !typing(at) && undo.current && Date.now() < undo.current.until) { take(); undo.current.run(); return }
      if (command && e.key.toLowerCase() === 'a' && !typing(at) && store.order.length) { take(); now.current.selectAll(); return }
      if (command) return
      if (['Escape', 'GoBack', 'BrowserBack'].includes(e.key) && (store.active || running.current) && !typing(at)) {
        take()
        if (running.current) running.current.stop.stopped = true
        else if (inBar && back.current?.isConnected) back.current.focus()
        else store.stop()
        return
      }
      // The message's Undo lies over the bar: up from the bar is it, and down from it is the bar again.
      if (at?.closest('.toast') && e.key === 'ArrowDown' && bar.current) { take(); bar.current.querySelector<HTMLElement>('button:not([disabled])')?.focus(); return }
      // In the bar the arrows walk its buttons (the page's own would leave for a card); up goes back to the card.
      if (inBar && e.key.startsWith('Arrow')) {
        take()
        if (e.key === 'ArrowUp' && at?.closest('.pick-head, .pick-actions') && back.current?.isConnected) {
          const head = bar.current?.querySelector<HTMLElement>('.pick-head button:not([disabled])')
          const stacked = head && at.getBoundingClientRect().top > head.getBoundingClientRect().bottom
          ;(stacked ? head : document.querySelector<HTMLElement>('.toast button') ?? back.current).focus()
          return
        }
        const all = Array.from(bar.current!.querySelectorAll<HTMLElement>('button:not([disabled])'))
        const i = all.indexOf(at as HTMLElement)
        if (e.key === 'ArrowDown') all.find((b) => b.getBoundingClientRect().top >= at!.getBoundingClientRect().bottom)?.focus()
        else all[Math.max(0, Math.min(all.length - 1, i + ((e.key === 'ArrowRight') !== rtl() ? 1 : -1)))]?.focus()
        return
      }
      if (!one || !cell) return
      if (e.key === ' ') { take(); if (!e.repeat) { if (e.shiftKey) { store.from(one); store.range(one) } else toggle(one) } return }
      if (e.shiftKey && e.key.startsWith('Arrow')) {
        const cols = Number(cell.parentElement?.dataset.cols) || 1
        const side = rtl() ? -1 : 1
        const by = e.key === 'ArrowLeft' ? -side : e.key === 'ArrowRight' ? side : e.key === 'ArrowUp' ? -cols : cols
        const i = store.order.indexOf(one)
        const to = store.order[Math.max(0, Math.min(store.order.length - 1, i + by))]
        take()
        store.from(one)
        if (!store.chosen.has(one.id)) store.range(one)
        if (focusCard(to.id)) store.range(to)
      }
    }
    // A space that chose is not also a press of the card when it is let go.
    const up = (e: KeyboardEvent) => { if (e.key === ' ' && cellOf(e.target)) e.preventDefault() }

    const focused = (e: FocusEvent) => { if (cellOf(e.target)) back.current = e.target as HTMLElement }
    addEventListener('focusin', focused, true)
    addEventListener('pointerdown', down, true)
    addEventListener('pointermove', moving, true)
    addEventListener('pointerup', end, true)
    addEventListener('pointercancel', end, true)
    addEventListener('click', click, true)
    addEventListener('dragstart', dragstart, true)
    addEventListener('contextmenu', menu, true)
    addEventListener('keydown', key, true)
    addEventListener('keyup', up, true)
    return () => {
      stopHold(); end()
      removeEventListener('focusin', focused, true)
      removeEventListener('pointerdown', down, true)
      removeEventListener('pointermove', moving, true)
      removeEventListener('pointerup', end, true)
      removeEventListener('pointercancel', end, true)
      removeEventListener('click', click, true)
      removeEventListener('dragstart', dragstart, true)
      removeEventListener('contextmenu', menu, true)
      removeEventListener('keydown', key, true)
      removeEventListener('keyup', up, true)
    }
  }, [store])
  useEffect(() => () => { if (running.current) running.current.stop.stopped = true }, [])

  const one = series?.list[series.at]
  const nextPicture = () => setSeries((s) => (s && s.at + 1 < s.list.length ? { ...s, at: s.at + 1 } : null))
  // While something runs the buttons only say they are off (a second run is refused), so the focus stays on them.
  const off = { disabled: !size, 'aria-disabled': busy ? true : undefined }
  return (
    <>
      {active && (
        <div ref={bar} className="pick-bar" role="toolbar" aria-label={t('Selected titles')} data-nav-group>
          <div className="pick-head">
            <IconButton label={t('Done selecting')} size="sm" onClick={() => { store.stop(); back.current?.focus({ preventScroll: true }) }}><IconClose /></IconButton>
            <strong className="pick-count">{busy
              ? (busy.of ? t('{doing}: {done} of {total}', { doing: busy.label, done: num(busy.done), total: num(busy.of) }) : busy.label)
              : size ? tn('{count} selected', '{count} selected', size) : t('Choose titles')}</strong>
            {busy
              ? <Button size="sm" variant="ghost" onClick={() => { busy.stop.stopped = true }}>{t('Stop')}</Button>
              : <Button size="sm" variant="ghost" disabled={!!store.total && size >= store.total} onClick={selectAll}>{store.total ? t('Select all {count}', { count: num(store.total) }) : t('Select all')}</Button>}
          </div>
          <div className="pick-actions">
            <Button size="sm" variant="ghost" icon={<IconPlus size={18} />} {...off} onClick={() => { if (!busy) setDialog('collect') }}>{t('Add to…')}</Button>
            <Button size="sm" variant="ghost" icon={<IconCheck size={18} />} {...off} onClick={() => watched(true)}>{t('Watched')}</Button>
            <Button size="sm" variant="ghost" icon={<IconStack size={18} />} {...off} onClick={() => watched(false)}>{t('Not watched')}</Button>
            {admin && <Button size="sm" variant="ghost" icon={<IconEdit size={18} />} {...off} onClick={() => { if (!busy) setDialog('edit') }}>{t('Edit')}</Button>}
            {admin && <Button size="sm" variant="ghost" icon={<IconImage size={18} />} {...off} onClick={() => { if (!busy) setSeries({ list: chosen(), at: 0 }) }}>{t('Pictures')}</Button>}
            {admin && moves.length > 0 && <Button size="sm" variant="ghost" icon={<IconFolder size={18} />} {...off} onClick={() => { if (!busy) setDialog('move') }}>{t('Move')}</Button>}
          </div>
        </div>
      )}
      {dialog === 'collect' && <CollectDialog count={size} close={() => setDialog(null)} pick={(list, name) => { setDialog(null); save(list, name) }} />}
      {dialog === 'move' && (
        <Dialog title={tn('Move {count} title to…', 'Move {count} titles to…', size)} size="sm" onClose={() => setDialog(null)} description={t('The files stay where they are.')}>
          <ul className="pick-list">
            {moves.map((m) => <li key={m.id}><Button variant="ghost" icon={<IconFolder size={18} />} onClick={() => { setDialog(null); moveTo(m) }}><bdi>{m.name}</bdi></Button></li>)}
          </ul>
        </Dialog>
      )}
      {dialog === 'edit' && <BulkChange titles={chosen().map((c) => ({ target: c.show ? 'show' : 'item', id: c.id }))} close={() => setDialog(null)} done={edited} />}
      {one && <ArtworkPicker key={one.id} itemId={one.show ? 'show-' + one.id : one.id} close={() => setSeries(null)} onChanged={onChanged}
        series={{ at: series.at + 1, of: series.list.length, next: nextPicture }} />}
    </>
  )
}

function CollectDialog({ count, close, pick }: { count: number; close: () => void; pick: (list: Collection | null, name: string) => void }) {
  const { http } = useSession()
  const me = useMe()
  const { value, failed, reload } = useReload(() => ownLists(http))
  const [name, setName] = useState('')
  const [making, setMaking] = useState(false)
  const later = value?.find((c) => c.system === 'watchlater') ?? null
  const make = (e: FormEvent) => {
    e.preventDefault()
    if (!name.trim() || making) return
    setMaking(true)
    createCollection(http, { name: name.trim(), kind: 'manual' }).then((c) => pick(c, c.name), (x) => { setMaking(false); toast(why(x), { tone: 'danger' }) })
  }
  return (
    <Dialog title={tn('Add {count} title to…', 'Add {count} titles to…', count)} size="sm" onClose={close}>
      <div className="te-stack">
        {!value ? (failed ? <LoadFailed what={t('Collections')} why={why(failed)} retry={reload} /> : <Spinner />) : (
          <ul className="pick-list">
            <li><Button variant="ghost" onClick={() => pick(later, t('Watch later'))}>{t('Watch later')}</Button></li>
            {value.filter((c) => c !== later).map((c) => <li key={c.id}><Button variant="ghost" onClick={() => pick(c, c.name)}><bdi>{c.name}</bdi></Button></li>)}
          </ul>
        )}
        {mayMakeCollection(me) && (
          <form className="te-row" onSubmit={make}>
            <Input aria-label={t('New collection’s name')} placeholder={t('New collection')} maxLength={200} value={name} onChange={(e) => setName(e.target.value)} />
            <Button type="submit" busy={making} disabled={!name.trim()}>{t('Add')}</Button>
          </form>
        )}
      </div>
    </Dialog>
  )
}
