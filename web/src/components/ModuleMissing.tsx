// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useMemo, useState } from 'react'
import { api, ApiError } from '../api'
import { useApp } from '../state'
import SpecPage from '../spec/SpecPage'
import { CHECK, INSTALL, UPDATE, moduleMissingSpec, stillMissing, type NeedsUpdate } from '../spec/specs/moduleMissing'
import { t } from '../i18n'

// What a page shows when the module behind it isn't on this server: what's missing and what it
// would add, and for an admin a button that installs it, with no restart. Never a broken screen. A
// module made for an older server says it needs an update, with Update for an admin.

type Status = { id: string; name: string; summary?: string; unavailable?: string; installed?: boolean; enabled?: boolean; phase?: string; done?: number; total?: number; error?: string; needsUpdate?: NeedsUpdate }
type Report = { modules: Status[]; catalog?: { error?: string } }

const POLL_MS = 1500

// Everything the page needed is in use now, so it loads again to find it. Once: if it is still
// missing after that (a module that is on but won't load), reloading again would only loop.
function reloadOnce(ids: string[]) {
  const key = 'wms.missing-reload.' + ids.join()
  try {
    const at = Number(sessionStorage.getItem(key) || 0)
    if (Date.now() - at < 30000) return false
    sessionStorage.setItem(key, String(Date.now()))
  } catch { /* private window: it may reload more than once, as it always did */ }
  return true
}

export function ModuleMissing({ ids, what, onReady }: { ids: string[]; what?: string; onReady?: () => void }) {
  const { user } = useApp()
  const admin = !!user?.isAdmin
  const [mods, setMods] = useState<Status[] | null>(null)
  const [err, setErr] = useState('')
  const [adding, setAdding] = useState(false)
  const [round, setRound] = useState(0)

  useEffect(() => {
    if (!admin) return
    let live = true
    let timer = 0
    const look = () => api.get<Report>('/modules').then((r) => {
      if (!live) return
      const { gone, ready } = stillMissing(ids, r.modules)
      const list = ids.map((id) => r.modules.find((m) => m.id === id)).filter(Boolean) as Status[]
      setMods(gone)
      if (ready) { if (reloadOnce(ids)) onReady?.(); return }
      const failed = gone.find((m) => m.error)
      if (failed) setErr(failed.error || '')
      if (list.some((m) => m.phase && m.phase !== 'idle' && m.phase !== 'failed')) timer = window.setTimeout(look, POLL_MS)
    }).catch(() => {})
    look()
    return () => { live = false; clearTimeout(timer) }
  }, [admin, adding, round, ids.join()]) // eslint-disable-line react-hooks/exhaustive-deps

  // Install, Update (a module made for an older server) or Check again (none for this server yet).
  const act = async (path: string, failed: string) => {
    setErr('')
    setAdding(true)
    try {
      await api.post(path)
    } catch (e) {
      setErr(e instanceof ApiError ? e.message : failed)
    } finally { setAdding(false); setRound((n) => n + 1) }
  }
  const onAction = (id: string) => {
    if (id.startsWith(INSTALL)) void act(`/modules/${id.slice(INSTALL.length)}/add`, t('That module couldn’t be installed.'))
    else if (id.startsWith(UPDATE)) void act(`/modules/${id.slice(UPDATE.length)}/install`, t('That module couldn’t be updated.'))
    else if (id === CHECK) void act('/modules/check', t('This server couldn’t look for updates just now.'))
  }

  const spec = useMemo(() => moduleMissingSpec({ ids, what, admin, mods, adding, error: err }), [ids.join(), what, admin, mods, adding, err]) // eslint-disable-line react-hooks/exhaustive-deps
  const handled = useMemo(() => new Set(spec.actions.map((a) => a.id || '')), [spec])
  return <SpecPage page={spec} handled={handled} onAction={onAction} />
}
