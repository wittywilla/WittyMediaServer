// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Choosing a folder of the server's computer: the places to start from, then into each folder. The server lists them; a
// folder is chosen by its whole path.
import { useEffect, useState } from 'react'
import { t } from '../i18n'
import { Button } from '../ui/Button'
import { Dialog } from '../ui/Overlay'
import { toast } from '../ui/Toast'
import { listFolder, pickFolder, type FolderListing } from './api/client.generated'
import { useSession } from './session'
import { LoadFailed, Spinner } from './ui/parts'
import { why } from './words'
import './shared/settings/menu/menu.css'

// Whether the browser runs on the server's own computer, where the system's folder window can open. The server says so
// if it has no desktop to show one on.
const atTheServer = () => /^(localhost|127(\.\d+){3}|\[::1\])$/.test(location.hostname)

export function FolderPicker({ onPick, onClose }: { onPick: (path: string) => void; onClose: () => void }) {
  const { http } = useSession()
  const [at, setAt] = useState('')
  const [n, setN] = useState(0)
  const [listing, setListing] = useState<FolderListing | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [windowed, setWindowed] = useState(false)
  // The folder window of the computer itself, for whoever sits at it.
  const inWindow = async () => {
    setWindowed(true)
    try {
      const { path } = await pickFolder(http)
      if (path) onPick(path)
    } catch (e) {
      toast(why(e), { tone: 'danger' })
    } finally {
      setWindowed(false)
    }
  }
  useEffect(() => {
    let on = true
    setFailed(null)
    listFolder(http, at ? { path: at } : undefined).then((l) => { if (on) setListing(l) }, (e) => { if (on) { setListing(null); setFailed(e) } })
    return () => { on = false }
  }, [http, at, n])
  const folders = !listing ? [] : listing.path ? listing.entries.filter((e) => e.dir) : listing.places
  return (
    <Dialog title={t('Choose a folder')} size="md" onClose={onClose} description={t('On the server’s computer.')} actions={<>
      {atTheServer() && <Button variant="ghost" busy={windowed} onClick={() => void inWindow()}>{windowed ? t('Waiting for the folder window…') : t('Open this computer’s folder window')}</Button>}
      <Button variant="ghost" onClick={onClose}>{t('Cancel')}</Button>
      <Button variant="primary" disabled={!listing?.path} onClick={() => listing && onPick(listing.path)}>{t('Choose this folder')}</Button>
    </>}>
      <p className="mono app-picker-at" role="status">{listing?.path ? <bdi>{listing.path}</bdi> : t('Where to start')}</p>
      {!!listing?.path && <Button size="sm" onClick={() => setAt(listing.parent ?? '')}>{listing.parent ? t('Up one folder') : t('Where to start')}</Button>}
      {failed ? <LoadFailed what={t('That folder')} why={why(failed)} retry={() => { setAt(''); setN((x) => x + 1) }} />
        : !listing ? <Spinner />
        : folders.length === 0 ? <p className="muted">{t('No folders in here.')}</p>
        : <ul className="app-picker" aria-label={t('Folders')}>{folders.map((f) => <li key={f.path}><button type="button" className="sm-row" onClick={() => setAt(f.path)}><bdi className="sm-name">{f.name}</bdi>{!listing.path && f.path !== f.name && <bdi className="muted app-picker-path">{f.path}</bdi>}</button></li>)}</ul>}
      {listing?.more && <p className="muted">{t('There are more folders than fit here. Type the path instead.')}</p>}
    </Dialog>
  )
}
