// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useRef, useState } from 'react'
import { t } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { Dialog } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import { discardUpload, installUpload, type ModuleUpload } from '../../api/client.generated'
import { useSession } from '../../session'
import { why } from '../../words'
import type { Modules } from './data'
import { risks } from './list'
import { Asks, Warnings } from './parts'

/** Installs a module from its package: the server looks at it first, and says what it is before anything is installed. */
export function FromFile({ modules, close }: { modules: Modules; close: () => void }) {
  const { http } = useSession()
  const [held, setHeld] = useState<ModuleUpload | null>(null)
  const [accepted, setAccepted] = useState<string[]>([])
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const file = useRef<HTMLInputElement>(null)
  const sending = useRef<AbortController>(null)
  const waiting = useRef('')
  // A package nobody decided about isn't left on the server.
  useEffect(() => () => { sending.current?.abort(); if (waiting.current) void discardUpload(http, waiting.current).catch(() => {}) }, [http])

  const look = async (chosen: File) => {
    setBusy(true)
    setFailure('')
    sending.current = new AbortController()
    try {
      const upload = await (await http.upload('POST', '/store/uploads', chosen, 'application/octet-stream', { signal: sending.current.signal })).json() as ModuleUpload
      waiting.current = upload.token
      setHeld(upload)
    } catch (e) { if (!sending.current.signal.aborted) setFailure(why(e)) }
    setBusy(false)
  }
  const install = async () => {
    if (!held) return
    setBusy(true)
    setFailure('')
    try {
      const m = await installUpload(http, held.token, { accept: risks(held.warnings) })
      waiting.current = ''
      toast(t('{name} {version} is installed', { name: m.name, version: m.version }))
      modules.reload()
      close()
    } catch (e) { setFailure(why(e)); setBusy(false) }
  }
  return (
    <Dialog title={held ? t('Install {name} {version}?', { name: held.name, version: held.version }) : t('Install from a file')} onClose={close}
      description={held ? held.summary : t('Choose a module’s package, a file ending in .wmod. You see what it is before it’s installed.')}
      actions={<>
        <Button variant="ghost" onClick={close}>{t('Cancel')}</Button>
        {held ? <Button variant={held.warnings.length ? 'danger' : 'primary'} busy={busy} disabled={risks(held.warnings).some((r) => !accepted.includes(r))} onClick={() => void install()}>{t('Install')}</Button>
          : <Button variant="primary" busy={busy} onClick={() => file.current?.click()}>{busy ? t('Looking at it') : t('Choose a file')}</Button>}
      </>}>
      <input ref={file} type="file" hidden accept=".wmod" aria-label={t('The module’s package')} onChange={(e) => { const f = e.target.files?.[0]; e.target.value = ''; if (f) void look(f) }} />
      {held && (
        <>
          <Warnings warnings={held.warnings} fingerprint={held.fingerprint} accepted={accepted} accept={setAccepted} />
          <h3>{t('What it asks for')}</h3>
          <Asks asks={held.asks} />
          <p>{t('The key it’s signed with: {key}', { key: held.fingerprint })}</p>
          <p className="muted">{t('Only install files from someone you trust. It’s off until you turn it on.')}</p>
        </>
      )}
      {failure && <div className="error" role="alert">{failure}</div>}
    </Dialog>
  )
}
