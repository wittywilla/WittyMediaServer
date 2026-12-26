// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Choosing one folder of the server's computer, in a dialog round the file browser.
import { useState } from 'react'
import { t } from '../i18n'
import { Button } from '../ui/Button'
import { Dialog } from '../ui/Overlay'
import { toast } from '../ui/Toast'
import { pickFolder } from './api/client.generated'
import { ServerBrowser } from './files/Browse'
import { rememberFolders } from './files/FileBrowser'
import { useSession } from './session'
import { why } from './words'

// Whether the browser runs on the server's own computer, where the system's folder window can open. The server says so
// if it has no desktop to show one on.
const atTheServer = () => /^(localhost|127(\.\d+){3}|\[::1\])$/.test(location.hostname)

export function FolderPicker({ onPick, onClose }: { onPick: (path: string) => void; onClose: () => void }) {
  const { http } = useSession()
  const [at, setAt] = useState('')
  const [windowed, setWindowed] = useState(false)
  const take = (path: string) => { rememberFolders([path]); onPick(path) }
  // The folder window of the computer itself, for whoever sits at it.
  const inWindow = async () => {
    setWindowed(true)
    try {
      const { path } = await pickFolder(http)
      if (path) take(path)
    } catch (e) {
      toast(why(e), { tone: 'danger' })
    } finally {
      setWindowed(false)
    }
  }
  return (
    <Dialog title={t('Choose a folder')} size="wide" onClose={onClose} description={t('On the server’s computer.')} actions={<>
      {atTheServer() && <Button variant="ghost" busy={windowed} onClick={() => void inWindow()}>{windowed ? t('Waiting for the folder window…') : t('Open this computer’s folder window')}</Button>}
      <Button variant="ghost" onClick={onClose}>{t('Cancel')}</Button>
      <Button variant="primary" disabled={!at} onClick={() => take(at)}>{t('Choose this folder')}</Button>
    </>}>
      <ServerBrowser onAt={setAt} />
    </Dialog>
  )
}
