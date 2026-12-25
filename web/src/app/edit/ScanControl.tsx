// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A library's scan (WEB-654): scan for changes, full rescan, pause, stop, and how far it has got. ScanControl sits in a
// page; ScanDialog is the same in a dialog.

import { useEffect, useState } from 'react'
import { num, t, tn } from '../../i18n'
import { Button } from '../../ui/Button'
import { ask, Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { cancelScan, getScan, pauseScan, resumeScan, startScan, type ScanMode } from '../api/client.generated'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { useSession } from '../session'
import { Bar } from '../ui/parts'
import { why } from '../words'
import { AdminOnly } from './common'

type Props = { libraryId: string; name: string }

export function ScanDialog({ close, ...props }: Props & { close: () => void }) {
  return (
    <AdminOnly heading={t('Scan library')} close={close}>
      <Dialog title={t('Scan library')} description={props.name} onClose={close} actions={<Button variant="primary" onClick={close}>{t('Close')}</Button>}>
        <ScanControl {...props} />
      </Dialog>
    </AdminOnly>
  )
}

/** For administrators; nobody else is drawn anything. */
export function ScanControl({ libraryId, name }: Props) {
  const { me } = useSession()
  return me?.role === 'admin' ? <Control libraryId={libraryId} name={name} /> : null
}

function Control({ libraryId, name }: Props) {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => getScan(http, libraryId))
  useChanges(['tasks', 'libraries'], reload)
  const [busy, setBusy] = useState(false)
  const scanning = !!value?.scanning
  const paused = value?.state === 'paused'
  useEffect(() => {
    if (!scanning) return
    const timer = window.setInterval(reload, 2000)
    return () => window.clearInterval(timer)
  }, [scanning, reload])
  const run = async (what: () => Promise<unknown>) => {
    setBusy(true)
    try { await what(); reload() } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  const start = async (mode: ScanMode) => {
    if (mode === 'full' && !await ask({ title: t('Full rescan of “{name}”?', { name }), body: t('Every file and its details are read again, changed or not. On a big library this can take a long time. The library stays usable meanwhile.'), confirm: t('Full rescan') })) return
    await run(async () => {
      const r = await startScan(http, libraryId, { mode })
      if (r.outcome === 'alreadyRunning') toast(t('{name} is already being scanned', { name }))
      else if (r.outcome === 'nothingToScan') toast(t('There is nothing to scan in {name}', { name }))
      else if (r.outcome === 'moduleOff') toast(t('The module that scans {name} is off.', { name }), { tone: 'warn' })
    })
  }
  const p = value?.progress
  return (
    <div className="te-stack" role="group" aria-label={t('Scan {name}', { name })}>
      {failed && !value ? <p className="error" role="alert">{why(failed)}</p> : null}
      {scanning && <Bar label={t('Scanning {name}', { name })} value={p && p.total > 0 ? Math.round((p.done / p.total) * 100) : undefined} />}
      <p role="status" className="muted"><bdi>{scanning
        ? [paused ? t('Paused') : '', p?.phaseWords ?? t('Waiting to be scanned'), p && p.total > 0 ? t('{done} of {total}', { done: num(p.done), total: num(p.total) }) : ''].filter(Boolean).join(' · ')
        : value?.result ?? ''}</bdi></p>
      <div className="te-row">
        {scanning ? <>
          <Button size="sm" disabled={busy} onClick={() => void run(() => (paused ? resumeScan(http, libraryId) : pauseScan(http, libraryId)))}>{paused ? t('Resume') : t('Pause')}</Button>
          <Button size="sm" disabled={busy} onClick={() => void run(() => cancelScan(http, libraryId))}>{t('Stop')}</Button>
        </> : <>
          <Button size="sm" disabled={busy || !value} onClick={() => void start('changes')}>{t('Scan for changes')}</Button>
          <Button size="sm" variant="ghost" disabled={busy || !value} onClick={() => void start('full')}>{t('Full rescan…')}</Button>
        </>}
      </div>
      {!!value?.problems.length && <p className="muted">{tn('{count} file couldn’t be read.', '{count} files couldn’t be read.', value.problems.length)}</p>}
    </div>
  )
}
