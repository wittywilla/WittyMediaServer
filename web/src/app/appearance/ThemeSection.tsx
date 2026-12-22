// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Light, dark or automatic and the themes there are: choosing, importing, exporting, deleting.

import { useRef, useState } from 'react'
import { Link } from 'react-router-dom'
import { t } from '../../i18n'
import { IconDownload, IconEdit, IconLock, IconPlus, IconTrash } from '../../icons'
import { Button, IconButton, LinkButton } from '../../ui/Button'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { addTheme, chooseLook, deleteTheme, type LookList, type ThemeSummary } from '../api/client.generated'
import { useSession } from '../session'
import { TvPart } from '../tv/OnAComputer'
import { LayoutThumb } from '../../ui/LayoutThumb'
import type { WireMap } from '../../ui/layoutSpecs'
import { useWires } from './data'
import { Row, Section } from '../ui/parts'
import { why } from '../words'
import { lockText, ScopeChoice } from './LookSection'
import { chosenAt, DEFAULT_LOOK, effectiveChoice, mayDelete, scopeQuery, type Scope } from './model.ts'
import { colorsOf, radiusOf, saveThemeFile, ThemeScene } from './shared'

const AUTO = 'auto'
const MAX_ZIP = 25 * 1024 * 1024

export function ThemeSection({ looks, themes, themeId, formFactor, scope, setScope, role, reload }: {
  looks: LookList; themes: ThemeSummary[]; themeId: string; formFactor: string; scope: Scope; setScope: (s: Scope) => void; role: string; reload: () => void
}) {
  const { http } = useSession()
  const [busy, setBusy] = useState(false)
  // The theme the pointer or the focus is on: the large preview shows it before it is chosen.
  const [peek, setPeek] = useState<string | null>(null)
  const file = useRef<HTMLInputElement | null>(null)
  const admin = role === 'admin'
  const required = looks.requiredTheme
  const here = chosenAt(looks.chosen, scope, formFactor)
  const effective = effectiveChoice(looks.chosen, formFactor)
  const look = looks.requiredLook?.value ?? here?.look ?? (scope === 'everyone' ? DEFAULT_LOOK : effective?.look ?? DEFAULT_LOOK)
  const current = required?.value ?? (scope === 'device' ? themeId : here?.theme)
  const byScheme = (s: string) => themes.find((x) => x.builtin && x.scheme === s)
  const dark = themes.find((x) => x.id === 'default') ?? byScheme('dark'), light = themes.find((x) => x.id === 'light') ?? byScheme('light')
  const shown = peek ?? current ?? themeId
  const shownTheme = themes.find((x) => x.id === shown)
  // The theme under the pointer or the focus, drawn in the look in use, in this device's shape.
  const wires = useWires([look])
  const stage = colorsOf(shownTheme)
  const pair = (big?: boolean) => (
    <span className={'theme-scene-pair' + (big ? ' big' : '')} aria-hidden="true">
      <ThemeScene colors={colorsOf(dark)} radius={radiusOf(dark)} big={big} /><ThemeScene colors={colorsOf(light)} radius={radiusOf(light)} big={big} />
    </span>
  )

  const choose = async (theme: string | undefined, said: string) => {
    setBusy(true)
    try {
      await chooseLook(http, { look, ...(theme ? { theme } : {}), ...scopeQuery(scope, formFactor) })
      reload(); toast(said, { tone: 'ok' })
    } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  const remove = async (th: ThemeSummary) => {
    if (!mayDelete(th, role)) return
    if (!await ask({ title: t('Delete “{name}”?', { name: th.name }), body: th.own ? t('It is deleted for good. Export it first if you may want it back.') : t('It is deleted for everyone on this server. Export it first if you may want it back.'), confirm: t('Delete theme'), danger: true })) return
    try { await deleteTheme(http, th.id); reload(); toast(t('Theme deleted')) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const save = (th: ThemeSummary) => saveThemeFile(http, th).catch((e) => toast(why(e), { tone: 'danger' }))
  const bring = async (f: File, forAll: boolean) => {
    if (f.size > MAX_ZIP) { toast(t('A theme file can be 25 MB at most.'), { tone: 'danger' }); return }
    setBusy(true)
    try {
      const made = await addTheme(http, f, 'application/zip', { for: forAll ? 'everyone' : 'me', name: f.name.slice(0, 200) })
      reload(); toast(t('“{name}” is installed', { name: made.name }), { tone: 'ok' })
    } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }

  const card = (id: string, name: string, about: string, scene: React.ReactNode, extra?: React.ReactNode) => (
    <div key={id} className={'theme-card' + (id === current ? ' active' : '')} onMouseEnter={() => setPeek(id)} onFocus={() => setPeek(id)}>
      <button type="button" className="theme-pick" aria-pressed={id === current} disabled={!!required || busy} onClick={() => void choose(id, t('Theme: {name}', { name }))}>
        {scene}
        <span className="theme-name">{name}</span>
        <span className="muted">{about}</span>
      </button>
      {extra && <div className="theme-actions">{extra}</div>}
    </div>
  )

  return (
    <Section id="theme" title={t('Theme')} desc={required ? <><IconLock /> {lockText(required)}.</> : t('The colours, light or dark. Automatic follows this device’s own setting.')}>
      <ScopeChoice scope={scope} setScope={setScope} admin={admin} />
      <div className="theme-stage">
        {shown === AUTO ? pair(true) : (
          <>
            <ThemeScene colors={stage} radius={radiusOf(shownTheme)} big />
            <span aria-hidden="true"><LayoutThumb wire={wires[look] as WireMap | undefined} formFactor={formFactor as keyof WireMap} colours={{ bg: stage.bg, surface: stage.bg2, accent: stage.accent }} /></span>
          </>
        )}
        <p className="theme-stage-caption"><b>{shown === AUTO ? t('Automatic') : shownTheme?.name}</b>{' '}
          <span className="muted">{peek && peek !== current ? t('Preview. Choose it to use it.') : current ? t('In use') : t('The look’s own theme')}</span></p>
      </div>
      <div className="theme-grid" role="group" aria-label={t('Themes')} onMouseLeave={() => setPeek(null)}
        onBlur={(e) => { if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setPeek(null) }}>
        {card(AUTO, t('Automatic'), t('Light or dark, as this device is set.'), pair())}
        {themes.map((th) => card(th.id, th.name,
          th.description || (th.own ? t('Yours only') : th.author ? t('by {name}', { name: th.author }) : th.scheme === 'light' ? t('Light') : t('Dark')),
          <ThemeScene colors={colorsOf(th)} radius={radiusOf(th)} />,
          <>
            <Link className="btn sm ghost square" to={`/settings/appearance/theme/${encodeURIComponent(th.id)}`} aria-label={mayDelete(th, role) ? t('Edit the {name} theme', { name: th.name }) : t('Make a copy of the {name} theme', { name: th.name })}><IconEdit /></Link>
            <IconButton size="sm" label={t('Export the {name} theme', { name: th.name })} onClick={() => void save(th)}><IconDownload /></IconButton>
            {mayDelete(th, role) && <IconButton size="sm" label={t('Delete the {name} theme', { name: th.name })} onClick={() => void remove(th)}><IconTrash /></IconButton>}
          </>,
        ))}
      </div>
      <div className="panel-actions">
        <LinkButton variant="primary" icon={<IconPlus />} to="/settings/appearance/theme/new">{t('Make your own')}</LinkButton>
        <TvPart id="appearance.import">
          <input ref={file} type="file" accept=".zip,application/zip" hidden aria-label={t('Theme file')} onChange={(e) => { const f = e.target.files?.[0]; if (f) void bring(f, admin && scope === 'everyone'); e.target.value = '' }} />
          <Button disabled={busy} onClick={() => file.current?.click()}>{admin && scope === 'everyone' ? t('Import a theme for everyone…') : t('Import a theme for me…')}</Button>
        </TvPart>
        <LinkButton variant="ghost" to="/settings/appearance/layout">{t('Edit layout…')}</LinkButton>
        {admin && <LinkButton variant="ghost" to="/design">{t('Design system')}</LinkButton>}
      </div>
      {!required && (
        <Row label={t('The look’s own theme')} desc={t('Drop the theme chosen here and wear the one the look comes with.')}>
          <Button size="sm" variant="ghost" disabled={!here?.theme || busy} onClick={() => void choose(undefined, t('The look’s own theme'))}>{t('Use it')}</Button>
        </Row>
      )}
    </Section>
  )
}
