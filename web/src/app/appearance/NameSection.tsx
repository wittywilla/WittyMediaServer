// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The server's name: its colours, the badge and the logo beside it, and how it reads in every theme there is.

import { useRef, useState } from 'react'
import { DEFAULT_NAME } from '../../brandName'
import { cellsFromColouring, cellsFromSpans, PRESETS, spanCount, MAX_SPANS, type BrandColor, type MarkKind } from '../../brandStyle.ts'
// The same editor the settings' name dialog uses (NameDialog.tsx), here on the page so every theme's preview follows it.
import { NameEditor, type BrandDraft } from '../../components/NameEditor'
import { t, tn } from '../../i18n'
import { Button } from '../../ui/Button'
import { Notice } from '../../ui/Notice'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { changeSettings, getSettings, LIMITS, removeServerLogo, uploadServerLogo, type Settings, type ThemeSummary } from '../api/client.generated'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { useSession } from '../session'
import { TvPart } from '../tv/OnAComputer'
import { changeOf } from '../settings/NameDialog'
import { LoadFailed, Row, SaveBar, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import { colorsOf, nameFaint, NameInTheme, type NameDraft } from './shared'

const MAX_LOGO = 2 * 1024 * 1024
const LOGO_TYPES = ['image/png', 'image/jpeg'] as const

function draftOf(s: Settings): BrandDraft {
  const length = Array.from(s.serverName).length
  const cells = s.nameSpans.length
    ? cellsFromSpans(length, s.nameSpans.map((sp) => ({ ...sp, color: sp.color as BrandColor })))
    : cellsFromColouring(s.serverName, s.nameColouring)
  return { name: s.serverName, cells, mark: { kind: s.nameMark.kind as MarkKind, text: s.nameMark.text }, logo: null }
}

/** `bare`: the page it is on already says the title and what it is for. */
export function NameSection({ themes, bare }: { themes: ThemeSummary[]; bare?: boolean }) {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => getSettings(http))
  useChanges(['server'], reload)
  return (
    <Section title={bare ? undefined : t('Name and logo')} desc={bare ? undefined : t('Shown in the menu, on the sign-in page and in the browser tab, in every app. The license notice on the About page always stays.')}>
      {failed && !value ? <LoadFailed what={t('The name')} why={why(failed)} retry={reload} /> : !value ? <Spinner />
        : <TvPart id="appearance.brand"><Editor key={JSON.stringify([value.serverName, value.nameColouring, value.nameSpans, value.nameMark])} saved={value} themes={themes} reload={reload} /></TvPart>}
    </Section>
  )
}

function Editor({ saved, themes, reload }: { saved: Settings; themes: ThemeSummary[]; reload: () => void }) {
  const { http, refresh, server } = useSession()
  const [draft, setDraft] = useState(() => draftOf(saved))
  const [busy, setBusy] = useState(false)
  const [problem, setProblem] = useState('')
  const file = useRef<HTMLInputElement | null>(null)
  const picture = server.mark.picture
  const name = draft.name.trim() || DEFAULT_NAME
  const shown: NameDraft = { name, cells: draft.cells, mark: draft.mark, picture }
  const faintIn = themes.filter((th) => nameFaint(shown, colorsOf(th)).length)
  const dirty = JSON.stringify(changeOf(draft, saved)) !== JSON.stringify(changeOf(draftOf(saved), saved))

  const save = async () => {
    if (spanCount(draft.cells) > MAX_SPANS) { setProblem(t('The name has too many changes of color.')); return }
    setBusy(true); setProblem('')
    try { await changeSettings(http, changeOf(draft, saved)); await refresh(); reload(); toast(t('Saved'), { tone: 'ok' }) } catch (e) { setProblem(why(e)) } finally { setBusy(false) }
  }
  const upload = async (f: File) => {
    setProblem('')
    const type = LOGO_TYPES.find((x) => x === f.type)
    if (!type) { setProblem(t('Use a PNG or JPEG picture.')); return }
    if (f.size > MAX_LOGO) { setProblem(t('The logo must be 2 MB or smaller.')); return }
    setBusy(true)
    try { await uploadServerLogo(http, f, type); await refresh(); toast(t('Logo saved'), { tone: 'ok' }) } catch (e) { setProblem(why(e)) } finally { setBusy(false) }
  }
  const takeAway = async () => {
    if (!await ask({ title: t('Remove the logo?'), body: t('The app’s own picture is shown instead.'), confirm: t('Remove logo'), danger: true })) return
    try { await removeServerLogo(http); await refresh(); toast(t('Logo removed')) } catch (e) { setProblem(why(e)) }
  }
  return (
    <>
      <NameEditor draft={draft} onChange={setDraft} logoUrl={picture ?? ''} onLogoError={setProblem} canUpload={false} maxName={LIMITS.SettingsChange.serverName.maxLength} />
      <Row label={t('Logo')} desc={t('A PNG or JPEG picture up to 2 MB, shown when the mark is set to Logo. It is saved at once.')}>
        <input ref={file} type="file" accept={LOGO_TYPES.join(',')} hidden aria-label={t('Logo file')} onChange={(e) => { const f = e.target.files?.[0]; if (f) void upload(f); e.target.value = '' }} />
        <Button disabled={busy} onClick={() => file.current?.click()}>{picture ? t('Replace the logo…') : t('Upload a logo…')}</Button>
        {picture && <Button variant="ghost" disabled={busy} onClick={() => void takeAway()}>{t('Remove the logo')}</Button>}
      </Row>
      <h3 id="ap-name-themes">{t('In every theme')}</h3>
      {faintIn.length > 0 && <Notice tone="warn">{tn('The name is hard to read in {count} theme. Follow the theme, or pick a color that reads in both light and dark.', 'The name is hard to read in {count} themes. Follow the theme, or pick a color that reads in both light and dark.', faintIn.length)}</Notice>}
      <ul className="ap-name-grid" aria-labelledby="ap-name-themes">
        {themes.map((th) => <NameInTheme key={th.id} draft={shown} colors={colorsOf(th)} label={th.name} />)}
      </ul>
      {problem && <div className="error" role="alert">{problem}</div>}
      <div className="panel-actions">
        <Button variant="ghost" onClick={() => setDraft({ ...draft, name: '', cells: PRESETS[0].cells(DEFAULT_NAME), mark: { kind: 'image' } })}>{t('Reset to default')}</Button>
      </div>
      <SaveBar dirty={dirty} busy={busy} save={() => void save()} discard={() => { setDraft(draftOf(saved)); setProblem('') }} />
    </>
  )
}
