// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useMemo, useState } from 'react'
import { Link, Navigate, useLocation, useSearchParams } from 'react-router-dom'
import { date, t, tn } from '../../../i18n'
import { IconPlug, IconRefresh, IconSearch } from '../../../icons'
import { Button, LinkButton } from '../../../ui/Button'
import { Segmented, Tabs } from '../../../ui/Choice'
import { EmptyState } from '../../../ui/EmptyState'
import { Input, Select } from '../../../ui/Field'
import { ask } from '../../../ui/Overlay'
import { checkStores, forgetUpdateRun, getUpdateRun, undoUpdateRun, updateAllModules, type Module, type ModuleStore, type UpdateStepState } from '../../api/client.generated'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { useMe, useSession } from '../../session'
import { useTvMode } from '../../../tvmode/mode'
import { OwnModulePage } from '../ModuleFrame'
import { LoadFailed, NotFound, PageHead, Row, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { attempt, useModules, type Modules as Everything } from './data'
import { channelName, DefaultChannel } from './Channels'
import { FromFile } from './FromFile'
import { History } from './History'
import { Rooms } from './Rooms'
import { categoriesOf, hasUpdate, mainOffer, matching, NO_FILTER, pick, type Filter, type Item, type Shown } from './list'
import { ModulePage } from './ModulePage'
import { ModuleIcon, Note, RemoveDialog, StatePill, asleep, useInstall, Working } from './parts'
import { InstallAgain, OnOff } from './Start'
import { Stores } from './Stores'
import { PROTECTION } from './waived'
import { WaivedBanner } from './WaivedBanner'
import './modules.css'

type Tab = 'installed' | 'browse' | 'updates'

/** The module manager: /settings/modules, and below it a module, the other stores and what happened. */
export function Modules() {
  const below = useLocation().pathname.split('/').filter(Boolean).slice(2)
  const admin = useMe().role === 'admin'
  const tv = useTvMode()
  // The manager is an administrator's, at a computer or a phone. A module's own choices are everyone's.
  const own = below.length === 1 && !['store', 'stores', 'history', 'running'].includes(below[0]) && (!admin || tv)
  if (own) return <OwnModulePage key={below[0]} id={decodeURIComponent(below[0])} />
  if (!admin) return <Navigate replace to="/settings" />
  // The old store's addresses: its list, and a module's page with or without the store's name.
  if (below[0] === 'store') return <Navigate replace to={below.length > 1 ? '/settings/modules/' + below[below.length - 1] : '/settings/modules?tab=browse'} />
  if (below.length > 1) return <NotFound />
  switch (below[0]) {
    case undefined: return <Home />
    case 'stores': return <Stores />
    case 'history': return <History />
    case 'running': return <Rooms />
    default: return <ModulePage key={below[0]} id={decodeURIComponent(below[0])} />
  }
}

function Home() {
  const modules = useModules()
  const [params, setParams] = useSearchParams()
  const asked = params.get('tab')
  const tab: Tab = asked === 'browse' || asked === 'updates' ? asked : 'installed'
  const [file, setFile] = useState(false)
  const { list, failed, reload, working } = modules
  const waiting = list?.filter(hasUpdate).length ?? 0
  return (
    <>
      <PageHead title={t('Modules')} desc={t('Add to what this server can do, and keep it up to date.')}
        actions={<Button disabled={!!working} onClick={() => setFile(true)}>{t('Install from a file')}</Button>} />
      <WaivedBanner waived={modules.waived} />
      <Working task={working} />
      <Tabs label={t('Modules')} value={tab} panelId="modules-panel" onChange={(v) => setParams(v === 'installed' ? {} : { tab: v }, { replace: true })}
        items={[
          { value: 'installed', label: t('Installed') },
          { value: 'browse', label: t('Browse') },
          { value: 'updates', label: t('Updates'), badge: waiting ? <span className="set-pill live">{waiting}</span> : undefined },
        ]} />
      <div id="modules-panel" role="tabpanel" aria-label={tab === 'installed' ? t('Installed') : tab === 'browse' ? t('Browse') : t('Updates')}>
        {!list ? (failed ? <LoadFailed what={t('Modules')} why={why(failed)} retry={reload} /> : <Spinner />)
          : tab === 'installed' ? <Installed list={list} modules={modules} browse={() => setParams({ tab: 'browse' }, { replace: true })} />
          : tab === 'browse' ? <Browse list={list} modules={modules} />
          : <Updates list={list} modules={modules} />}
      </div>
      {tab !== 'browse' && modules.channels && <DefaultChannel channels={modules.channels} off={!!working} changed={reload} follow={modules.follow} />}
      <nav className="mod-more" aria-label={t('More about modules')}>
        <Link to="/settings/modules/stores">{t('Other stores')}</Link>
        <Link to={PROTECTION}>{t('Module protection')}</Link>
        <Link to="/settings/modules/running">{t('Running programs')}</Link>
        <Link to="/settings/modules/history">{t('What happened')}</Link>
      </nav>
      {file && <FromFile modules={modules} close={() => setFile(false)} />}
    </>
  )
}

const pageOf = (id: string) => '/settings/modules/' + encodeURIComponent(id)

function Name({ item }: { item: Item }) {
  return <span className="mod-name"><ModuleIcon item={item} /><Link className="mod-tap" to={pageOf(item.id)}><bdi>{item.name}</bdi></Link>{item.here && <bdi className="muted">{item.here.version}</bdi>}</span>
}

function Installed({ list, modules, browse }: { list: Item[]; modules: Everything; browse: () => void }) {
  const [removing, setRemoving] = useState<Module | null>(null)
  const here = list.filter((i) => i.here)
  if (!here.length) return <EmptyState icon={<IconPlug />} title={t('No modules yet')} text={t('Modules add things like games, discs or lyrics. Pick the ones you want.')} action={<Button variant="primary" onClick={browse}>{t('Browse modules')}</Button>} />
  return (
    <Section>
      {here.map((i) => {
        const m = i.here!, on = modules.channels?.modules.find((x) => x.id === i.id)
        return (
          <Row key={i.id} label={<><Name item={i} /> <StatePill m={m} />{hasUpdate(i) && <span className="set-pill live">{t('Update')}</span>}</>}
            desc={<>{i.summary}{on && <> · <Link className="mod-tap" to={pageOf(i.id) + '#channel'} aria-label={t('Release channel of {name}: {channel}', { name: i.name, channel: channelName(on.follows) })}>{channelName(on.follows)}</Link></>}{on?.waiting && <span className="mod-why"> {on.waiting.words}</span>}{i.managed?.damaged ? <span className="mod-why"> {t('{name} is damaged', { name: i.name })}: <bdi>{i.managed.damaged}</bdi></span> : m.why && m.enabled && !asleep(m) && <span className="mod-why"> {m.why}</span>}</>}>
            {i.managed?.damaged && <InstallAgain m={m} modules={modules} />}
            <OnOff m={m} modules={modules} />
            <Button size="sm" disabled={!!modules.working} aria-label={t('Remove {name}', { name: i.name })} onClick={() => setRemoving(m)}>{t('Remove')}</Button>
          </Row>
        )
      })}
      {removing && <RemoveDialog m={removing} close={() => setRemoving(null)} done={modules.reload} />}
    </Section>
  )
}

function Problems({ stores, reload }: { stores: ModuleStore[]; reload: () => void }) {
  const { http } = useSession()
  const [busy, setBusy] = useState(false)
  const bad = stores.filter((s) => s.enabled && s.problem)
  const again = async () => { setBusy(true); await attempt(() => checkStores(http)); setBusy(false); reload() }
  return bad.map((s) => (
    <Note key={s.id} tone="warn" title={t('{store} couldn’t be reached', { store: s.name })} action={<Button size="sm" busy={busy} onClick={() => void again()}>{t('Try again')}</Button>}>
      {s.problem}<br />{t('Your modules keep working.')}
    </Note>
  ))
}

function Browse({ list, modules }: { list: Item[]; modules: Everything }) {
  const [filter, setFilter] = useState<Filter>(NO_FILTER)
  const { install, busy, dialog, channelOf } = useInstall(modules)
  const set = (change: Partial<Filter>) => setFilter((f) => ({ ...f, ...change }))
  const shown = useMemo(() => matching(list, filter), [list, filter])
  const categories = useMemo(() => categoriesOf(list), [list])
  const filtered = !!filter.find.trim() || filter.shown !== 'all' || !!filter.category || !!filter.store
  const stores = modules.stores.filter((s) => s.enabled)
  const { http } = useSession()
  const [reading, setReading] = useState(false)
  const read = async () => { setReading(true); await attempt(() => checkStores(http)); setReading(false); modules.reload() }
  return (
    <>
      <Problems stores={modules.stores} reload={modules.reload} />
      <div className="mod-find" role="search">
        <Input type="search" aria-label={t('Find a module')} placeholder={t('Find a module')} value={filter.find} onChange={(e) => set({ find: e.target.value })} />
        <Segmented<Shown> label={t('Which modules')} value={filter.shown} onChange={(v) => set({ shown: v })}
          options={[{ value: 'all', label: t('All') }, { value: 'installed', label: t('Installed') }, { value: 'new', label: t('Not installed') }]} />
        {categories.length > 1 && <Select aria-label={t('Category')} value={filter.category} onChange={(e) => set({ category: e.target.value })} options={[{ value: '', label: t('Every category') }, ...categories.map((c) => ({ value: c, label: c }))]} />}
        {stores.length > 1 && <Select aria-label={t('Store')} value={filter.store} onChange={(e) => set({ store: e.target.value })} options={[{ value: '', label: t('Every store') }, ...stores.map((s) => ({ value: s.id, label: s.name }))]} />}
      </div>
      <p className="mod-count"><span role="status">{tn('{count} module', '{count} modules', shown.length)}</span>
        {filtered && <Button size="sm" variant="ghost" onClick={() => setFilter(NO_FILTER)}>{t('Clear search and filters')}</Button>}</p>
      {!shown.length ? <EmptyState icon={<IconSearch />} title={filtered ? t('No modules match') : t('Nothing to show yet')} text={filtered ? t('Try other words, or fewer filters.') : t('The store hasn’t been read yet. Check for updates to read it now.')}
        action={filtered ? undefined : <Button variant="primary" icon={<IconRefresh />} busy={reading} onClick={() => void read()}>{t('Check for updates')}</Button>} />
        : (
          <Section>
            {shown.map((i) => {
              const offer = mainOffer(i), version = pick(offer, channelOf(i.id))
              const from = stores.find((s) => s.id === offer?.store)
              return (
                <Row key={i.id} label={<><Name item={i} />{from && !from.official && <span className="set-pill warn">{t('From {store}', { store: from.name })}</span>}</>} desc={i.summary}>
                  {i.here ? <span className="set-pill">{t('Installed')}</span>
                    : version ? <Button size="sm" variant="primary" busy={busy === i.id} disabled={!!modules.working} aria-label={t('Install {name}', { name: i.name })} onClick={() => void install(offer)}>{t('Install')}</Button>
                    : <span className="muted">{t('Not for this server')}</span>}
                </Row>
              )
            })}
          </Section>
        )}
      {dialog}
    </>
  )
}

const stepName = (state: UpdateStepState): string => {
  switch (state) {
    case 'queued': return t('Waiting its turn')
    case 'working': return t('Updating')
    case 'done': return t('Updated')
    case 'waiting': return t('Waits for you to agree')
    case 'failed': return t('Didn’t work')
    case 'undone': return t('Went back')
    default: return state
  }
}

function Updates({ list, modules }: { list: Item[]; modules: Everything }) {
  const { http } = useSession()
  const { install, busy, dialog } = useInstall(modules)
  const [doing, setDoing] = useState('')
  const last = useReload(() => getUpdateRun(http))
  useChanges(['tasks'], last.reload)
  const due = list.filter(hasUpdate)
  const run = last.value?.run
  const act = async (what: string, call: () => Promise<unknown>) => { setDoing(what); await attempt(call); setDoing(''); modules.reload(); last.reload() }
  const looked = modules.stores.map((s) => s.checkedAt).filter((x): x is string => !!x).sort().pop()
  const undo = async () => {
    if (await ask({ title: t('Take the last updates back?'), body: t('Each module goes back to the version it had before. An older version may lack security fixes.'), confirm: t('Take them back'), danger: true })) await act('undo', async () => modules.follow(await undoUpdateRun(http)))
  }
  return (
    <>
      <Problems stores={modules.stores} reload={modules.reload} />
      <Section title={due.length ? tn('{count} update is ready', '{count} updates are ready', due.length) : looked ? t('Everything is up to date') : t('The store hasn’t been read yet')} desc={looked && t('Last checked {time}', { time: date(looked, { dateStyle: 'medium', timeStyle: 'short' }) })}
        actions={<>
          <Button icon={<IconRefresh />} busy={doing === 'check'} onClick={() => void act('check', () => checkStores(http))}>{t('Check for updates')}</Button>
          {due.length > 1 && <Button variant="primary" busy={doing === 'all'} disabled={!!modules.working} onClick={() => void act('all', async () => modules.follow(await updateAllModules(http)))}>{t('Update all')}</Button>}
        </>}>
        {due.map((i) => {
          const waits = i.managed!.pending, to = waits?.version ?? i.managed!.latest!
          const offer = mainOffer(i)
          return (
            <Row key={i.id} label={<Name item={i} />} desc={waits ? t('Version {version} is here and asks for more than you agreed to.', { version: to }) : t('Version {version} is ready.', { version: to })}>
              <LinkButton size="sm" variant={waits ? 'primary' : 'ghost'} to={pageOf(i.id)} aria-label={waits ? t('Look at what {name} asks for', { name: i.name }) : t('What’s new in {name}', { name: i.name })}>{waits ? t('Look at it') : t('What’s new')}</LinkButton>
              {!waits && <Button size="sm" variant="primary" busy={busy === i.id} disabled={!!modules.working} aria-label={t('Update {name}', { name: i.name })} onClick={() => void install(offer, offer?.versions.find((v) => v.version === to))}>{t('Update')}</Button>}
            </Row>
          )
        })}
      </Section>
      {!!run?.steps.length && (
        <Section title={t('The last time everything was updated')} desc={date(run.startedAt, { dateStyle: 'medium', timeStyle: 'short' })}
          actions={run.endedAt && <>
            {run.steps.some((s) => s.state === 'done') && <Button size="sm" busy={doing === 'undo'} disabled={!!modules.working} onClick={() => void undo()}>{t('Take them back')}</Button>}
            <Button size="sm" variant="ghost" busy={doing === 'forget'} onClick={() => void act('forget', () => forgetUpdateRun(http))}>{t('Clear this list')}</Button>
          </>}>
          {run.steps.map((s) => <Row key={s.module} label={<bdi>{s.name}</bdi>} desc={<><bdi>{s.from}</bdi> → <bdi>{s.to}</bdi>{s.detail && <span className="mod-why"> {s.detail}</span>}</>}><span className={'set-pill' + (s.state === 'failed' ? ' warn' : '')}>{stepName(s.state)}</span></Row>)}
        </Section>
      )}
      {dialog}
    </>
  )
}

