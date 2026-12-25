// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The theme maker: a theme from a name, light or dark, a few colours and how round its corners are, with a live
// preview and every faint piece of text named. /settings/appearance/theme/new (?from=<id> copies one), or /theme/<id> to
// edit one (a theme that may not be changed is copied).

import { useEffect, useState } from 'react'
import { useNavigate, useParams, useSearchParams } from 'react-router-dom'
import { plain, t, tn } from '../../i18n'
import { useDevice } from '../../sdui/useDevice'
import { isHex } from '../../ui/themeMaker'
import { Button, LinkButton } from '../../ui/Button'
import { Segmented } from '../../ui/Choice'
import { Input } from '../../ui/Field'
import { Notice } from '../../ui/Notice'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { changeTheme, chooseLook, deleteTheme, getTheme, listLooks, listThemes, makeTheme, type LookList, type ThemeSummary } from '../api/client.generated'
import { useReload } from '../forms'
import { useMe, useSession } from '../session'
import { TvPart } from '../tv/OnAComputer'
import { Brand, LoadFailed, PageHead, Row, Section, Spinner, styled } from '../ui/parts'
import { why } from '../words'
import type { Resolved } from './apply'
import { blankDraft, draftProblem, faintText, madeOf, MAX_NAME, MAX_RADIUS, MAX_SCALE, MIN_SCALE, scaleOf, effectiveChoice, DEFAULT_LOOK, mayDelete, paletteOf, previewPalette, SEEDS, WORKED, type MadeDraft, type Palette } from './model.ts'
import { colorsOf, colourName, faintName, radiusOf, saveThemeFile, themeStyle, ThemeScene } from './shared'
import './appearance.css'

export function ThemeMaker() {
  return <TvPart id="appearance.colours"><Loading /></TvPart>
}

function Loading() {
  const { themeId = 'new' } = useParams()
  const { http } = useSession()
  const [search] = useSearchParams()
  const copyOf = themeId === 'new' ? search.get('from') : null
  const device = useDevice()
  const { value, failed, reload } = useReload(async () => ({
    themes: (await listThemes(http)).themes,
    looks: await listLooks(http),
    theme: (await (await getTheme(http, { formFactor: device.formFactor })).json()) as Resolved,
  }))
  useEffect(reload, [themeId, reload])
  if (failed && !value) return <LoadFailed what={t('The theme')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  const from = themeId === 'new' ? undefined : value.themes.find((x) => x.id === themeId)
  if (themeId !== 'new' && !from) return <LoadFailed what={t('The theme')} why={t('There is no such theme any more.')} retry={reload} />
  const source = from ?? value.themes.find((x) => x.id === copyOf)
  return <Maker key={themeId + '/' + (copyOf ?? '')} source={source} copy={!from} themes={value.themes} current={value.theme} looks={value.looks} formFactor={device.formFactor} />
}

function start(from: ThemeSummary | undefined, current: Resolved, editing: boolean): MadeDraft {
  const colors: Palette = from ? colorsOf(from) : paletteOf(current.tokens)
  const scheme = (from ? from.scheme : current.scheme) === 'light' ? 'light' : 'dark'
  const name = !from ? plain(t('My theme')) : editing ? from.name : plain(t('Copy of {name}', { name: from.name }))
  const draft = blankDraft(scheme, colors, (from ? radiusOf(from) : current.shape?.radius) ?? 10, Array.from(name).slice(0, MAX_NAME).join(''))
  draft.scale = scaleOf(from?.scale)
  if (from) for (const k of WORKED) if (colors[k]) draft.overrides[k] = colors[k].slice(0, 7).toLowerCase()
  return draft
}

type FormFactor = ReturnType<typeof useDevice>['formFactor']

function Maker({ source: from, copy, themes, current, looks, formFactor }: { source?: ThemeSummary; copy: boolean; themes: ThemeSummary[]; current: Resolved; looks: LookList; formFactor: FormFactor }) {
  const { http, server } = useSession()
  const me = useMe()
  const navigate = useNavigate()
  const editing = !!from && !copy && mayDelete(from, me.role)
  const [first] = useState(() => start(from, current, editing))
  const [d, setD] = useState(first)
  const [who, setWho] = useState<'me' | 'everyone'>(from && !from.own && me.role === 'admin' ? 'everyone' : 'me')
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const palette = previewPalette(d)
  const faint = faintText(palette)
  const problem = draftProblem(d)
  // The server's own coloured name on these colours: it keeps its colours in every theme, so a theme can hide it.
  const nameParts = styled(server.nameParts) ?? []
  const faintParts = faintName(nameParts, palette)
  const changed = JSON.stringify(d) !== JSON.stringify(first)

  // Whether saving changes this theme, rather than making one for other people than it is for.
  const keepsId = (use: boolean) => editing && !!from && (from.own ? use || who === 'me' : !use && who === 'everyone')

  const save = async (use = false) => {
    if (problem) { setFailure(problem === 'name' ? t('Give the theme a name of up to 40 characters.') : t('Every color is written like #336699.')); return }
    // The server puts a theme in place of one with the same name, so that is asked first.
    const taken = themes.find((x) => x.id !== (editing ? from?.id : undefined) && !x.builtin && x.name.toLowerCase() === d.name.trim().toLowerCase())
    if (taken && !await ask({ title: t('Replace the theme “{name}”?', { name: taken.name }), body: t('There is already a theme with this name.'), confirm: t('Replace'), danger: true })) return
    setBusy(true); setFailure('')
    try {
      // Saved for the same people it was for, the theme is changed where it is and keeps its id. A colour no longer set
      // by hand is sent as null, so it is worked out again.
      const next = madeOf(d)
      const made = from && keepsId(use)
        ? await changeTheme(http, from.id, { scale: d.scale, theme: { ...next, overrides: Object.fromEntries(WORKED.map((k) => [k, next.overrides?.[k] ?? null])) } })
        : await makeTheme(http, { for: use ? 'me' : who, theme: next, scale: d.scale })
      if (use) await chooseLook(http, { look: looks.requiredLook?.value ?? effectiveChoice(looks.chosen, formFactor)?.look ?? DEFAULT_LOOK, theme: made.id, for: 'me', formFactor })
      toast(t('“{name}” is saved', { name: made.name }), { tone: 'ok' })
      // Under a new name, or one made from an imported file, it is a new theme: the one it came from is still there.
      if (editing && from && made.id !== from.id && await ask({ title: t('Delete the old theme “{name}”?', { name: from.name }), body: t('It was saved as a new theme, so the old one is still there.'), confirm: t('Delete the old one'), cancel: t('Keep both'), danger: true })) await deleteTheme(http, from.id)
      navigate('/settings/appearance#theme')
    } catch (e) { setFailure(why(e)); setBusy(false) }
  }
  const remove = async () => {
    if (!from || !mayDelete(from, me.role)) return
    if (!await ask({ title: t('Delete “{name}”?', { name: from.name }), body: from.own ? t('It is deleted for good.') : t('It is deleted for everyone on this server.'), confirm: t('Delete theme'), danger: true })) return
    try { await deleteTheme(http, from.id); toast(t('Theme deleted')); navigate('/settings/appearance#theme') } catch (e) { setFailure(why(e)) }
  }
  const colour = (label: string, value: string, set: (v: string) => void) => (
    <span className="ap-colour">
      <input type="color" aria-label={t('{name}: pick', { name: label })} value={isHex(value) ? value : '#000000'} onChange={(e) => set(e.target.value)} />
      <Input inputSize="sm" aria-label={t('{name}: as #rrggbb', { name: label })} value={value} maxLength={7} aria-invalid={!isHex(value)} onChange={(e) => set(e.target.value.trim().toLowerCase())} />
    </span>
  )

  return (
    <>
      <PageHead title={!from ? t('New theme') : editing ? t('Edit theme') : t('Copy a theme')} desc={t('A name, light or dark, a few colors and the corners. The server works out the rest.')}
        actions={<LinkButton variant="ghost" to="/settings/appearance#theme">{t('Back')}</LinkButton>} />
      {editing && !!from && from.size > 0 && !keepsId(false) && <Notice>{t('Saving keeps the colors and corners. Typefaces or pictures that came in an imported theme file are not carried over.')}</Notice>}
      <div className="ap-maker">
        <div>
          <Section title={t('Theme')}>
            <Row label={t('Name')}><Input value={d.name} maxLength={MAX_NAME} onChange={(e) => setD({ ...d, name: e.target.value })} /></Row>
            <Row label={t('Light or dark')}><Segmented label={t('Light or dark')} value={d.scheme} onChange={(scheme) => setD({ ...d, scheme })} options={[{ value: 'dark', label: t('Dark') }, { value: 'light', label: t('Light') }]} /></Row>
            <Row label={t('Corners')} desc={tn('{count} point', '{count} points', d.radius)}>
              <div className="ap-corners">
              <Segmented label={t('Corner shape')} value={d.radius === 4 ? 'crisp' : d.radius === 10 ? 'soft' : d.radius === 18 ? 'round' : ''}
                onChange={(v) => setD({ ...d, radius: v === 'crisp' ? 4 : v === 'soft' ? 10 : 18 })}
                options={[{ value: 'crisp', label: t('Crisp') }, { value: 'soft', label: t('Soft') }, { value: 'round', label: t('Round') }]} />
              <input type="range" aria-label={t('Corner roundness')} min={0} max={MAX_RADIUS} step={1} value={d.radius} onChange={(e) => setD({ ...d, radius: Number(e.target.value) })} />
              </div>
            </Row>
            <Row label={t('Text size')} desc={t('{n}% of the usual size', { n: Math.round(d.scale * 100) })}>
              <div className="ap-corners">
                <input type="range" aria-label={t('Text size')} aria-valuetext={t('{n}% of the usual size', { n: Math.round(d.scale * 100) })} min={MIN_SCALE} max={MAX_SCALE} step={0.05} value={d.scale} onChange={(e) => setD({ ...d, scale: Number(e.target.value) })} />
              </div>
            </Row>
            {me.role === 'admin' && <Row label={t('Keep it for')}><Segmented label={t('Keep it for')} value={who} onChange={setWho} options={[{ value: 'me', label: t('Me') }, { value: 'everyone', label: t('Everyone') }]} /></Row>}
          </Section>
          <Section title={t('Colors')}>
            {SEEDS.map((k) => <Row key={k} label={colourName(k)}>{colour(colourName(k), d.seeds[k], (v) => setD((x) => ({ ...x, seeds: { ...x.seeds, [k]: v } })))}</Row>)}
          </Section>
          <Section title={t('Finer colors')} desc={t('Worked out from the others unless you set them.')}>
            {WORKED.map((k) => {
              const own = d.overrides[k]
              return (
                <Row key={k} label={colourName(k)}>
                  <label><input type="checkbox" checked={own !== undefined} onChange={(e) => setD((x) => { const o = { ...x.overrides }; if (e.target.checked) o[k] = palette[k].slice(0, 7); else delete o[k]; return { ...x, overrides: o } })} /> {t('Set it myself')}</label>
                  {own !== undefined && colour(colourName(k), own, (v) => setD((x) => ({ ...x, overrides: { ...x.overrides, [k]: v } })))}
                </Row>
              )
            })}
          </Section>
        </div>
        <aside className="ap-preview" aria-label={t('Preview')}>
          <div className="ap-preview-panel" style={{ ...themeStyle(palette, d.radius), colorScheme: d.scheme, zoom: d.scale }}>
            <Brand server={server} asChosen />
            <ThemeScene colors={palette} radius={d.radius} />
            <p>{t('Main text')}</p>
            <p className="ap-fg2">{t('Secondary text')}</p>
            <p className="ap-fg3">{t('A hint')}</p>
            <p className="ap-link">{t('A link in the accent color')}</p>
            <div className="panel-actions" inert><span className="btn primary">{t('Play')}</span><span className="btn">{t('Cancel')}</span><span className="btn danger">{t('Delete')}</span></div>
            <p className="ap-ok">{t('Saved')}</p><p className="ap-warn">{t('Check this')}</p><p className="ap-danger">{t('Something went wrong')}</p>
          </div>
          <p className="muted">{t('The colors the server works out may differ a little from this preview.')}</p>
          <div role="status">
            {faintParts.length > 0 && (
              <Notice tone="warn" title={t('The server’s name is hard to read in these colors')}>
                <ul>{faintParts.map((w, i) => <li key={i}>{t('“{text}” is {ratio} to 1 on {surface}.', { text: w.text, ratio: w.ratio, surface: w.surface })} {t('Too faint: words need 4.5 to 1.')}</li>)}</ul>
              </Notice>
            )}
            {faint.length > 0
              ? <Notice tone="warn" title={tn('{count} kind of text is hard to read', '{count} kinds of text are hard to read', faint.length)}>
                  <ul>{faint.map((w) => <li key={w.text + w.surface}>{t('{text} on {surface}: {ratio} to 1, needs {need}.', { text: colourName(w.text), surface: colourName(w.surface), ratio: w.ratio, need: 4.5 })}</li>)}</ul>
                </Notice>
              : <p className="muted">{t('All text reads at 4.5 to 1 or better.')}</p>}
          </div>
        </aside>
      </div>
      {failure && <div className="error" role="alert">{failure}</div>}
      <div className="panel-actions">
        <Button variant="primary" busy={busy} disabled={editing && !changed} onClick={() => void save()}>{faint.length || faintParts.length ? t('Save anyway') : who === 'everyone' ? t('Add for everyone') : t('Save theme')}</Button>
        {!looks.requiredTheme && <Button busy={busy} onClick={() => void save(true)}>{t('Use on this device')}</Button>}
        <Button variant="ghost" disabled={!changed} onClick={() => setD(first)}>{t('Undo changes')}</Button>
        {from && <Button variant="ghost" onClick={() => void saveThemeFile(http, from).catch((e) => setFailure(why(e)))}>{t('Export')}</Button>}
        {from && editing && <LinkButton variant="ghost" to={`/settings/appearance/theme/new?from=${encodeURIComponent(from.id)}`}>{t('Duplicate')}</LinkButton>}
        {from && !copy && mayDelete(from, me.role) && <Button variant="danger" onClick={() => void remove()}>{t('Delete')}</Button>}
      </div>
    </>
  )
}
