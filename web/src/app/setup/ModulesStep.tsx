// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState, type ReactNode } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Select } from '../../ui/Field'
import { toast } from '../../ui/Toast'
import { changeSettings, getModuleSettings, getSettings, setModuleStep } from '../api/client.generated'
import { useReload } from '../forms'
import { useSession } from '../session'
import { DefaultChannel } from '../settings/modules/Channels'
import { useModules } from '../settings/modules/data'
import { mainOffer, pick } from '../settings/modules/list'
import { ModuleIcon, OnOff, useInstall, Working } from '../settings/modules/parts'
import { formOf } from '../settings/modules/schema.ts'
import { SettingsForm } from '../settings/modules/SettingsForm'
import { LoadFailed, Row, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import type { StepProps } from './more'
import '../settings/modules/modules.css'

// Without it, choosing a folder from a TV or a phone means typing its path.
const RECOMMENDED = ['wittyintegratedfilebrowser']

/** The official store's modules, on the chosen channel (stable unless changed), and whether they update by themselves. */
export function ModulesStep({ head, actions, changed }: StepProps & { changed: () => void }) {
  const modules = useModules()
  const { install, busy, dialog, channelOf } = useInstall(modules)
  const { list, failed, reload, working } = modules
  const official = new Set(modules.stores.filter((s) => s.official && s.enabled).map((s) => s.id))
  const offered = list?.filter((i) => i.here || (i.offers.some((o) => official.has(o.store)) && pick(mainOffer(i), channelOf(i.id))))
    .sort((a, b) => Number(RECOMMENDED.includes(b.id)) - Number(RECOMMENDED.includes(a.id)))
  // A module that arrived may bring a step of its own.
  const installed = list?.filter((i) => i.here).map((i) => i.id).join(',')
  useEffect(() => { if (installed !== undefined) changed() }, [installed]) // eslint-disable-line react-hooks/exhaustive-deps
  return (
    <section className="su-narrow">
      {head}
      <Working task={working} />
      {modules.channels && <DefaultChannel channels={modules.channels} off={!!working} changed={reload} follow={modules.follow} />}
      {!offered ? (failed ? <LoadFailed what={t('Modules')} why={why(failed)} retry={reload} /> : <Spinner />)
        : !offered.length ? <p className="muted">{t('No modules can be had right now. You can add them later in Settings.')}</p>
        : (
          <Section>
            {offered.map((i) => (
              <Row key={i.id} label={<><span className="mod-name"><ModuleIcon item={i} /><bdi>{i.name}</bdi></span>{RECOMMENDED.includes(i.id) && <span className="set-pill live">{t('Recommended')}</span>}</>} desc={i.summary}>
                {i.here ? <OnOff m={i.here} modules={modules} />
                  : <Button size="sm" variant={RECOMMENDED.includes(i.id) ? 'primary' : undefined} busy={busy === i.id} disabled={!!working} aria-label={t('Install {name}', { name: i.name })} onClick={() => void install(mainOffer(i))}>{t('Install')}</Button>}
              </Row>
            ))}
          </Section>
        )}
      <Updates />
      {dialog}
      {actions}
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

/** A step an installed module declares: its settings for the whole server, done now or put off. */
export function ModuleStepPage({ module, step, label, back, next }: { module: string; step: string; label: string; back?: () => void; next: () => void }) {
  const { http } = useSession()
  const sheet = useReload(() => getModuleSettings(http, module, { scope: 'server' }))
  const [busy, setBusy] = useState(false)
  const leave = async (state: 'done' | 'later') => {
    setBusy(true)
    try { await setModuleStep(http, module, step, { state }); next() } catch (e) { toast(why(e), { tone: 'danger' }); setBusy(false) }
  }
  const has = !!sheet.value && formOf(sheet.value.page).length > 0
  const lead: ReactNode = has ? t('What this module lets you set for everyone.') : t('This module has nothing to fill in here. You can set it up from its own pages after setup.')
  return (
    <section className="su-narrow">
      <h1>{label}</h1>
      <p className="lead">{lead}</p>
      {!sheet.value ? (sheet.failed ? <LoadFailed what={label} why={why(sheet.failed)} retry={sheet.reload} /> : <Spinner />)
        : has && <SettingsForm module={module} scope="server" title={label} saved={sheet.value} changed={sheet.set} />}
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
