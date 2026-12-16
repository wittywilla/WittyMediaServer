// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { DEFAULT_NAME } from '../../brandName'
import { cellsFromColouring, cellsFromSpans, PRESETS, sameColor, spanCount, spansFromCells, MAX_SPANS, type BrandColor, type MarkKind } from '../../brandStyle.ts'
import { NameEditor, type BrandDraft } from '../../components/NameEditor'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { changeSettings, LIMITS, type Settings, type SettingsChange } from '../api/client.generated'
import { useSession } from '../session'
import { why } from '../words'

// The old app's name editor, saved through the new API: the name, its colours letter by letter, and the badge beside it.
// The server keeps the colours and sends every app the name in coloured parts.

const shownOf = (name: string) => name.trim() || DEFAULT_NAME

function draftOf(s: Settings): BrandDraft {
  const length = Array.from(s.serverName).length
  const cells = s.nameSpans.length
    ? cellsFromSpans(length, s.nameSpans.map((sp) => ({ ...sp, color: sp.color as BrandColor })))
    : cellsFromColouring(s.serverName, s.nameColouring)
  return { name: s.serverName, cells, mark: { kind: s.nameMark.kind as MarkKind, text: s.nameMark.text }, logo: null }
}

/** What to send: the automatic colouring is kept as the server's own, so it follows a new name; anything else as parts. */
export function changeOf(d: BrandDraft, saved: Settings): SettingsChange {
  const name = shownOf(d.name)
  const auto = PRESETS[0].cells(name)
  const isAuto = d.cells.length === auto.length && d.cells.every((c, i) => sameColor(c, auto[i]))
  const change: SettingsChange = isAuto ? { nameColouring: 'auto', nameSpans: [] } : { nameColouring: 'auto', nameSpans: spansFromCells(d.cells) }
  if (name !== saved.serverName) change.serverName = name
  change.nameMark = d.mark.kind === 'text' ? { kind: 'text', text: (d.mark.text || '').trim() } : { kind: d.mark.kind }
  return change
}

export function NameDialog({ saved, close }: { saved: Settings; close: () => void }) {
  const { http, refresh } = useSession()
  const [draft, setDraft] = useState(() => draftOf(saved))
  const [problem, setProblem] = useState('')
  const [busy, setBusy] = useState(false)
  // Words under 4.5 to 1 are said beside the colour controls; saving them anyway is a second, plain choice.
  const [readable, setReadable] = useState(true)
  const save = async () => {
    if (spanCount(draft.cells) > MAX_SPANS) { setProblem(t('The name has too many changes of colour.')); return }
    setBusy(true); setProblem('')
    try {
      await changeSettings(http, changeOf(draft, saved))
      await refresh()
      toast(t('Saved'))
      close()
    } catch (e) { setProblem(why(e)); setBusy(false) }
  }
  const reset = () => setDraft({ ...draft, name: '', cells: PRESETS[0].cells(DEFAULT_NAME), mark: { kind: 'image' } })
  return (
    <Dialog title={t('Your server’s name')} size="wide" className="brand-dialog" onClose={close} actions={<>
      <Button variant="ghost" onClick={close}>{t('Cancel')}</Button>
      <Button variant="ghost" onClick={reset}>{t('Reset to default')}</Button>
      <Button variant={readable ? 'primary' : 'default'} busy={busy} onClick={() => void save()}>{readable ? t('Save') : t('Save anyway')}</Button>
    </>}>
      <p className="muted">{t('Shown in the menu, on the sign-in page and in the browser tab, in every app.')}</p>
      <NameEditor draft={draft} onChange={setDraft} logoUrl="" onLogoError={setProblem} onCheck={setReadable} canUpload={false} maxName={LIMITS.SettingsChange.serverName.maxLength} />
      {problem && <div className="error" role="alert">{problem}</div>}
    </Dialog>
  )
}
