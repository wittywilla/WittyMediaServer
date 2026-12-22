// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Refresh details (WEB-663). For one title or show it shows what would change before it does, and can be undone. For a
// library it starts a scan: for what is new, or every file and its details again.

import { useEffect, useState } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { ask, Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { previewTitleMatch, refreshTitle, startScan, type MatchPreview, type ScanMode } from '../api/client.generated'
import { useSession } from '../session'
import { Spinner } from '../ui/parts'
import { why } from '../words'
import { AdminOnly, undoBatches, useTitleTarget, Waiting, type Title, type TitleProps } from './common'
import { PreviewTable } from './PreviewTable'
import { Note } from './Note'

export function RefreshDialog(props: TitleProps) {
  return <AdminOnly heading={t('Refresh details')} close={props.close}><Titled {...props} /></AdminOnly>
}

function Titled({ itemId, close, onChanged }: TitleProps) {
  const target = useTitleTarget(itemId)
  if (!target.title) return <Waiting heading={t('Refresh details')} failed={target.failed} retry={target.retry} close={close} />
  return <One title={target.title} close={close} onChanged={onChanged} />
}

function One({ title, close, onChanged }: { title: Title; close: () => void; onChanged?: () => void }) {
  const { http } = useSession()
  const [preview, setPreview] = useState<MatchPreview | null>(null)
  const [picked, setPicked] = useState<Set<string>>(new Set())
  const [batch, setBatch] = useState('')
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  useEffect(() => {
    let live = true
    previewTitleMatch(http, title.target, title.id, {}).then(
      (p) => { if (live) { setPreview(p); setPicked(new Set(p.changes.filter((c) => c.apply).map((c) => c.field))) } },
      (e) => { if (live) setErr(why(e)) },
    )
    return () => { live = false }
  }, [http, title])
  const apply = async () => {
    setBusy(true); setErr('')
    try {
      // No fields named means all of them, so with changes to choose among, at least one must be chosen.
      const r = await refreshTitle(http, title.target, title.id, preview?.changes.length ? { fields: [...picked] } : {})
      setBatch(r.batch); onChanged?.()
    } catch (e) { setErr(why(e)) } finally { setBusy(false) }
  }
  return (
    <Dialog title={t('Refresh details')} description={title.name} size="wide" onClose={close}
      actions={batch ? <>
        <Button variant="ghost" onClick={() => void undoBatches(http, batch, () => { onChanged?.(); close() })}>{t('Undo')}</Button>
        <Button variant="primary" autoFocus onClick={close}>{t('Done')}</Button>
      </> : !preview ? <Button variant="ghost" onClick={close}>{t('Close')}</Button> : undefined}>
      {err && <p className="error" role="alert">{err}</p>}
      {batch ? <p role="status">{t('Updated.')}</p> : !preview ? (!err && <Spinner />) : <>
        <PreviewTable preview={preview} picked={picked} setPicked={setPicked} busy={busy} back={close}
          apply={preview.changes.length && !picked.size ? undefined : () => void apply()} applyLabel={preview.changes.length ? t('Update it') : t('Look again anyway')} />
        <Note kind="webResults" />
      </>}
    </Dialog>
  )
}

export function LibraryRefreshDialog(props: { libraryId: string; name: string; close: () => void; onChanged?: () => void }) {
  return <AdminOnly heading={t('Refresh library')} close={props.close}><Library {...props} /></AdminOnly>
}

function Library({ libraryId, name, close, onChanged }: { libraryId: string; name: string; close: () => void; onChanged?: () => void }) {
  const { http } = useSession()
  const [busy, setBusy] = useState(false)
  const run = async (mode: ScanMode) => {
    if (mode === 'full' && !await ask({ title: t('Full rescan of “{name}”?', { name }), body: t('Every file and its details are read again, changed or not. On a big library this can take a long time. The library stays usable meanwhile.'), confirm: t('Full rescan') })) return
    setBusy(true)
    try {
      const r = await startScan(http, libraryId, { mode })
      toast(r.outcome === 'alreadyRunning' ? t('{name} is already being scanned', { name }) : r.outcome === 'started' ? t('Scanning {name}', { name }) : t('There is nothing to scan in {name}', { name }))
      onChanged?.(); close()
    } catch (e) { toast(why(e), { tone: 'danger' }); setBusy(false) }
  }
  return (
    <Dialog title={t('Refresh library')} description={name} size="sm" onClose={close}
      actions={<Button variant="ghost" onClick={close}>{t('Cancel')}</Button>}>
      <div className="te-stack">
        <Button variant="primary" disabled={busy} onClick={() => void run('changes')}>{t('Scan for changes')}</Button>
        <p className="muted">{t('Only new, changed or removed files.')}</p>
        <Button disabled={busy} onClick={() => void run('full')}>{t('Full rescan…')}</Button>
        <p className="muted">{t('Every file and its details again, from scratch.')}</p>
      </div>
    </Dialog>
  )
}
