// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The editor's dialogs for a page: a section's properties, adding one from the catalogue, the ready-made presets, what
// the draft looks like and what it changes. The catalogue's own words describe its components and properties.
import { useEffect, useState } from 'react'
import { t } from '../../i18n'
import { PageView } from '../../sdui/PageView'
import type { Document, MenuEntry } from '../../sdui/screens'
import { useDevice } from '../../sdui/useDevice'
import { Button } from '../../ui/Button'
import { Field, Input, Select, Textarea } from '../../ui/Field'
import { ask, Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import {
  applyScreenPreset, diffScreen, getScreenCatalogue, listLibraries, listScreenPresets, previewScreenDraft,
  type Library, type ScreenRequest,
} from '../api/client.generated'
import { useReload } from '../forms'
import { useSession } from '../session'
import { Spinner, Tick } from '../ui/parts'
import { why } from '../words'
import { addable, catalogueOf, editable, entriesOf, entryName, filled, newId, presetsFor, setValue, sourcesFor, type Catalogue, type Doc, type Entry, type Preset, type PropSpec, appPlace, placedAs, placementOf } from './pageDoc'

type Values = Record<string, unknown>
const record = (v: unknown): Values => (v && typeof v === 'object' ? v as Values : {})

function useCatalogue() {
  const { http } = useSession()
  return useReload(async () => {
    const [said, libraries] = await Promise.all([getScreenCatalogue(http).then((r) => r.json()), listLibraries(http)])
    return { catalogue: catalogueOf(said), libraries: libraries.libraries }
  })
}

function Loading({ title, failed, close }: { title: string; failed: unknown; close: () => void }) {
  return <Dialog title={title} onClose={close}>{failed ? <p className="error" role="alert">{why(failed)}</p> : <Spinner />}</Dialog>
}

function Value({ spec, value, onChange, libraries, sections }: { spec: PropSpec; value: unknown; onChange: (v: unknown) => void; libraries: Library[]; sections: Entry[] }) {
  const label = spec.label || spec.name
  const text = typeof value === 'string' ? value : ''
  if (spec.type === 'bool') return <Tick checked={Boolean(value ?? spec.default)} onChange={onChange} title={label} />
  if (spec.type === 'enumList') {
    const on = Array.isArray(value) ? value as string[] : Array.isArray(spec.default) ? spec.default as string[] : []
    return (
      <fieldset>
        <legend>{label}</legend>
        {(spec.options ?? []).map((o) => <Tick key={o.value} checked={on.includes(o.value)} title={o.label} onChange={(yes) => onChange(yes ? [...on, o.value] : on.filter((x) => x !== o.value))} />)}
      </fieldset>
    )
  }
  return (
    <Field label={label} hint={spec.help} required={spec.required}>
      {spec.type === 'enum' || spec.type === 'library' || spec.type === 'section' ? (
        <Select value={value === undefined ? '' : String(value)} onChange={(e) => onChange(e.target.value)} options={[
          { value: '', label: spec.type === 'library' ? t('Any library') : t('As it comes') },
          ...(spec.type === 'library' ? libraries.map((l) => ({ value: String(l.id), label: l.name }))
            : spec.type === 'section' ? sections.map((s) => ({ value: s.id, label: entryName(s) }))
            : spec.options ?? []),
        ]} />
      ) : spec.type === 'int' || spec.type === 'number' ? (
        <Input type="number" min={spec.min} max={spec.max} step={spec.type === 'int' ? 1 : 'any'} value={typeof value === 'number' ? value : ''}
          placeholder={spec.default === undefined ? undefined : String(spec.default)} onChange={(e) => onChange(e.target.value === '' ? undefined : Number(e.target.value))} />
      ) : spec.type === 'stringList' ? (
        <Textarea rows={3} value={Array.isArray(value) ? value.join('\n') : ''} onChange={(e) => onChange(e.target.value ? e.target.value.split('\n') : undefined)} />
      ) : spec.type === 'markdown' ? (
        <Textarea rows={4} maxLength={spec.maxLength} value={text} onChange={(e) => onChange(e.target.value)} />
      ) : (
        <Input maxLength={spec.maxLength} value={text} onChange={(e) => onChange(e.target.value)} />
      )}
    </Field>
  )
}

/** A section's properties and where its items come from. `done` gets the changed section; nothing is saved here. */
export function SectionDialog({ section, doc, kind, done, close }: { section: Entry; doc: Doc; kind: string; done: (s: Entry) => void; close: () => void }) {
  const { value, failed } = useCatalogue()
  const [props, setProps] = useState<Values>(record(section.props))
  const [source, setSource] = useState<Values>(record(section.source))
  const [locked, setLocked] = useState(section.locked === true)
  const title = t('Edit “{name}”', { name: entryName(section) })
  if (!value) return <Loading title={title} failed={failed} close={close} />
  const { catalogue, libraries } = value
  const component = catalogue.components.find((c) => c.type === section.component)
  const sources = sourcesFor(component, catalogue.sources, kind)
  const from = catalogue.sources.find((s) => s.type === source.type)
  const sections = entriesOf(doc, '').filter((s) => s.id !== section.id)
  const specs = component?.props ?? []
  const kept = specs.some((s) => !editable(s, props[s.name])) || (from?.params ?? []).some((s) => !editable(s, source[s.name]))
  const finish = () => {
    const next: Entry = { ...section, props }
    if (source.type) next.source = source; else delete next.source
    if (locked) next.locked = true; else delete next.locked
    done(next)
  }
  return (
    <Dialog title={title} description={component?.description} onClose={close}
      actions={<><Button onClick={close}>{t('Cancel')}</Button><Button variant="primary" disabled={component?.data === 'required' && !source.type} onClick={finish}>{t('Done')}</Button></>}>
      {specs.filter((s) => editable(s, props[s.name])).map((s) => <Value key={s.name} spec={s} value={props[s.name]} libraries={libraries} sections={sections} onChange={(v) => setProps((was) => setValue(was, s.name, v))} />)}
      {(sources.length > 0 || !!source.type) && (
        <Field label={t('Where its items come from')} hint={from?.description}>
          <Select value={String(source.type ?? '')} onChange={(e) => setSource(e.target.value ? { type: e.target.value } : {})} options={[
            ...(component?.data === 'required' ? [] : [{ value: '', label: t('Nowhere') }]),
            ...sources.map((s) => ({ value: s.type, label: s.label })),
            // What is there now stays choosable, even from a module that is off.
            ...(source.type && !sources.some((s) => s.type === source.type) ? [{ value: String(source.type), label: from?.label ?? String(source.type) }] : []),
          ]} />
        </Field>
      )}
      {(from?.params ?? []).filter((s) => editable(s, source[s.name])).map((s) => <Value key={String(source.type) + s.name} spec={s} value={source[s.name]} libraries={libraries} sections={sections} onChange={(v) => setSource((was) => setValue(was, s.name, v))} />)}
      <Tick checked={locked} onChange={setLocked} title={t('Keep people from hiding or moving it')} />
      {(kept || !component) && <p className="muted">{t('Some settings of this section can’t be changed here. They are kept as they are.')}</p>}
    </Dialog>
  )
}

/** Chooses a component from the catalogue and gives a new section of it, to be filled in. */
export function AddSection({ doc, kind, add, close }: { doc: Doc; kind: string; add: (s: Entry) => void; close: () => void }) {
  const { value, failed } = useCatalogue()
  const [chosen, setChosen] = useState('')
  if (!value) return <Loading title={t('Add a section')} failed={failed} close={close} />
  const { catalogue } = value
  const fits = (c: Catalogue['components'][number]) => c.data !== 'required' || sourcesFor(c, catalogue.sources, kind).length > 0
  const list = addable(catalogue).filter(fits)
  const component = list.find((c) => c.type === chosen) ?? list[0]
  const make = () => {
    if (!component) return
    const section: Entry = { id: newId(doc, component.type), component: component.type, props: {} }
    if (component.data === 'required') section.source = { type: sourcesFor(component, catalogue.sources, kind)[0].type }
    add(section)
  }
  return (
    <Dialog title={t('Add a section')} onClose={close}
      actions={<><Button onClick={close}>{t('Cancel')}</Button><Button variant="primary" disabled={!component} onClick={make}>{t('Next')}</Button></>}>
      <Field label={t('Kind of section')} hint={component?.description}>
        <Select value={component?.type ?? ''} onChange={(e) => setChosen(e.target.value)} options={list.map((c) => ({ value: c.type, label: c.label }))} />
      </Field>
    </Dialog>
  )
}

/** The ready-made pages and sections that fit this page. One is kept as the draft. */
export function Presets({ page, kind, applied, close }: { page: string; kind: string; applied: () => void; close: () => void }) {
  const { http } = useSession()
  const { value, failed } = useReload(async () => (await (await listScreenPresets(http)).json() as { presets: Preset[] }).presets)
  const [busy, setBusy] = useState('')
  if (!value) return <Loading title={t('Ready-made')} failed={failed} close={close} />
  const list = presetsFor(value, kind)
  const apply = async (p: Preset) => {
    if (p.kind === 'page' && !await ask({ title: t('Put “{name}” in place of this page?', { name: p.label }), body: t('It is kept as a draft. Nobody else sees it until you publish it.'), confirm: t('Replace the draft') })) return
    setBusy(p.id)
    try { await applyScreenPreset(http, p.id, { page, publish: false }); toast(t('Kept as a draft')); applied() } catch (e) { toast(why(e), { tone: 'danger' }); setBusy('') }
  }
  return (
    <Dialog title={t('Ready-made')} onClose={close}>
      {!list.length && <p className="muted">{t('There is nothing ready-made for this kind of page.')}</p>}
      <ul className="srv-list">{list.map((p) => (
        <li key={p.id}>
          <b><bdi>{p.label}</bdi></b> <span className="set-pill">{p.kind === 'page' ? t('Whole page') : t('Section')}</span>
          {p.description && <p className="muted">{p.description}</p>}
          <Button size="sm" busy={busy === p.id} aria-label={t('Use “{name}”', { name: p.label })} onClick={() => void apply(p)}>{t('Use')}</Button>
        </li>
      ))}</ul>
    </Dialog>
  )
}

function useRequest(): () => ScreenRequest {
  const d = useDevice()
  return () => ({
    platform: d.platform, formFactor: d.formFactor, locale: d.locale, capabilities: d.capabilities, nativeViews: d.views,
    width: Math.round(window.innerWidth), height: Math.round(window.innerHeight), scalePercent: Math.round((window.devicePixelRatio || 1) * 100),
  })
}

// The devices a draft can be tried as, with the window each is taken to have.
const SHAPES = { phone: [390, 844], tablet: [820, 1180], tv: [1920, 1080] } as const
type Shape = '' | keyof typeof SHAPES

/** The saved draft, or what is in use, as it looks on this device or another kind. Nothing on it can be pressed. */
export function Preview({ page, close }: { page: string; close: () => void }) {
  const { http } = useSession()
  const own = useDevice()
  const request = useRequest()
  const [shape, setShape] = useState<Shape>('')
  const device = shape ? { ...own, formFactor: shape as typeof own.formFactor } : own
  const { value, failed, reload } = useReload(async () => {
    const as = shape ? { ...request(), formFactor: device.formFactor, width: SHAPES[shape][0], height: SHAPES[shape][1] } : request()
    return (await previewScreenDraft(http, page, as)).json() as Promise<unknown>
  })
  useEffect(() => { reload() }, [shape]) // eslint-disable-line react-hooks/exhaustive-deps
  return (
    <Dialog title={t('Preview')} size="wide" onClose={close}>
      <Field label={t('Shown on')}>
        <Select value={shape} onChange={(e) => setShape(e.target.value as Shape)} options={[{ value: '', label: t('This device') }, { value: 'phone', label: t('Phone') }, { value: 'tablet', label: t('Tablet') }, { value: 'tv', label: t('Television') }]} />
      </Field>
      {!value ? (failed ? <p className="error" role="alert">{why(failed)}</p> : <Spinner />)
        : page === 'menu' ? <ol>{((value as { items?: MenuEntry[] }).items ?? []).map((x) => <li key={x.id}><bdi>{x.label}</bdi></li>)}</ol>
        : <div className="set-preview"><PageView doc={value as Document} device={device} /></div>}
    </Dialog>
  )
}

type Patch = { op: string; path: string; node?: { id?: string; type?: string; props?: Values } }
const named = (p: Patch) => filled(String(p.node?.props?.title ?? '')) || String(p.node?.type || p.path.replace(/^#/, '').split('/')[0])
const change = (p: Patch) => {
  if (p.path.startsWith('/') && p.path !== '/root') return t('The page’s own settings change')
  const name = named(p)
  if (p.op === 'add') return t('Added: {name}', { name })
  if (p.op === 'remove') return t('Taken out: {name}', { name })
  if (p.op === 'move') return t('Moved: {name}', { name })
  return t('Changed: {name}', { name })
}

/** What publishing the draft would change on this device. */
export function Changes({ page, close }: { page: string; close: () => void }) {
  const { http } = useSession()
  const request = useRequest()
  const { value, failed } = useReload(async () => (await (await diffScreen(http, page, { device: request() })).json() as { patches: Patch[] }).patches)
  return (
    <Dialog title={t('What the draft changes')} onClose={close}>
      {!value ? (failed ? <p className="error" role="alert">{why(failed)}</p> : <Spinner />)
        : !value.length ? <p role="status">{t('Nothing changes on this device.')}</p>
        : <ul>{value.map((p, i) => <li key={i}>{change(p)}</li>)}</ul>}
    </Dialog>
  )
}

/** A menu entry: its name in the menu and where it sits; a new one is a library or a place in the app. */
export function MenuEntryDialog({ entry, doc, done, close }: { entry?: Entry; doc: Doc; done: (e: Entry) => void; close: () => void }) {
  const { http } = useSession()
  const libraries = useReload(async () => (await listLibraries(http)).libraries)
  const [type, setType] = useState('library')
  const [library, setLibrary] = useState('')
  const [route, setRoute] = useState('')
  const [label, setLabel] = useState(String(entry?.label ?? ''))
  const was = entry ? placementOf(entry) : ''
  const [where, setWhere] = useState(was ?? 'differs')
  const ready = !!entry || (type === 'library' ? !!library : appPlace(route) && !!label.trim())
  const finish = () => {
    let next: Entry = entry ? { ...entry } : type === 'library'
      ? { id: newId(doc, 'library'), type, library: Number(library) }
      : { id: newId(doc, label), type: 'route', route }
    if (label.trim()) next.label = label.trim(); else delete next.label
    if (where !== 'differs') next = placedAs(next, where)
    done(next)
  }
  return (
    <Dialog title={entry ? t('Edit “{name}”', { name: entryName(entry) }) : t('Add an entry')} onClose={close}
      actions={<><Button onClick={close}>{t('Cancel')}</Button><Button variant="primary" disabled={!ready} onClick={finish}>{t('Done')}</Button></>}>
      {!entry && (
        <Field label={t('Opens')}>
          <Select value={type} onChange={(e) => setType(e.target.value)} options={[{ value: 'library', label: t('Library') }, { value: 'route', label: t('Place in the app') }]} />
        </Field>
      )}
      {!entry && type === 'library' && (
        <Field label={t('Library')}>
          <Select value={library} onChange={(e) => setLibrary(e.target.value)} options={[{ value: '', label: t('Choose…') }, ...(libraries.value ?? []).map((l) => ({ value: String(l.id), label: l.name }))]} />
        </Field>
      )}
      {!entry && type === 'route' && (
        <Field label={t('Place in the app')} hint={t('An address of this app, beginning with /.')}>
          <Input dir="ltr" value={route} maxLength={300} onChange={(e) => setRoute(e.target.value)} />
        </Field>
      )}
      <Field label={t('Name in the menu')}><Input value={label} maxLength={80} onChange={(e) => setLabel(e.target.value)} /></Field>
      <Field label={t('Where it sits')}>
        <Select value={where} onChange={(e) => setWhere(e.target.value)} options={[
          ...(was === null ? [{ value: 'differs', label: t('As now, different on each device') }] : []),
          { value: '', label: t('As usual') }, { value: 'primary', label: t('In the menu') }, { value: 'more', label: t('Under More') }, { value: 'end', label: t('At the end') }, { value: 'hidden', label: t('Hidden') },
        ]} />
      </Field>
    </Dialog>
  )
}
