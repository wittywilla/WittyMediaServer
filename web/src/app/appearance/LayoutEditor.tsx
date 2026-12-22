// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Where the parts of the app's frame are and how the menu is arranged, for one kind of device, all of one's own, or
// (an administrator) everyone. Every change can be undone; nothing is kept until Save.

import { useEffect, useState } from 'react'
import { t, tk, tx, said } from '../../i18n'
import { ArrangeList } from '../../sdui/ArrangeList'
import { useDevice } from '../../sdui/useDevice'
import { Button, LinkButton } from '../../ui/Button'
import { Segmented } from '../../ui/Choice'
import { Select, Switch } from '../../ui/Field'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { getMenuPersonal, getPlacements, renderMenu, resetMenuPersonal, resetPlacements, saveMenuPersonal, savePlacements } from '../api/client.generated'
import { useReload } from '../forms'
import { screenRequest } from '../screens/wire'
import { useMe, useSession } from '../session'
import { LoadFailed, PageHead, Row, SaveBar, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import { applyPreset, place, placementsToSave, PRESETS, scopeQuery, type Placements, type Region, type Scope } from './model.ts'
import '../../sdui/sdui.css'
import './appearance.css'

type Got = { experience?: string; look?: string; regions: Region[]; placements: Placements; own?: Placements | null; editable?: boolean }
type Entry = { id: string; title: string; hidden?: boolean }
type Menu = { order?: string[]; hidden?: string[]; grouped?: boolean; overflow?: string; density?: string; top?: string[] }
type Draft = { placements: Placements; changed: string[]; menu: Menu; menuChanged: boolean }

const DEVICES: [string, string][] = [['web', tk('Web browser')], ['desktop', tk('Computer app')], ['phone', tk('Phone')], ['tablet', tk('Tablet')], ['tv', tk('Television')], ['headset', tk('Headset')]]
const WORDS: Record<string, string> = {
  start: tk('Start side'), end: tk('End side'), top: tk('Top'), bottom: tk('Bottom'), side: tk('Side'), nav: tk('In the menu'), dock: tk('In the controls row'),
  floating: tk('Floating'), centre: tk('Centre'), billboard: tk('Billboard'), banner: tk('Banner'), carousel: tk('Carousel'), row: tk('Row'),
}
const PRESET_NAMES: Record<string, string> = { left: tk('Menu on the left'), top: tk('Menu on top'), right: tk('Menu on the right'), bottom: tk('Menu at the bottom'), calm: tk('Calm: no clock or key legend'), dockbottom: tk('Controls at the bottom') }
const word = (v: string) => (WORDS[v] ? tx(WORDS[v]) : v)

export function LayoutEditor() {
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
        <Row label={t('For')} desc={scope === 'everyone' ? t('Everyone gets the arrangement exactly as you see and save it here.') : undefined}>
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
    const [got, menu, kept] = await Promise.all([
      getPlacements(http, { formFactor }).then((r) => r.json() as Promise<Got>),
      renderMenu(http, screenRequest({ ...device, formFactor: formFactor as typeof device.formFactor })).then((r) => r.json() as Promise<{ personal?: { sections?: Entry[] } }>),
      getMenuPersonal(http, query).then((r) => r.json() as Promise<Menu>),
    ])
    return { got, entries: menu.personal?.sections ?? null, kept, round }
  })
  useEffect(() => { if (round) reload() }, [round, reload])
  if (failed && !value) return <LoadFailed what={t('The layout')} why={why(failed)} retry={reload} />
  if (!value || value.round !== round) return <Spinner />
  return <Editor key={round} {...value} formFactor={formFactor} scope={scope} again={() => setRound((n) => n + 1)} />
}

function Editor({ got, entries, kept, formFactor, scope, again }: { got: Got; entries: Entry[] | null; kept: Menu; formFactor: string; scope: Scope; again: () => void }) {
  const { http } = useSession()
  const query = scopeQuery(scope, formFactor)
  const [first] = useState<Draft>(() => ({ placements: got.placements ?? {}, changed: [], menu: kept, menuChanged: false }))
  const [history, setHistory] = useState<Draft[]>([])
  const [d, setD] = useState(first)
  const [busy, setBusy] = useState(false)
  // Only what is surely allowed can be changed: everyone's by an administrator (the scope is offered to no one else).
  const editable = scope === 'everyone' || got.editable === true
  const look = got.experience ?? got.look

  const change = (next: Draft) => { setHistory((h) => [...h.slice(-19), d]); setD(next) }
  const setRegion = (id: string, set: Parameters<typeof place>[3]) => change({ ...d, placements: place(got.regions, d.placements, id, set), changed: [...new Set([...d.changed, id])] })
  const setMenu = (menu: Menu) => change({ ...d, menu: { ...d.menu, ...menu }, menuChanged: true })
  const undo = () => { const was = history[history.length - 1]; if (!was) return; setHistory(history.slice(0, -1)); setD(was) }

  const save = async () => {
    setBusy(true)
    try {
      if (d.changed.length) await savePlacements(http, { placements: placementsToSave(scope, d.placements, got.own ?? {}, d.changed) }, { ...query, ...(scope === 'everyone' ? { look } : {}) })
      if (d.menuChanged) await saveMenuPersonal(http, { personal: d.menu as Record<string, unknown> }, query)
      toast(t('Saved'), { tone: 'ok' }); again()
    } catch (e) { toast(why(e), { tone: 'danger' }); setBusy(false) }
  }
  const putBack = async () => {
    if (!await ask({ title: t('Put the original back?'), body: scope === 'everyone' ? t('The layout and menu set for everyone are forgotten.') : t('Your own layout and menu here are forgotten.'), confirm: t('Put back'), danger: true })) return
    setBusy(true)
    try {
      await resetPlacements(http, { ...query, ...(scope === 'everyone' ? { look } : {}) })
      await resetMenuPersonal(http, query)
      toast(t('Put back'), { tone: 'ok' }); again()
    } catch (e) { toast(why(e), { tone: 'danger' }); setBusy(false) }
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
        <Section title={t('Parts of the frame')}>
          {got.regions.map((r) => {
            const p = d.placements[r.id] ?? {}
            const name = said(r.label)
            const shown = p.visible ?? !r.off
            return (
              <Row key={r.id} label={name} desc={r.locked ? t('Always shown') : undefined}>
                {!!r.positions?.length && <Select aria-label={t('{name}: place', { name })} value={p.position ?? ''} onChange={(e) => setRegion(r.id, { position: e.target.value })}
                  options={[...(p.position ? [] : [{ value: '', label: t('The look’s own') }]), ...r.positions.map((v) => ({ value: v, label: word(v) }))]} />}
                {!!r.styles?.length && <Select aria-label={t('{name}: style', { name })} value={p.style ?? ''} onChange={(e) => setRegion(r.id, { style: e.target.value })}
                  options={[...(p.style ? [] : [{ value: '', label: t('The look’s own') }]), ...r.styles.map((v) => ({ value: v, label: word(v) }))]} />}
                {!r.locked && <Switch label={t('Show {name}', { name })} checked={shown} onChange={(visible) => setRegion(r.id, { visible })} />}
              </Row>
            )
          })}
        </Section>
        {entries && (
          <Section title={t('Menu')} desc={t('Drag an entry by its handle, press the arrow keys on it, or use the Move buttons.')}>
            <ArrangeList rows={rows} label={t('Menu entries, in order')} canMove canHide onMove={move}
              onHidden={(id, hidden) => setMenu({ hidden: hidden ? [...hiddenNow, id] : hiddenNow.filter((x) => x !== id), order: rows.map((r) => r.id) })} />
            <Row label={t('Group entries under headings')}><Switch label={t('Group entries under headings')} checked={!!d.menu.grouped} onChange={(grouped) => setMenu({ grouped, hidden: hiddenNow })} /></Row>
            <Row label={t('When the entries don’t all fit')}>
              <Segmented label={t('When the entries don’t all fit')} value={d.menu.overflow === 'scroll' ? 'scroll' : 'more'} onChange={(overflow) => setMenu({ overflow, hidden: hiddenNow })}
                options={[{ value: 'more', label: t('Under More') }, { value: 'scroll', label: t('Scroll') }]} />
            </Row>
          </Section>
        )}
        <div className="panel-actions">
          <Button variant="ghost" disabled={!history.length} onClick={undo}>{t('Undo')}</Button>
          <Button variant="ghost" onClick={() => void putBack()}>{t('Put back the original')}</Button>
        </div>
      </fieldset>
      <SaveBar dirty={editable && (d.changed.length > 0 || d.menuChanged)} busy={busy} save={() => void save()} discard={() => { setD(first); setHistory([]) }} />
    </>
  )
}
