// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState } from 'react'
import { loadViews } from '../../views/catalog'
import { viewPath } from '../../views/bridge'
import { ModuleChannel } from './Channels'
import { Link, useLocation, useNavigate } from 'react-router-dom'
import { date, t } from '../../../i18n'
import { IconLeft } from '../../../icons'
import { Button } from '../../../ui/Button'
import { Field, Input, Switch } from '../../../ui/Field'
import { ask, Dialog } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import {
  agreeToUpdate, declineUpdate, getModuleNotices, listModuleKinds, nameModuleKind, rollBackModule, setModule, setModuleUpdates, takeBackAcceptance,
  type ModuleKind, type ModuleRefusal, type ModuleReleaseStatus, type StoreModule,
} from '../../api/client.generated'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, PageHead, Row, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { attempt, useModules, type Modules } from './data'
import { mainOffer, pick, shownAs, storeName, type Item } from './list'
import { Pictures } from './Pictures'
import { InstallAgain, OnOff, useTrouble } from './Start'
import { AgreeDialog, Asks, megabytes, ModuleIcon, Note, Notes, RemoveDialog, StatePill, useInstall, Working } from './parts'
import { WaivedBanner } from './WaivedBanner'

const refusal = (r: ModuleRefusal): string => {
  switch (r) {
    case 'no-build': return t('It has no build for this system.')
    case 'newer-server': return t('It needs a newer version of the server.')
    case 'older-server': return t('It was made for an older server.')
    case 'withdrawn': return t('Its makers took it back because it isn’t safe.')
    case 'fork': return t('Whoever runs this computer allows modules only from the maker this server knows.')
    default: return t('It can’t be installed here.')
  }
}
const status = (s: ModuleReleaseStatus): string => {
  switch (s) {
    case 'beta': return t('Beta')
    case 'experimental': return t('Experimental')
    case 'incomplete': return t('Not finished')
    default: return ''
  }
}

export const Back = () => <Link to="/settings/modules" className="back-link"><IconLeft size={18} /><span>{t('Modules')}</span></Link>

export function ModulePage({ id }: { id: string }) {
  const modules = useModules()
  const item = modules.list?.find((i) => i.id === id)
  if (!modules.list) return <><Back />{modules.failed ? <LoadFailed what={t('This module')} why={why(modules.failed)} retry={modules.reload} /> : <Spinner />}</>
  if (!item) return <><Back /><WaivedBanner waived={modules.waived} /><PageHead title={t('This module isn’t here')} desc={t('It isn’t installed, and no store in use offers it.')} /></>
  return <><Back /><WaivedBanner waived={modules.waived} /><Page item={item} modules={modules} /></>
}

type Open = 'remove' | 'agree' | 'permissions' | 'licences' | ''

function Page({ item, modules }: { item: Item; modules: Modules }) {
  const { http } = useSession()
  const go = useNavigate()
  const { install, busy, dialog, channelOf } = useInstall(modules)
  const { caught, dialog: trouble } = useTrouble(modules)
  const [open, setOpen] = useState<Open>('')
  const [doing, setDoing] = useState('')
  const m = item.here, managed = item.managed, pending = managed?.pending
  const offer = mainOffer(item), newest = pick(offer, channelOf(item.id))
  const off = !!modules.working || !!doing
  const act = async (what: string, call: () => Promise<unknown>, done?: string) => { setDoing(what); await attempt(call, done); setDoing(''); modules.reload() }
  const back = async () => {
    if (await ask({ title: t('Go back to version {version}?', { version: managed!.previous! }), body: t('{name} stays at that version until you let it update again. An older version may lack security fixes.', { name: item.name }), confirm: t('Go back'), danger: true })) await act('back', () => rollBackModule(http, item.id), t('{name} went back to version {version}', { name: item.name, version: managed!.previous! }))
  }
  const official = item.offers.find((o) => modules.stores.some((s) => s.official && s.id === o.store))
  const elsewhere = m && official?.otherMaker ? official : undefined
  const latest = managed?.latest && offer?.versions.find((v) => v.version === managed.latest)
  const store = storeName(modules.stores, managed?.store)
  const channel = modules.channels?.modules.find((x) => x.id === item.id)
  // The part the address names, once it is drawn.
  const { hash } = useLocation()
  const drawn = !!channel
  useEffect(() => { if (drawn && hash === '#channel') document.getElementById('channel')?.scrollIntoView() }, [drawn, hash])
  return (
    <>
      <PageHead title={item.name} desc={item.summary}
        actions={m ? <OnOff m={m} modules={modules} /> : newest && <Button variant="primary" busy={busy === item.id} disabled={off} onClick={() => void install(offer)}>{t('Install')}</Button>} />
      <div className="mod-head"><ModuleIcon item={item} big />{m && <StatePill m={m} />}{offer && !pending && newest && status(newest.status) && <span className="set-pill warn">{status(newest.status)}</span>}</div>
      <Working task={modules.working} />
      {m && managed?.damaged && <Note tone="danger" title={t('{name} is damaged', { name: item.name })} action={<InstallAgain m={m} modules={modules} />}><bdi>{managed.damaged}</bdi><br />{t('It stays stopped until it’s installed again.')}</Note>}
      {m?.enabled && m.why && !managed?.damaged && <Note tone={m.state === 'disabled' ? 'danger' : 'warn'} title={t('{name} says', { name: item.name })}>{m.why}</Note>}
      {managed?.withdrawn && <Note tone="danger" title={t('Its makers took this version back')}>{managed.withdrawn}</Note>}
      {managed?.needsUpdate && <Note tone="warn" title={t('It was made for another version of the server')}>{t('It stays off until it’s updated.')}</Note>}
      {pending && <Note title={t('Version {version} asks for more', { version: pending.version })} action={<>
        <Button size="sm" variant="primary" disabled={off} onClick={() => setOpen('agree')}>{t('Look at it')}</Button>
        <Button size="sm" disabled={off} busy={doing === 'decline'} onClick={() => void act('decline', () => declineUpdate(http, item.id), t('{name} stays as it is', { name: item.name }))}>{t('Not now')}</Button>
      </>}>{t('The version you have keeps running until you agree.')}</Note>}
      {!pending && latest && <Note title={managed.pinned ? t('Version {version} is out, and this one is kept', { version: latest.version }) : t('Version {version} is ready', { version: latest.version })}
        action={<Button size="sm" variant="primary" disabled={off} busy={busy === item.id} onClick={() => void install(offer, latest)}>{t('Update')}</Button>} />}
      {!!managed?.accepted.length && <Note tone="warn" title={t('It runs because someone accepted a risk')} action={<Button size="sm" disabled={off} busy={doing === 'take'} onClick={() => void act('take', () => takeBackAcceptance(http, item.id), t('That is taken back'))}>{t('Take that back')}</Button>}>
        {managed.previous ? t('Taking it back brings version {version} back.', { version: managed.previous }) : t('Taking it back turns the module off.')}</Note>}
      {managed?.failed.map((f) => <Note key={f.version} tone="warn" title={t('Version {version} kept failing here', { version: f.version })}>{f.why}</Note>)}

      {m && <p className="mod-more"><Link to={'/settings/module-settings/' + encodeURIComponent(item.id)}>{t('Settings of {name}', { name: item.name })}</Link>{channel && <a href="#channel">{t('Release channel')}</a>}</p>}
      {m?.enabled && <Views module={item.id} />}
      {channel && modules.channels && <ModuleChannel module={channel} channels={modules.channels} off={off} changed={modules.reload} follow={modules.follow} />}
      {offer && <Pictures id={item.id} offer={offer} />}
      {(latest || newest) && <Section title={t('What’s new in {version}', { version: (latest || newest)!.version })}><Notes text={(latest || newest)!.changelog} /></Section>}
      {m ? (
        <Section title={t('What it may do')} actions={m.asks.some((a) => a.optional) && <Button size="sm" disabled={off} onClick={() => setOpen('permissions')}>{t('Change')}</Button>}>
          <Asks asks={m.asks.filter((a) => !a.optional || m.grants.includes(a.capability))} />
        </Section>
      ) : newest && (
        <Section title={t('What it asks for')} desc={t('You see these in plain words, and agree to them, before it’s turned on.')}>
          {newest.capabilities.length ? <ul className="mod-tags">{newest.capabilities.map((c) => <li key={c} className="set-pill"><bdi>{c}</bdi></li>)}</ul> : <p className="muted">{t('It asks for nothing.')}</p>}
        </Section>
      )}
      {m && <Uses title={t('Built on')} ids={m.builtOn} modules={modules} />}
      {m && <Uses title={t('Used by')} ids={m.usedBy} modules={modules} />}
      <Section title={t('Details')}>
        <dl className="app-facts">
          {m && <div><dt>{t('Version')}</dt><dd><bdi>{channel?.shown ?? m.version}</bdi></dd></div>}
          {(store || m) && <div><dt>{t('Came from')}</dt><dd>{store ?? t('A file')}</dd></div>}
          {newest && <div><dt>{t('Newest')}</dt><dd><bdi>{shownAs(newest)}</bdi>{newest.publishedAt && ` · ${date(newest.publishedAt, { dateStyle: 'medium' })}`}</dd></div>}
          {newest?.size !== undefined && <div><dt>{t('Download')}</dt><dd>{megabytes(newest.size)}</dd></div>}
          {offer?.repo && <div><dt>{t('Source')}</dt><dd><bdi>{offer.repo}</bdi></dd></div>}
          {offer && <div><dt>{t('Signed with')}</dt><dd><bdi className="mod-key">{offer.fingerprint}</bdi></dd></div>}
        </dl>
      </Section>
      {m && managed && (
        <Section title={t('Manage')}>
          <Row label={t('Update by itself')} desc={t('New versions are installed as they come out. One that asks for more waits for you.')}>
            <Switch label={t('Update by itself')} checked={managed.autoUpdate} disabled={off} onChange={(v) => void act('auto', () => setModuleUpdates(http, item.id, { autoUpdate: v }))} />
          </Row>
          <Row label={t('Keep this version')} desc={t('It isn’t updated, not even with all the others.')}>
            <Switch label={t('Keep this version')} checked={managed.pinned} disabled={off} onChange={(v) => void act('pin', () => setModuleUpdates(http, item.id, { pinned: v }))} />
          </Row>
          {managed.previous && <Row label={t('Go back to version {version}', { version: managed.previous })} desc={t('The version before is still on this server.')}><Button size="sm" disabled={off} busy={doing === 'back'} onClick={() => void back()}>{t('Go back')}</Button></Row>}
          {elsewhere && <Row label={t('Go back to the official version')} desc={t('This one was made by someone else than the module in the official store.')}><Button size="sm" disabled={off || !pick(elsewhere)} onClick={() => void install(elsewhere)}>{t('Use the official version')}</Button></Row>}
          <Kinds module={item.id} />
          <Row label={t('Third-party licenses')} desc={t('What the module is made of, and under which terms.')}><Button size="sm" onClick={() => setOpen('licences')}>{t('Read licenses')}</Button></Row>
          <Row label={t('What happened')} desc={t('Every change to this module, and who made it.')}><Link to={'/settings/modules/history?module=' + encodeURIComponent(item.id)}>{t('Open')}</Link></Row>
          <Row label={t('Remove')} desc={t('You can keep its data for later.')}><Button size="sm" variant="danger" disabled={off} onClick={() => setOpen('remove')}>{t('Remove {name}', { name: item.name })}</Button></Row>
        </Section>
      )}
      {item.offers.map((o) => <Versions key={o.store} offer={o} from={item.offers.length > 1 ? storeName(modules.stores, o.store) : undefined} now={m?.version} off={off} install={(v) => void install(o, v)} />)}

      {dialog}
      {trouble}
      {open === 'remove' && m && <RemoveDialog m={m} close={() => setOpen('')} done={() => go('/settings/modules')} />}
      {open === 'licences' && <Licences id={item.id} name={item.name} close={() => setOpen('')} />}
      {open === 'permissions' && m && <AgreeDialog title={t('What {name} may do', { name: item.name })} words={t('Leave out what you don’t want it to do.')} version={m.version} asks={m.asks} granted={m.grants} reload={modules.reload} confirm={t('Save')} close={() => setOpen('')}
        send={async (grants, version) => { try { await setModule(http, m.id, { enabled: m.enabled, version, grants }); toast(t('Saved')); modules.reload() } catch (e) { if (!caught(m, e)) throw e } }} />}
      {open === 'agree' && m && pending && <AgreeDialog title={t('Update {name} to {version}?', { name: item.name, version: pending.version })} words={t('The new version asks for this.')} version={pending.version} asks={pending.asks} granted={m.grants} fresh={pending.new} reload={modules.reload} confirm={t('Agree and update')} close={() => setOpen('')}
        send={async (grants, version) => { try { await agreeToUpdate(http, m.id, { version, grants }); toast(t('{name} is now version {version}', { name: item.name, version })); modules.reload() } catch (e) { if (!caught(m, e)) throw e } }} />}
    </>
  )
}

/** Other modules this one has to do with, each a link to its page. One no list knows is named by its id. */
function Uses({ title, ids, modules }: { title: string; ids: string[]; modules: Modules }) {
  if (!ids.length) return null
  return (
    <Section title={title}>
      {ids.map((id) => <Row key={id} label={<Link to={'/settings/modules/' + encodeURIComponent(id)}><bdi>{modules.list?.find((i) => i.id === id)?.name ?? id}</bdi></Link>} />)}
    </Section>
  )
}

/** The pages the module brings, to open from here. */
function Views({ module }: { module: string }) {
  const { http } = useSession()
  const all = useReload(() => loadViews(http))
  const pages = all.value?.modules.find((v) => v.module === module)?.views.filter((v) => v.display === 'page') ?? []
  if (!pages.length) return null
  return (
    <Section title={t('Its pages')}>
      {pages.map((v) => <Row key={v.name} label={<Link to={viewPath(module, v.name, {})}>{v.title || v.name}</Link>} />)}
    </Section>
  )
}

function Versions({ offer, from, now, off, install }: { offer: StoreModule; from?: string; now?: string; off: boolean; install: (v: StoreModule['versions'][number]) => void }) {
  return (
    <Section title={from ? t('Versions from {store}', { store: from }) : t('All versions')}>
      {offer.versions.map((v) => {
        const same = v.version === now && !offer.otherMaker
        return (
          <Row key={v.version} label={<><bdi>{shownAs(v)}</bdi>{same && <span className="set-pill live">{t('In use')}</span>}{status(v.status) && <span className="set-pill">{status(v.status)}</span>}</>}
            desc={<>{v.publishedAt && date(v.publishedAt, { dateStyle: 'medium' })}{v.refused && <span className="mod-why"> {refusal(v.refused)}</span>}{!same && v.warnings.map((w) => <span key={w.risk} className="mod-why"> {w.detail}</span>)}</>}>
            {!same && !v.refused && <Button size="sm" disabled={off} aria-label={now ? t('Use version {version}', { version: v.version }) : t('Install version {version}', { version: v.version })} onClick={() => install(v)}>{now ? t('Use this version') : t('Install')}</Button>}
          </Row>
        )
      })}
    </Section>
  )
}

function Licences({ id, name, close }: { id: string; name: string; close: () => void }) {
  const { http } = useSession()
  const text = useReload(() => getModuleNotices(http, id))
  return (
    <Dialog title={t('{name}: licenses', { name })} size="wide" onClose={close}>
      {text.failed && !text.value ? <LoadFailed what={t('The licenses')} why={why(text.failed)} retry={text.reload} /> : !text.value ? <Spinner />
        : text.value.text ? <pre className="lic-text" tabIndex={0} lang="en" dir="ltr" aria-label={t('Third-party licenses')}>{text.value.text}</pre>
        : <p>{t('This version lists no licenses.')}</p>}
    </Dialog>
  )
}

/** The kinds of library the module adds, which may be called something else here. */
function Kinds({ module }: { module: string }) {
  const { http } = useSession()
  const kinds = useReload(() => listModuleKinds(http))
  const [editing, setEditing] = useState<ModuleKind | null>(null)
  return (
    <>
      {kinds.value?.kinds.filter((k) => k.module === module).map((k) => (
        <Row key={k.id} label={t('Kind of library: {name}', { name: k.label })} desc={k.label !== k.moduleLabel ? t('The module calls it {name}.', { name: k.moduleLabel }) : undefined}>
          <Button size="sm" aria-label={t('Rename {name}', { name: k.label })} onClick={() => setEditing(k)}>{t('Rename')}</Button>
        </Row>
      ))}
      {editing && <KindDialog kind={editing} close={() => setEditing(null)} send={async (label) => { kinds.set(await nameModuleKind(http, editing.id, { label })) }} />}
    </>
  )
}

function KindDialog({ kind, close, send }: { kind: ModuleKind; close: () => void; send: (label: string) => Promise<void> }) {
  const [name, setName] = useState(kind.label)
  const [failure, setFailure] = useState('')
  const [busy, setBusy] = useState(false)
  useEffect(() => setFailure(''), [name])
  const go = async (label: string) => { setBusy(true); try { await send(label); close() } catch (e) { setFailure(why(e)); setBusy(false) } }
  return (
    <Dialog title={t('Rename {name}', { name: kind.label })} size="sm" onClose={close}>
      <form className="ui-dialog-form" noValidate onSubmit={(e) => { e.preventDefault(); void go(name.trim()) }}>
        <Field label={t('Name')} error={failure}><Input value={name} onChange={(e) => setName(e.target.value)} maxLength={60} autoFocus /></Field>
        <div className="actions app-actions">
          {kind.label !== kind.moduleLabel && <Button variant="ghost" disabled={busy} onClick={() => void go('')}>{t('Use the usual name')}</Button>}
          <Button variant="ghost" onClick={close}>{t('Cancel')}</Button>
          <Button type="submit" variant="primary" busy={busy}>{t('Save')}</Button>
        </div>
      </form>
    </Dialog>
  )
}
