// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What a module's page holds of its own: its settings, its commands, and its data to download.
import { useContext, useState } from 'react'
import { t } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { exportModuleData, getModuleSettings, type ModuleSettings as Sheet } from '../../api/client.generated'
import { Failed } from '../../api/http'
import { useReload } from '../../forms'
import { saveFile } from '../../screens/files'
import { useMe, useSession } from '../../session'
import { LoadFailed, Row, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { useModuleRun } from '../moduleRun'
import { ModulesContext } from '../ModulesContext'
import { moduleLinks, type ModuleLink } from '../places'
import type { ModuleMenu } from '../moduleMenus'
import { exportName } from './exportName.ts'
import { formOf } from './schema.ts'
import { SettingsForm } from './SettingsForm'
import './modules.css'

/** A module's settings, for the whole server (an administrator's) and for oneself, then the things it can do. */
export function ModuleChoices({ id, exportsData }: { id: string; exportsData?: boolean }) {
  const { http } = useSession()
  const me = useMe()
  const admin = me.role === 'admin'
  const { value, set, failed, reload } = useReload(async () => {
    const [server, person] = await Promise.all([
      admin ? getModuleSettings(http, id, { scope: 'server' }) : undefined,
      getModuleSettings(http, id, { scope: 'person' }),
    ])
    return { server: server as Sheet | undefined, person }
  })
  const module = useContext(ModulesContext)?.find((m) => m.id === id)
  const commands = module ? moduleLinks(module, me.role).filter((l) => !l.to && l.entry) : []
  const has = (s?: Sheet) => !!s && formOf(s.page).length > 0
  return (
    <>
      {!value ? (failed
        // A module that is off has no settings to read.
        ? !module?.off && <LoadFailed what={t('Module settings')} why={why(failed)} retry={reload} />
        : <Spinner />) : <>
        {has(value.server) && <><h2>{t('For the whole server')}</h2><SettingsForm module={id} scope="server" saved={value.server!} changed={(server) => set({ ...value, server })} /></>}
        {has(value.person) && <>{admin && <h2>{t('For you')}</h2>}<SettingsForm module={id} scope="person" saved={value.person} changed={(person) => set({ ...value, person })} /></>}
      </>}
      {!!commands.length && <Section title={t('What it can do')}>{commands.map((c) => <Command key={c.key} link={c} entry={c.entry!} />)}</Section>}
      {admin && exportsData && <ModuleData id={id} />}
    </>
  )
}

function Command({ link, entry }: { link: ModuleLink; entry: ModuleMenu }) {
  const { run, busy, dialog } = useModuleRun(entry.label)
  return (
    <Row label={link.title}>
      <Button size="sm" busy={busy} aria-label={link.title} onClick={() => void run(entry)}>{t('Run')}</Button>
      {dialog}
    </Row>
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
