// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState } from 'react'
import { t } from '../i18n'
import { Button } from '../ui/Button'
import { toast } from '../ui/Toast'
import { cancelScan, createLibrary, getScan, startScan, type Library, type LibraryInput } from './api/client.generated'
import type { Http } from './api/http'
import { askBeside } from './beside'
import { useChanges } from './events'
import { useReload } from './forms'
import { useSession } from './session'
import { why } from './words'

/** Makes a library and has its folders read at once: a library nobody has scanned shows nothing. Asks first about writing there. */
export async function addLibrary(http: Http, input: LibraryInput) {
  await askBeside(http, input.folders)
  const made = await createLibrary(http, input)
  // The library is there either way; Scan is beside it in Settings.
  try { await startScan(http, made.id, {}) } catch (e) { toast(t('{name} couldn’t be scanned: {why}', { name: made.name, why: why(e) }), { tone: 'danger' }) }
}

/** How a library's scan is going, or how the last one went, and starting or stopping one. */
export function Scan({ library }: { library: Library }) {
  const { http } = useSession()
  const { value, reload } = useReload(() => getScan(http, library.id))
  useChanges(['tasks', 'libraries'], reload)
  const [busy, setBusy] = useState(false)
  const scanning = !!value?.scanning
  // Asked again only while there is something to see.
  useEffect(() => {
    if (!scanning) return
    const timer = window.setInterval(reload, 2000)
    return () => window.clearInterval(timer)
  }, [scanning, reload])
  // Read out when it starts, when it moves to another part, and when it ends: not at every count.
  const [ran, setRan] = useState(false)
  if (scanning && !ran) setRan(true)
  const said = scanning ? t('{name}: {phase}', { name: library.name, phase: value?.progress?.phaseWords || t('Waiting to be scanned') }) : ran ? t('{name}: scan finished.', { name: library.name }) : ''
  const press = async () => {
    setBusy(true)
    try { await (scanning ? cancelScan(http, library.id) : startScan(http, library.id, {})); reload() } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  const p = value?.progress
  const line = scanning ? (p ? p.phaseWords + (p.total ? ` · ${p.done}/${p.total}` : '') : t('Waiting to be scanned')) : value?.result
  return (
    <>
      {line && <small className="muted"><bdi>{line}</bdi></small>}
      <span className="sr-only" role="status">{said}</span>
      <Button size="sm" busy={busy} onClick={() => void press()} aria-label={scanning ? t('Stop scanning {name}', { name: library.name }) : t('Scan {name}', { name: library.name })}>{scanning ? t('Stop') : t('Scan')}</Button>
    </>
  )
}
