// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Turning modules on and off, and what to do when the server won't start one: its box lacks a part, or its files aren't
// the ones that were installed.

import { useState, type ReactNode } from 'react'
import { t } from '../../../i18n'
import { Button, LinkButton } from '../../../ui/Button'
import { Switch } from '../../../ui/Field'
import { Dialog } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import { setModule, type Module } from '../../api/client.generated'
import { Failed } from '../../api/http'
import { useSession } from '../../session'
import { why } from '../../words'
import type { Modules } from './data'
import { FromFile } from './FromFile'
import { again } from './list'
import { AgreeDialog, useInstall } from './parts'
import { PROTECTION } from './waived'

/** Installs a module again: the version it has, from its store, else from a file the person chooses. */
export function useAgain(modules: Modules) {
  const { install, busy, dialog, channelOf } = useInstall(modules)
  const [file, setFile] = useState(false)
  const found = (id: string) => { const item = modules.list?.find((i) => i.id === id); return item && again(item, channelOf(id)) }
  const run = (id: string) => { const f = found(id); if (f) void install(f.offer, f.version); else setFile(true) }
  /** Says so when it is another version that would be installed. */
  const label = (m: Module) => { const v = found(m.id)?.version.version; return v && v !== m.version ? t('Install version {version}', { version: v }) : t('Install it again') }
  return { run, label, busy, dialog: <>{dialog}{file && <FromFile modules={modules} close={() => setFile(false)} />}</> }
}

export function InstallAgain({ m, modules }: { m: Module; modules: Modules }) {
  const { run, label, busy, dialog } = useAgain(modules)
  return (
    <>
      <Button size="sm" variant="primary" busy={busy === m.id} disabled={!!modules.working} aria-label={`${label(m)}: ${m.name}`} onClick={() => run(m.id)}>{label(m)}</Button>
      {dialog}
    </>
  )
}

/** `caught` takes a refusal to start a module that has something to do about it, and says so in `dialog`. False for any other. */
export function useTrouble(modules: Modules): { caught: (m: Module, e: unknown) => boolean; dialog: ReactNode } {
  const [trouble, setTrouble] = useState<{ m: Module; e: Failed } | null>(null)
  const reinstall = useAgain(modules)
  const caught = (m: Module, e: unknown) => {
    if (!(e instanceof Failed) || e.status !== 409 || (e.code !== 'unboxed' && e.code !== 'damaged')) return false
    setTrouble({ m, e })
    modules.reload()
    return true
  }
  const close = () => setTrouble(null)
  const dialog = (
    <>
      {trouble && (
        <Dialog alert title={t('{name} can’t start', { name: trouble.m.name })} description={why(trouble.e)} onClose={close}
          actions={<>
            <Button variant="ghost" autoFocus onClick={close}>{t('Close')}</Button>
            {trouble.e.code === 'unboxed' ? <LinkButton to={PROTECTION} onClick={close}>{t('Module protection')}</LinkButton>
              : <Button variant="primary" disabled={!!modules.working} onClick={() => { close(); reinstall.run(trouble.m.id) }}>{reinstall.label(trouble.m)}</Button>}
          </>} />
      )}
      {reinstall.dialog}
    </>
  )
  return { caught, dialog }
}

/** Turns a module on or off. Turning it on asks first, when it needs something nobody agreed to yet. */
export function OnOff({ m, modules, button }: { m: Module; modules: Modules; /** A "Turn it on" button rather than a switch. */ button?: boolean }) {
  const { http } = useSession()
  const [agreeing, setAgreeing] = useState(false)
  const [busy, setBusy] = useState(false)
  const { caught, dialog } = useTrouble(modules)
  const set = async (enabled: boolean, grants: string[], version = m.version) => {
    try {
      await setModule(http, m.id, { enabled, version, grants })
      modules.reload()
      toast(enabled ? t('{name} is on', { name: m.name }) : t('{name} is off', { name: m.name }))
    } catch (e) { if (!caught(m, e)) throw e }
  }
  const change = async (on: boolean) => {
    if (on && m.asks.some((a) => !a.optional && !m.grants.includes(a.capability))) { setAgreeing(true); return }
    setBusy(true)
    try { await set(on, m.grants) } catch (e) {
      toast(why(e), { tone: 'danger' })
      modules.reload() // it may be another version by now
    }
    setBusy(false)
  }
  return (
    <>
      {button ? <Button size="sm" variant="primary" busy={busy} disabled={!!modules.working} onClick={() => void change(true)}>{t('Turn it on')}</Button>
        : <Switch label={t('{name} is on', { name: m.name })} checked={m.enabled} disabled={busy || !!modules.working} onChange={(on) => void change(on)} />}
      {agreeing && <AgreeDialog title={t('Turn on {name}?', { name: m.name })} words={t('This is what it asks for. You can change it later on its page.')} version={m.version} asks={m.asks} granted={m.grants} reload={modules.reload}
        confirm={t('Turn on')} close={() => setAgreeing(false)} send={(grants, version) => set(true, grants, version)} />}
      {dialog}
    </>
  )
}
