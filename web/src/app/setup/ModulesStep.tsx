// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { lazy, Suspense, useEffect, useRef, useState, type ReactNode } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Select } from '../../ui/Field'
import type { Answer } from '../../sdui/screens'
import { toast } from '../../ui/Toast'
import { ask } from '../../ui/Overlay'
import { changeSettings, checkStores, getModuleSettings, getSettings, installFromStore, listFolder, listTasks, runModuleStep, setModuleStep, type ModuleStepAction, type StoreInstall } from '../api/client.generated'
import { Failed } from '../api/http'
import { useReload } from '../forms'
import { useSession } from '../session'
import { AppSduiHost } from '../screens/host'
import { DefaultChannel } from '../settings/modules/Channels'
import { useModules } from '../settings/modules/data'
import { mainOffer, pick } from '../settings/modules/list'
import { ModuleIcon, useInstall, Working } from '../settings/modules/parts'
import { OnOff } from '../settings/modules/Start'
import { formOf } from '../settings/modules/schema.ts'
import { SettingsForm } from '../settings/modules/SettingsForm'
import { LoadFailed, Row, Section, Spinner, Tick } from '../ui/parts'
import { why } from '../words'
import type { StepProps } from './more'
import '../settings/modules/modules.css'

const ScreenPage = lazy(() => import('../screens/ScreenPage'))

type Outcome = { id: string; name: string; state: 'waiting' | 'working' | 'done' | 'failed'; why?: string }

// Without it, choosing a folder means typing its path, or the computer's own window for whoever sits at it.
const RECOMMENDED = ['wittyintegratedfilebrowser']

/** The official store's modules, on the chosen channel (stable unless changed), and whether they update by themselves. */
export function ModulesStep({ head, row, next, changed, advanced }: Pick<StepProps, 'head'> & { row: (buttons: ReactNode) => ReactNode; next: () => void; changed: () => void; advanced: boolean }) {
  const modules = useModules()
  const { http } = useSession()
  const { install, busy, dialog, channelOf } = useInstall(modules)
  const { list, failed, reload, working } = modules
  const official = new Set(modules.stores.filter((s) => s.official && s.enabled).map((s) => s.id))
  const offered = list?.filter((i) => i.here || (i.offers.some((o) => official.has(o.store)) && pick(mainOffer(i), channelOf(i.id))))
    .sort((a, b) => Number(RECOMMENDED.includes(b.id)) - Number(RECOMMENDED.includes(a.id)))
  // A module that arrived may bring a step of its own.
  const installed = list?.filter((i) => i.here).map((i) => i.id).join(',')
  useEffect(() => { if (installed !== undefined) changed() }, [installed]) // eslint-disable-line react-hooks/exhaustive-deps
  // What can go in without anything to accept is ticked and installed together; anything with a warning keeps its own
  // button, so that the warning is read and accepted for that module alone.
  const tickable = (offered ?? []).filter((i) => { const v = !i.here && pick(mainOffer(i), channelOf(i.id)); return !!v && !v.warnings.length && !v.refused })
  // In a container there is no folder window to open, so there the folder browser starts ticked; what the person chose
  // stays.
  const inContainer = useReload(() => listFolder(http).then((l) => !!l.container, () => false)).value === true
  const recommended = (id: string) => inContainer && RECOMMENDED.includes(id)
  const [chosen, setChosen] = useState<Record<string, boolean>>({})
  const wanted = (id: string) => chosen[id] ?? recommended(id)
  const picks = tickable.filter((i) => wanted(i.id))
  const [going, setGoing] = useState<Outcome[]>([])
  const running = going.some((g) => g.state === 'waiting' || g.state === 'working')
  const [checking, setChecking] = useState(false)
  const gone = useRef(false)
  useEffect(() => { gone.current = false; return () => { gone.current = true } }, [])

  // One at a time: the server does one change to modules at once.
  const installChosen = async (): Promise<boolean> => {
    let all = true
    const todo = picks.map((i) => ({ id: i.id, name: i.name, offer: mainOffer(i)!, version: pick(mainOffer(i), channelOf(i.id))! }))
    setGoing(todo.map((x) => ({ id: x.id, name: x.name, state: 'waiting' })))
    const say = (id: string, part: Partial<Outcome>) => setGoing((was) => was.map((g) => (g.id === id ? { ...g, ...part } : g)))
    for (const x of todo) {
      if (gone.current) return false
      say(x.id, { state: 'working' })
      const body: StoreInstall = { store: x.offer.store, version: x.version.version }
      try {
        const task = await installFromStore(http, x.id, body).catch(async (e) => {
          if (!(e instanceof Failed) || e.code !== 'needs_modules') throw e
          if (!await ask({ title: t('{name} needs other modules', { name: x.name }), body: why(e), confirm: t('Install them too') })) throw e
          return installFromStore(http, x.id, { ...body, withNeeded: true })
        })
        modules.follow(task)
        let now = task
        while (now.state === 'running' && !gone.current) {
          await new Promise((done) => window.setTimeout(done, 1000))
          now = (await listTasks(http)).tasks.find((k) => k.id === task.id) ?? { ...task, state: 'done' }
        }
        if (now.state !== 'done') all = false
        say(x.id, now.state === 'done' ? { state: 'done' } : { state: 'failed', why: now.detail })
      } catch (e) { all = false; say(x.id, { state: 'failed', why: why(e) }) }
    }
    if (!gone.current) reload()
    return all && !gone.current
  }
  // What a module brought may add a step, so the steps are asked for again before moving on.
  const installAndGo = async () => { if (await installChosen()) { changed(); next() } }
  const check = async () => {
    setChecking(true)
    try { await checkStores(http); reload() } catch (e) { toast(why(e), { tone: 'danger' }) }
    setChecking(false)
  }
  return (
    <section className="su-narrow">
      {head}
      <Working task={working} />
      {!offered ? (failed ? <LoadFailed what={t('Modules')} why={why(failed)} retry={reload} /> : <Spinner />)
        : !offered.length ? <><p className="muted">{t('No modules can be had right now. You can add them later in Settings.')}</p><p><Button size="sm" busy={checking} onClick={() => void check()}>{t('Check for modules')}</Button></p></>
        : (
          <Section>
            {offered.map((i) => (
              <Row key={i.id} label={<><span className="mod-name"><ModuleIcon item={i} /><bdi>{i.name}</bdi></span>{recommended(i.id) && <span className="set-pill live">{t('Recommended')}</span>}</>} desc={recommended(i.id) ? <>{i.summary}<br />{t('The server runs in a container, so there is no folder window to open. Keep this unless you know the file paths of your folders: without it you type each one by hand.')}</> : i.summary}>
                {i.here ? <OnOff m={i.here} modules={modules} />
                  : tickable.includes(i) ? <Tick checked={wanted(i.id)} title={t('Install {name}', { name: i.name })} onChange={(on) => setChosen((was) => ({ ...was, [i.id]: on }))} />
                  : <Button size="sm" variant={recommended(i.id) ? 'primary' : undefined} busy={busy === i.id} disabled={!!working} aria-label={t('Install {name}', { name: i.name })} onClick={() => void install(mainOffer(i))}>{t('Install')}</Button>}
              </Row>
            ))}
          </Section>
        )}
      {going.length > 0 && (
        <ul className="app-setup-libs" role="status" aria-label={t('What is being installed')}>
          {going.map((g) => <li key={g.id}><div><bdi>{g.name}</bdi> <span className="muted">{g.state === 'waiting' ? t('Waiting') : g.state === 'working' ? t('Installing…') : g.state === 'done' ? t('Installed') : t('It couldn’t be installed. {why}', { why: g.why ?? '' })}</span></div></li>)}
        </ul>
      )}
      {advanced && modules.channels && <DefaultChannel channels={modules.channels} off={!!working} changed={reload} follow={modules.follow} />}
      {advanced && <Updates />}
      {dialog}
      {row(picks.length || running ? <>
        <Button size="big" disabled={running} onClick={next}>{t('Continue without installing')}</Button>
        <Button variant="primary" size="big" busy={running} disabled={running || !!working} onClick={() => void installAndGo()}>{t('Install and continue')}</Button>
      </> : <Button variant="primary" size="big" onClick={next}>{t('Continue')}</Button>)}
    </section>
  )
}

function Updates() {
  const { http } = useSession()
  const { value, set } = useReload(() => getSettings(http))
  if (!value) return null
  const now = value.values.moduleUpdateCheck === '0' ? 'never' : value.values.moduleAutoInstall === true ? 'auto' : 'ask'
  const save = async (to: string) => {
    try { set(await changeSettings(http, { values: { moduleUpdateCheck: to === 'never' ? '0' : '1', moduleAutoInstall: to === 'auto' } })) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <Section>
      <Row label={t('When a module has a new version')}>
        <Select aria-label={t('When a module has a new version')} value={now} onChange={(e) => void save(e.target.value)}
          options={[{ value: 'ask', label: t('Tell me') }, { value: 'auto', label: t('Install it by itself') }, { value: 'never', label: t('Don’t look') }]} />
      </Row>
    </Section>
  )
}

/** A route of this app, or nothing: never another site's address. */
const appRoute = (to: unknown): string | undefined => (typeof to === 'string' && to.startsWith('/') && !to.startsWith('//') && !to.includes('\\') ? to : undefined)

/** A step an installed module declares: its settings for the whole server, done now or put off. */
export function ModuleStepPage({ module, step, label, run, open, back, next }: {
  module: string; step: string; label: string; run?: ModuleStepAction
  /** Finishes setup and goes to a route of the app. */
  open: (to: string) => void
  back?: () => void; next: () => void
}) {
  const { http } = useSession()
  const sheet = useReload(() => getModuleSettings(http, module, { scope: 'server' }))
  const [busy, setBusy] = useState(false)
  const leave = async (state: 'done' | 'later') => {
    setBusy(true)
    try { await setModuleStep(http, module, step, { state }); next() } catch (e) { toast(why(e), { tone: 'danger' }); setBusy(false) }
  }
  const has = !!sheet.value && formOf(sheet.value.page).length > 0
  // A page or a view is opened by its route; a call is made here and its answer shown. Running it doesn't record it done.
  const [ran, setRan] = useState<{ message: string; to?: string } | null>(null)
  const [running, setRunning] = useState(false)
  const runIt = async () => {
    setRunning(true); setRan(null)
    try {
      const got = await runModuleStep(http, module, step)
      const answer = got.answer as Answer | undefined
      setRan({ message: answer?.message ?? t('Done'), to: appRoute(got.to ?? (answer?.go?.type === 'navigate' ? answer.go.to : undefined)) })
    } catch (e) { toast(why(e), { tone: 'danger' }) }
    setRunning(false)
  }
  // The app's pages aren't there while setup is: opening one finishes setup first, so it is asked.
  const openRoute = async (to: string) => {
    if (await ask({ title: t('Finish setup and open it?'), body: t('The steps left are all in Settings.'), confirm: t('Finish and open') })) open(to)
  }
  const route = run?.kind === 'page' || run?.kind === 'view' ? appRoute(run.to) : ran?.to
  // A page the module has the server draw is shown here, as a step of setup; a view of its own still needs the app.
  const inside = run?.kind === 'page' && route?.startsWith('/page/') ? decodeURIComponent(route.slice('/page/'.length).split('?')[0]) : ''
  const lead: ReactNode = run ? t('This module has a step of its own.') : has ? t('What this module lets you set for everyone.') : t('This module has nothing to fill in here. You can set it up from its own pages after setup.')
  return (
    <section className="su-narrow">
      <h1>{label}</h1>
      <p className="lead">{lead}</p>
      {!sheet.value ? (sheet.failed ? <LoadFailed what={label} why={why(sheet.failed)} retry={sheet.reload} /> : <Spinner />)
        : has && <SettingsForm module={module} scope="server" title={label} saved={sheet.value} changed={sheet.set} />}
      {run?.kind === 'call' && <p><Button busy={running} onClick={() => void runIt()}>{t('Run it now')}</Button></p>}
      <p role="status">{ran?.message}</p>
      {inside && <Suspense fallback={<Spinner />}><AppSduiHost><ScreenPage key={inside} page={inside} params={{}} /></AppSduiHost></Suspense>}
      {route && !inside && <p><Button onClick={() => void openRoute(route)}>{t('Finish setup and open it')}</Button></p>}
      <div className="oobe-actions su-actions">
        {back ? <Button variant="ghost" onClick={back}>{t('Back')}</Button> : <span />}
        <span className="su-actions-go">
          <Button size="big" disabled={busy} onClick={() => void leave('later')}>{t('Do this later')}</Button>
          <Button size="big" variant="primary" disabled={busy} onClick={() => void leave('done')}>{t('Continue')}</Button>
        </span>
      </div>
    </section>
  )
}
