// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { Link, useLocation } from 'react-router-dom'
import { t } from '../../../i18n'
import { IconLeft, IconPlug, IconRight } from '../../../icons'
import { Button, LinkButton } from '../../../ui/Button'
import { EmptyState } from '../../../ui/EmptyState'
import { exportModuleData, getModuleSettings, listModules, listViews, type ModuleSettings as Sheet, type ModuleSettingsScope } from '../../api/client.generated'
import { Failed } from '../../api/http'
import { useReload } from '../../forms'
import { saveFile } from '../../screens/files'
import { useMe, useSession } from '../../session'
import { LoadFailed, NotFound, PageHead, Row, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { exportName } from './exportName.ts'
import { ModuleIcon } from './parts'
import { formOf } from './schema.ts'
import { SettingsForm } from './SettingsForm'
import './modules.css'

const BASE = '/settings/module-settings'

/** Every module's own settings: /settings/module-settings, and below it one module's. */
export function ModuleSettings() {
  const below = useLocation().pathname.split('/').filter(Boolean).slice(2)
  if (below.length > 1) return <NotFound />
  return below[0] ? <One key={below[0]} id={decodeURIComponent(below[0])} /> : <All />
}

type Found = { id: string; name: string; here?: { version: string } }
// How many of a module's settings its card names.
const NAMED = 5

function All() {
  const { http } = useSession()
  const admin = useMe().role === 'admin'
  const { value, failed, reload } = useReload(async () => {
    // Only administrators may list every module; everyone else learns of the ones that bring views.
    const modules: Found[] = admin ? (await listModules(http)).modules.filter((m) => m.enabled).map((m) => ({ id: m.id, name: m.name, here: m }))
      : (await listViews(http)).modules.map((m) => ({ id: m.module, name: m.name }))
    const scopes: ModuleSettingsScope[] = admin ? ['server', 'person'] : ['person']
    const sets = await Promise.all(modules.map(async (m) => {
      const sheets = await Promise.all(scopes.map((scope) => getModuleSettings(http, m.id, { scope }).catch(() => undefined)))
      const names = sheets.flatMap((s) => (s ? formOf(s.page) : [])).flatMap((p) => p.groups).flatMap((g) => g.rows).map((row) => row.title)
      return [...new Set(names)]
    }))
    return modules.map((m, i) => ({ ...m, sets: sets[i] })).filter((m) => m.sets.length).sort((a, b) => a.name.localeCompare(b.name))
  })
  return (
    <>
      <PageHead title={t('Module settings')} desc={admin ? t('What the modules on this server let you set, for the whole server and for yourself.') : t('What the modules on this server let you set for yourself.')}
        actions={admin && <Link to="/settings/modules">{t('Add, remove or update modules')}</Link>} />
      {!value ? (failed ? <LoadFailed what={t('Module settings')} why={why(failed)} retry={reload} /> : <Spinner />)
        : !value.length ? <EmptyState icon={<IconPlug />} title={t('No module settings')} text={t('None of the modules in use has settings for you.')} />
        : <ul className="mod-sets">{value.map((m) => (
          <li key={m.id}><Link className="mod-set" to={BASE + '/' + encodeURIComponent(m.id)}>
            <ModuleIcon item={m} />
            <span><b dir="auto">{m.name}</b><small dir="auto">{m.sets.slice(0, NAMED).join(' · ')}{m.sets.length > NAMED && ' · …'}</small></span>
            <IconRight size={18} />
          </Link></li>
        ))}</ul>}
    </>
  )
}

function One({ id }: { id: string }) {
  const { http } = useSession()
  const admin = useMe().role === 'admin'
  const { value, set, failed, reload } = useReload(async () => {
    const [server, person, mod] = await Promise.all([
      admin ? getModuleSettings(http, id, { scope: 'server' }) : undefined,
      getModuleSettings(http, id, { scope: 'person' }),
      admin ? listModules(http).then((l) => l.modules.find((m) => m.id === id)) : listViews(http).then((l) => { const m = l.modules.find((m) => m.module === id); return m && { name: m.name, exportsData: false } }),
    ])
    return { server: server as Sheet | undefined, person, name: mod?.name ?? id, exportsData: !!mod?.exportsData }
  })
  const back = <Link to={BASE} className="back-link"><IconLeft size={18} /><span>{t('Module settings')}</span></Link>
  const page = '/settings/modules/' + encodeURIComponent(id)
  if (!value) return <>{back}{failed ? <LoadFailed what={t('Module settings')} why={why(failed)} retry={reload} /> : <Spinner />}</>
  const has = (s?: Sheet) => !!s && formOf(s.page).length > 0
  return (
    <>
      {back}
      <PageHead title={value.name} actions={admin && <>
        <LinkButton to={page}>{t('The module’s page')}</LinkButton>
        <LinkButton to={page + '#channel'}>{t('Release channel')}</LinkButton>
      </>} />
      {!has(value.server) && !has(value.person) && <EmptyState icon={<IconPlug />} title={t('No settings')} text={t('This module has nothing to set.')} />}
      {has(value.server) && <><h2>{t('For the whole server')}</h2><SettingsForm module={id} scope="server" saved={value.server!} changed={(server) => set({ ...value, server })} /></>}
      {has(value.person) && <>{admin && <h2>{t('For you')}</h2>}<SettingsForm module={id} scope="person" saved={value.person} changed={(person) => set({ ...value, person })} /></>}
      {admin && value.exportsData && <ModuleData id={id} />}
    </>
  )
}

// Everything the module keeps, as the file it makes of it. Administrators only: it is everyone's.
function ModuleData({ id }: { id: string }) {
  const { http } = useSession()
  const [busy, setBusy] = useState(false)
  const [done, setDone] = useState('')
  const [problem, setProblem] = useState('')
  const download = async () => {
    setBusy(true); setDone(''); setProblem('')
    try {
      const answer = await exportModuleData(http, id)
      const url = URL.createObjectURL(await answer.blob())
      saveFile(url, exportName(answer.headers.get('Content-Disposition'), id + '.zip'))
      window.setTimeout(() => URL.revokeObjectURL(url), 60_000)
      setDone(t('Downloaded'))
    } catch (e) { setProblem(e instanceof Failed && e.status === 404 ? t('This module has no data to download, or it is turned off.') : why(e)) }
    setBusy(false)
  }
  return (
    <Section>
      <Row label={t('Download this module’s data')} desc={t('Everything it keeps, for everyone, as a ZIP file.')}>
        <Button size="sm" busy={busy} onClick={() => void download()}>{t('Download')}</Button>
      </Row>
      <p role="status">{done}</p>
      {problem && <p role="alert">{problem}</p>}
    </Section>
  )
}
