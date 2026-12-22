// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Where the parts of the app's frame are and how the menu is arranged, for one kind of device, all of one's own, or
// (an administrator) everyone. Every change can be undone; nothing is kept until Save.

import { useEffect, useState } from 'react'
import { announce } from '../../announce'
import { t, tk, tx, said } from '../../i18n'
import { ArrangeList } from '../../sdui/ArrangeList'
import { useDevice } from '../../sdui/useDevice'
import { Button, LinkButton } from '../../ui/Button'
import { Segmented } from '../../ui/Choice'
import { Select, Switch } from '../../ui/Field'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { getEveryonePlacements, getMenuPersonal, getPlacements, listLooks, renderMenu, resetMenuPersonal, resetPlacements, saveMenuPersonal, savePlacements } from '../api/client.generated'
import { useReload } from '../forms'
import { screenRequest } from '../screens/wire'
import { useMe, useSession } from '../session'
import { TvPart } from '../tv/OnAComputer'
import { Brand, LoadFailed, PageHead, Row, SaveBar, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import { applyPreset, place, placementsToSave, PRESETS, pushHistory, redoHistory, scopeQuery, startHistory, stepPosition, undoHistory, type Placements, type Region, type Scope } from './model.ts'
import { RegionPicture } from './RegionPicture'
import '../../sdui/sdui.css'
import './appearance.css'

type Got = { experience?: string; look?: string; regions: Region[]; placements: Placements; own?: Placements | null; editable?: boolean }
type Entry = { id: string; title: string; hidden?: boolean }
// Beside the arrangement, what the server keeps for the menu (getMenuPersonal). `inForce` is what is gone by where
// this scope has no choice of its own.
type MenuChoices = { sideFolded?: boolean; foldedShows?: 'icons' | 'nothing'; entryGroups?: Record<string, string>; menuStyle?: 'side' | 'top' | 'both' }
type Menu = MenuChoices & { order?: string[]; hidden?: string[]; grouped?: boolean; overflow?: string; density?: string; top?: string[]; inForce?: MenuChoices }
type Draft = { placements: Placements; changed: string[]; menu: Menu; menuChanged: boolean }

const DEVICES: [string, string][] = [['web', tk('Web browser')], ['desktop', tk('Computer app')], ['phone', tk('Phone')], ['tablet', tk('Tablet')], ['tv', tk('Television')], ['headset', tk('Headset')]]
const GROUPS = [tk('Watch'), tk('Listen'), tk('Read'), tk('Play')]
const WORDS: Record<string, string> = {
  start: tk('Left'), end: tk('Right'), center: tk('Centre'), top: tk('Top'), bottom: tk('Bottom'), side: tk('Side'), nav: tk('In the menu'), dock: tk('In the controls row'),
  floating: tk('Floating'), centre: tk('Centre'), billboard: tk('Billboard'), banner: tk('Banner'), carousel: tk('Carousel'), row: tk('Row'),
}
const PRESET_NAMES: Record<string, string> = { left: tk('Menu on the left'), top: tk('Menu on top'), right: tk('Menu on the right'), bottom: tk('Menu at the bottom'), calm: tk('Calm: no clock or key legend'), dockbottom: tk('Controls at the bottom') }
// Start and end are sides of the line: in a language read right to left they are the other way round.
const word = (v: string) => {
  const rtl = document.documentElement.dir === 'rtl'
  const side = rtl && v === 'start' ? 'end' : rtl && v === 'end' ? 'start' : v
  return WORDS[side] ? tx(WORDS[side]) : v
}

export function LayoutEditor() {
  return <TvPart id="appearance.layout"><Choosing /></TvPart>
}

function Choosing() {
  const me = useMe()
  const device = useDevice()
  const [formFactor, setFormFactor] = useState<string>(device.formFactor)
  const [scope, setScope] = useState<Scope>('device')
  return (
    <>
      <PageHead title={t('Edit layout')} desc={t('Move the server’s name, menu, search and the other parts of the frame, and arrange the menu.')}
        actions={<LinkButton variant="ghost" to="/settings/appearance#look">{t('Back')}</LinkButton>} />
      <Section title={t('What you are changing')}>
        <Row label={t('Kind of device')}>
          <Select value={formFactor} onChange={(e) => setFormFactor(e.target.value)} options={DEVICES.map(([value, name]) => ({ value, label: tx(name) }))} />
        </Row>
        <Row label={t('For')} desc={scope === 'everyone' ? t('What you change here is saved for everyone.') : undefined}>
          <Segmented<Scope> label={t('For')} value={scope} onChange={setScope} options={[
            { value: 'device', label: t('Me, on this kind') }, { value: 'all', label: t('Me, everywhere') },
            ...(me.role === 'admin' ? [{ value: 'everyone' as Scope, label: t('Everyone') }] : []),
          ]} />
        </Row>
      </Section>
      <Loaded key={formFactor + scope} formFactor={formFactor} scope={scope} />
    </>
  )
}

function Loaded({ formFactor, scope }: { formFactor: string; scope: Scope }) {
  const { http } = useSession()
  const device = useDevice()
  const query = scopeQuery(scope, formFactor)
  const [round, setRound] = useState(0)
  const { value, failed, reload } = useReload(async () => {
    const [looks, got, menu, kept] = await Promise.all([
      listLooks(http),
      getPlacements(http, { formFactor }).then((r) => r.json() as Promise<Got>),
      renderMenu(http, screenRequest({ ...device, formFactor: formFactor as typeof device.formFactor })).then((r) => r.json() as Promise<{ personal?: { sections?: Entry[] } }>),
      getMenuPersonal(http, query).then((r) => r.json() as Promise<Menu>),
    ])
    const lookName = looks.looks.find((l) => l.id === (got.experience ?? got.look))?.name ?? ''
    // What is changed "for everyone" starts from what is saved for everyone, not from this person's own.
    const everyone = scope === 'everyone' ? (await getEveryonePlacements(http, { look: got.experience ?? got.look ?? '' })).placements as Placements : undefined
    return { got, entries: menu.personal?.sections ?? null, kept, lookName, everyone, round }
  })
  useEffect(() => { if (round) reload() }, [round, reload])
  if (failed && !value) return <LoadFailed what={t('The layout')} why={why(failed)} retry={reload} />
  if (!value || value.round !== round) return <Spinner />
  return <Editor key={round} {...value} formFactor={formFactor} scope={scope} again={() => setRound((n) => n + 1)} />
}

function Editor({ got, entries, kept, lookName, everyone, formFactor, scope, again }: { got: Got; entries: Entry[] | null; kept: Menu; lookName: string; everyone?: Placements; formFactor: string; scope: Scope; again: () => void }) {
  const { http, server } = useSession()
  const me = useMe()
  const [selected, setSelected] = useState('')
  const query = scopeQuery(scope, formFactor)
  const [first] = useState<Draft>(() => ({ placements: { ...got.placements, ...everyone }, changed: [], menu: kept, menuChanged: false }))
  const [history, setHistory] = useState(() => startHistory(first))
  const d = history.now
  const [busy, setBusy] = useState(false)
  // Only what is surely allowed can be changed: everyone's by an administrator (the scope is offered to no one else).
  const editable = scope === 'everyone' || got.editable === true
  const look = got.experience ?? got.look

  const change = (next: Draft) => setHistory((h) => pushHistory(h, next))
  const setRegion = (id: string, set: Parameters<typeof place>[3]) => change({ ...d, placements: place(got.regions, d.placements, id, set), changed: [...new Set([...d.changed, id])] })
  const setMenu = (menu: Menu) => change({ ...d, menu: { ...d.menu, ...menu }, menuChanged: true })
  const undo = () => { setHistory(undoHistory); announce(t('Undone')) }
  const redo = () => { setHistory(redoHistory); announce(t('Done again')) }

  const save = async () => {
    setBusy(true)
    try {
      if (d.changed.length) await savePlacements(http, { placements: placementsToSave(scope === 'everyone' ? 'all' : scope, d.placements, everyone ?? got.own ?? {}, d.changed) }, { ...query, ...(scope === 'everyone' ? { look } : {}) })
      if (d.menuChanged) await saveMenuPersonal(http, { personal: d.menu as Record<string, unknown> }, query)
      toast(t('Saved'), { tone: 'ok' }); again()
    } catch (e) { toast(why(e), { tone: 'danger' }); setBusy(false) }
  }
  const putBack = async () => {
    if (!await ask({ title: lookName ? t('Reset to {look}?', { look: lookName }) : t('Put the original back?'), body: scope === 'everyone' ? t('The layout and menu set for everyone are forgotten.') : t('Your own layout and menu here are forgotten.'), confirm: t('Reset'), danger: true })) return
    setBusy(true)
    try {
      await resetPlacements(http, { ...query, ...(scope === 'everyone' ? { look } : {}) })
      await resetMenuPersonal(http, query)
      toast(t('Put back'), { tone: 'ok' }); again()
    } catch (e) { toast(why(e), { tone: 'danger' }); setBusy(false) }
  }

  const region = got.regions.find((r) => r.id === selected)
  const at = region ? d.placements[region.id] : undefined
  const hidden = got.regions.filter((r) => !r.locked && !(d.placements[r.id]?.visible ?? !r.off))
  const step = (r: Region, by: number) => {
    const position = stepPosition(r.positions, d.placements[r.id]?.position, by)
    if (position === undefined) return
    setRegion(r.id, { position })
    announce(t('{name} moved to: {place}', { name: said(r.label), place: word(position) }))
  }

  const order = d.menu.order ?? []
  const rank = (id: string) => { const i = order.indexOf(id); return i < 0 ? order.length : i }
  const rows = (entries ?? []).map((e) => ({ id: e.id, title: said(e.title), hideFixed: e.id === 'settings', hidden: e.id !== 'settings' && (d.menu.hidden ?? (scope === 'everyone' ? [] : entries!.filter((x) => x.hidden).map((x) => x.id))).includes(e.id) }))
    .map((r, at) => ({ r, at })).sort((a, b) => rank(a.r.id) - rank(b.r.id) || a.at - b.at).map((x) => x.r)
  const hiddenNow = rows.filter((r) => r.hidden).map((r) => r.id)
  const move = (id: string, to: number) => {
    const ids = rows.map((r) => r.id).filter((x) => x !== id)
    ids.splice(to, 0, id)
    setMenu({ order: ids, hidden: hiddenNow })
  }

  const folded = d.menu.sideFolded ?? d.menu.inForce?.sideFolded ?? false
  const groupOf = d.menu.entryGroups ?? {}
  const setGroup = (id: string, group: string) => {
    const next = Object.fromEntries(Object.entries(groupOf).filter(([k]) => k !== id))
    if (group) next[id] = group
    setMenu({ entryGroups: next, hidden: hiddenNow })
  }

  return (
    <>
      {!editable && <p role="status" className="muted">{t('The layout is set by an administrator for this profile.')}</p>}
      <fieldset className="ap-plain" disabled={!editable || busy}>
        <legend className="sr-only">{t('Layout')}</legend>
        <Section title={t('Arrangements')}>
          <div className="panel-actions">
            {PRESETS.map((p) => <Button key={p.id} size="sm" onClick={() => change({ ...d, placements: applyPreset(got.regions, d.placements, p.set), changed: [...new Set([...d.changed, ...Object.keys(p.set)])] })}>{tx(PRESET_NAMES[p.id])}</Button>)}
          </div>
        </Section>
        <Section title={t('Parts of the frame')} desc={t('Drag a part by its grip onto a place, or select it, press Enter to pick it up and use the arrow keys.')}>
          <RegionPicture regions={got.regions} placements={d.placements} selected={selected} select={setSelected} disabled={!editable || busy} word={word}
            move={(id, position) => setRegion(id, { position })} show={(r) => (r.id === 'brand' ? <Brand server={server} /> : said(r.label))} />
          {hidden.length > 0 && (
            <div className="panel-actions">
              {hidden.map((r) => <Button key={r.id} size="sm" onClick={() => { setRegion(r.id, { visible: true }); setSelected(r.id) }}>{t('Show {name}', { name: said(r.label) })}</Button>)}
            </div>
          )}
          {region ? (
            <>
              <h3>{said(region.label)}</h3>
              <Row label={t('Show')} desc={region.locked ? t('Always shown') : undefined}>
                <Switch label={t('Show {name}', { name: said(region.label) })} disabled={region.locked} checked={at?.visible ?? !region.off} onChange={(visible) => setRegion(region.id, { visible })} />
              </Row>
              {!!region.positions?.length && (
                <Row label={t('Place')}>
                  <Button size="sm" variant="ghost" aria-label={t('Move {name} back', { name: said(region.label) })} onClick={() => step(region, -1)}>{t('Move back')}</Button>
                  <Select aria-label={t('{name}: place', { name: said(region.label) })} value={at?.position ?? ''} onChange={(e) => setRegion(region.id, { position: e.target.value })}
                    options={[...(at?.position ? [] : [{ value: '', label: t('The look’s own') }]), ...region.positions.map((v) => ({ value: v, label: word(v) }))]} />
                  <Button size="sm" variant="ghost" aria-label={t('Move {name} on', { name: said(region.label) })} onClick={() => step(region, 1)}>{t('Move on')}</Button>
                </Row>
              )}
              {!!region.styles?.length && (
                <Row label={t('Style')}>
                  <Select aria-label={t('{name}: style', { name: said(region.label) })} value={at?.style ?? ''} onChange={(e) => setRegion(region.id, { style: e.target.value })}
                    options={[...(at?.style ? [] : [{ value: '', label: t('The look’s own') }]), ...region.styles.map((v) => ({ value: v, label: word(v) }))]} />
                </Row>
              )}
              {region.id === 'brand' && me.role === 'admin' && <Row label={t('Name and logo')}><LinkButton size="sm" to="/settings/appearance#name">{t('Edit name')}</LinkButton></Row>}
            </>
          ) : <p className="muted">{t('Select a part to change it.')}</p>}
          {got.regions.filter((r) => ['nav', 'search', 'dock'].includes(r.id) && r.positions?.length).map((r) => (
            <Row key={r.id} label={t('{name}: place', { name: said(r.label) })}>
              <Select aria-label={t('{name}: place', { name: said(r.label) })} value={d.placements[r.id]?.position ?? ''} onChange={(e) => setRegion(r.id, { position: e.target.value })}
                options={[...(d.placements[r.id]?.position ? [] : [{ value: '', label: t('The look’s own') }]), ...r.positions!.map((v) => ({ value: v, label: word(v) }))]} />
            </Row>
          ))}
        </Section>
        {entries && (
          <Section title={t('Menu')} desc={t('Drag an entry by its handle, press the arrow keys on it, or use the Move buttons.')}>
            <ArrangeList rows={rows} label={t('Menu entries, in order')} canMove canHide onMove={move}
              onHidden={(id, hidden) => setMenu({ hidden: hidden ? [...hiddenNow, id] : hiddenNow.filter((x) => x !== id), order: rows.map((r) => r.id) })} />
            <Row label={t('Group entries under headings')}><Switch label={t('Group entries under headings')} checked={!!d.menu.grouped} onChange={(grouped) => setMenu({ grouped, hidden: hiddenNow })} /></Row>
            {!!d.menu.grouped && rows.map((r) => {
              const own = groupOf[r.id] ?? ''
              const names = GROUPS.map((g) => tx(g))
              if (own && !names.includes(own)) names.push(own)
              return (
                <Row key={r.id} label={t('Group of {name}', { name: r.title })}>
                  <Select aria-label={t('Group of {name}', { name: r.title })} value={own} onChange={(e) => setGroup(r.id, e.target.value)}
                    options={[{ value: '', label: t('Its usual group') }, ...names.map((n) => ({ value: n, label: n }))]} />
                </Row>
              )
            })}
            <Row label={t('Where the menu is')}>
              <Select aria-label={t('Where the menu is')} value={d.menu.menuStyle ?? ''} onChange={(e) => setMenu({ menuStyle: (e.target.value || undefined) as MenuChoices['menuStyle'], hidden: hiddenNow })}
                options={[{ value: '', label: scope === 'everyone' ? t('The look’s own') : t('As set for everyone') }, { value: 'side', label: t('Side') }, { value: 'top', label: t('Top') }, { value: 'both', label: t('Side and top') }]} />
            </Row>
            <Row label={t('Fold the side menu')} desc={t('On a wide window.')}>
              <Switch label={t('Fold the side menu')} checked={folded} onChange={(sideFolded) => setMenu({ sideFolded, hidden: hiddenNow })} />
            </Row>
            {folded && (
              <Row label={t('When folded')}>
                <Segmented label={t('When folded')} value={d.menu.foldedShows ?? d.menu.inForce?.foldedShows ?? 'icons'} onChange={(foldedShows: 'icons' | 'nothing') => setMenu({ foldedShows, hidden: hiddenNow })}
                  options={[{ value: 'icons', label: t('Keep the icons') }, { value: 'nothing', label: t('Hide it') }]} />
              </Row>
            )}
            <Row label={t('When the entries don’t all fit')}>
              <Segmented label={t('When the entries don’t all fit')} value={d.menu.overflow === 'scroll' ? 'scroll' : 'more'} onChange={(overflow) => setMenu({ overflow, hidden: hiddenNow })}
                options={[{ value: 'more', label: t('Under More') }, { value: 'scroll', label: t('Scroll') }]} />
            </Row>
          </Section>
        )}
        <div className="panel-actions">
          <Button variant="ghost" disabled={!history.past.length} onClick={undo}>{t('Undo')}</Button>
          <Button variant="ghost" disabled={!history.future.length} onClick={redo}>{t('Redo')}</Button>
          <Button variant="ghost" onClick={() => void putBack()}>{lookName ? t('Reset to {look}', { look: lookName }) : t('Put back the original')}</Button>
        </div>
      </fieldset>
      <SaveBar dirty={editable && (d.changed.length > 0 || d.menuChanged)} busy={busy} save={() => void save()} discard={() => setHistory(startHistory(first))} />
    </>
  )
}
