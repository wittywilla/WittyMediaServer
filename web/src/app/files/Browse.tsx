// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Looking through the server's folders comes with a module, WittyIntegratedFileBrowser. With it, the browser; without
// it, a box for the path, the computer's own folder window for whoever sits at the server, and the way to install it.

import { useState, type ComponentProps, type FormEvent } from 'react'
import { t } from '../../i18n'
import { IconDownload, IconFolder } from '../../icons'
import { Button } from '../../ui/Button'
import { Input } from '../../ui/Field'
import { toast } from '../../ui/Toast'
import { getStore, installFromStore, listFolder, listModules, pickFolder } from '../api/client.generated'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { useSession } from '../session'
import { useModules } from '../settings/modules/data'
import { OnOff } from '../settings/modules/Start'
import { Spinner } from '../ui/parts'
import { why } from '../words'
import { FileBrowser, lookOnlyWhenAsked } from './FileBrowser'
import './filebrowser.css'

export const BROWSER = 'wittyintegratedfilebrowser'

/** Whether the browser module is installed and on; undefined while that isn't known. */
export function useBrowser(): boolean | undefined {
  const { http } = useSession()
  const { value, reload } = useReload(() => listModules(http).then((l) => l.modules.some((m) => m.id === BROWSER && m.enabled), () => false))
  useChanges(['module', 'tasks'], reload)
  return value ?? undefined
}

/** Whether a module is installed but turned off; undefined while that isn't known. */
export function useModuleOff(id: string): boolean | undefined {
  const { http } = useSession()
  const { value, reload } = useReload(() => listModules(http).then((l) => l.modules.some((m) => m.id === id && !m.enabled), () => false))
  useChanges(['module', 'tasks'], reload)
  return value ?? undefined
}

/** The button that turns an installed module on, asking first for what nobody agreed to yet. */
function TurnOn({ id }: { id: string }) {
  const modules = useModules()
  const m = modules.installed?.find((x) => x.id === id)
  return m && !m.enabled ? <OnOff m={m} modules={modules} button /> : null
}

/** Installs a module from the store, where the store has it, or turns it on where it is installed; `else` is said where
    it can't be had now. */
export function GetModule({ id, label, else: otherwise }: { id: string; label: string; else?: string }) {
  const { http } = useSession()
  const { value, reload } = useReload(() => getStore(http).then((s) => s.modules.find((m) => m.id === id) ?? null, () => null))
  useChanges(['module', 'tasks'], reload)
  const off = useModuleOff(id)
  const [busy, setBusy] = useState(false)
  const install = async () => {
    setBusy(true)
    try {
      await installFromStore(http, id, { withNeeded: true })
      toast(t('Installing {name}. Tasks shows how it’s going.', { name: value?.name ?? id }))
    } catch (e) { toast(why(e), { tone: 'danger' }) }
    setBusy(false)
  }
  if (off) return <TurnOn id={id} />
  if (off === undefined || value === undefined || value?.installed) return null
  if (!value) return otherwise ? <p className="muted">{otherwise}</p> : null
  return <Button size="sm" icon={<IconDownload />} busy={busy} onClick={() => void install()}>{label}</Button>
}

export const GetBrowser = () => <GetModule id={BROWSER} label={t('Add folder browsing')} else={t('Folder browsing can be added later in Settings, Modules.')} />

export function ServerBrowser(props: ComponentProps<typeof FileBrowser>) {
  const has = useBrowser()
  if (has === undefined) return <Spinner />
  return has ? <FileBrowser {...props} /> : <TypePath {...props} />
}

function TypePath({ start, selected, onToggle, onAt, discs, onDisc }: ComponentProps<typeof FileBrowser>) {
  const { http } = useSession()
  const [typed, setTyped] = useState(start ?? '')
  const [failed, setFailed] = useState('')
  const [busy, setBusy] = useState(false)
  const container = useReload(() => listFolder(http).then((l) => !!l.container, () => false)).value
  // The system's own window, only for someone at the server's computer.
  const atTheServer = /^(localhost|127(\.\d+){3}|\[::1\])$/.test(location.hostname)

  const take = async (path: string) => {
    setFailed('')
    if (discs) { onDisc?.(path, path.split(/[\\/]/).filter(Boolean).at(-1) ?? path); return }
    setBusy(true)
    try {
      const l = await listFolder(http, { path })
      setTyped(l.path)
      if (onToggle && !selected?.includes(l.path)) onToggle(l.path)
      onAt?.(l.path, lookOnlyWhenAsked(l.path, l.places), false)
    } catch (e) { setFailed(why(e)) }
    setBusy(false)
  }
  const submit = (e: FormEvent) => { e.preventDefault(); if (typed.trim()) void take(typed.trim()) }
  const inWindow = async () => {
    setBusy(true)
    try {
      const { path } = await pickFolder(http)
      if (path) await take(path)
    } catch (e) { toast(why(e), { tone: 'danger' }) }
    setBusy(false)
  }

  return (
    <div className="fb-type">
      <p className="muted">{container ? t('Type the path as the container sees it, for example /media.') : discs ? t('Type the path of the disc folder or image on the server’s computer.') : t('Type the folder’s path on the server’s computer.')}</p>
      <form className="fb-path" onSubmit={submit}>
        <Input aria-label={t('Path on the server')} value={typed} onChange={(e) => setTyped(e.target.value)} placeholder={t('Type or paste a path')} spellCheck={false} autoCapitalize="off" autoComplete="off" />
        <Button type="submit" busy={busy}>{t('Use this path')}</Button>
        <GetBrowser />
      </form>
      {failed && <p role="alert">{failed}</p>}
      {atTheServer && !container && onToggle && <Button variant="ghost" icon={<IconFolder />} busy={busy} onClick={() => void inWindow()}>{t('Open this computer’s folder window')}</Button>}
    </div>
  )
}
