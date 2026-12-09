// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useModuleWeb } from '../moduleRegistry'
import { lazy, Suspense, useEffect, useRef, useState, type CSSProperties } from 'react'
import { Link, useNavigate } from 'react-router-dom'
import { IconDownload, IconLock, IconPlus } from '../icons'
import { api, getToken, mediaUrl, serverBase } from '../api'
import BrandDialog from '../components/BrandDialog'
import { Brand, BrandMark } from '../components/common'
import { num, t, tk, tx } from '../i18n'
import { toast, useApp } from '../state'
import { applyTheme, AUTO_THEME, currentLook, loadThemeOverrides, currentThemeId, CUSTOM_THEME, deviceTheme, setCustomThemeCss, setDeviceTheme, type ThemeMeta } from '../theme'
import NavCustomize from '../shell/NavCustomize'
import { useMenu } from '../shell/useNav'
import { bump } from '../sdui/client'
import { query } from '../sdui/device'
import { useDevice } from '../sdui/useSdui'
import { announce } from '../a11y'
import { globalView, setGlobalView, type ViewPrefs } from '../player/viewPrefs'
import { Button } from '../ui/Button'
import { Segmented } from '../ui/Choice'
import { DENSITIES, setDensity, useDensity, type Density } from '../ui/density'
import { Field, Input, Switch } from '../ui/Field'
import { ask } from '../ui/Overlay'
import { Notice } from '../ui/Surface'
import { makeTheme, themeColors, themeCss, type MakerInput } from '../ui/themeMaker'
import { tiltBlocked } from '../ui/tilt'
import { setTvMode, useTvMode } from '../tvmode/mode'
import { useUserPref } from '../ui/userPrefs'
import { useKeyLegendShown } from '../ui/keyLegendPref'
import { useLegalNotesShown } from '../ui/legalNotesPref'
import { jumpTo } from './settings/jump'
import { LAYOUT_EVENT } from '../shell/layoutEvent'
import { LayoutThumb } from '../ui/LayoutThumb'
import type { WireMap } from '../ui/layoutSpecs'
import { Row, Section } from './settings/ui'
import AutoSkipSection from './settings/AutoSkip'
import { TvPart } from '../tvmode/OnAComputer'

const TvLookSettings = lazy(() => import('./tv/TvLookSettings'))
const WittyTvLookSection = lazy(() => import('./tv/WittyTvLookPrompt').then((m) => ({ default: m.WittyTvLookSection })))
const EngineColours = lazy(() => import('./settings/EngineColours'))
const PersonalColours = lazy(() => import('./settings/EngineColours').then((m) => ({ default: m.PersonalColours })))

// Appearance: the app's theme first, then colours of your own, where the menus sit and how
// things move, then the look of the parts of the app that have one of their own, and the
// server's name. Each is a section the page's contents and settings search can jump to.

const SCENE_VARS: Record<string, string> = { bg: '--bg', bg2: '--bg-2', bg3: '--bg-3', bg4: '--bg-4', fg: '--fg', fg2: '--fg-2', fg3: '--fg-3', accent: '--accent', accentHover: '--accent-2', accentFg: '--accent-fg', accentText: '--accent-text' }

// A small piece of the app in a theme's colours, drawn with the real classes, so what
// you see is what you get before choosing anything. big: the large preview, with more in it.
function ThemeScene({ colors, radius, preview, big }: { colors?: Record<string, string>; radius?: number; preview?: ThemeMeta['preview']; big?: boolean }) {
  const vars: Record<string, string> = {}
  for (const [k, v] of Object.entries(SCENE_VARS)) if (colors?.[k]) vars[v] = colors[k]
  if (!colors && preview) {
    const p: Record<string, string | undefined> = { '--bg': preview.bg, '--bg-2': preview.surface, '--bg-3': preview.surface, '--fg': preview.text, '--fg-2': preview.text, '--fg-3': preview.text, '--accent': preview.accent, '--accent-text': preview.accent }
    for (const [k, v] of Object.entries(p)) if (v) vars[k] = v
  }
  if (radius !== undefined) vars['--radius'] = radius + 'px'
  return (
    <span className={'theme-scene' + (big ? ' big' : '')} style={vars as CSSProperties} aria-hidden="true">
      <span className="ts-bar"><i className="ts-dot" /><span className="ts-link on">{t('Home')}</span><span className="ts-link">{t('Movies')}</span>{big && <><span className="ts-link">{t('Shows')}</span><span className="ts-link">{t('Music')}</span></>}</span>
      <span className="ts-body">
        <span className="ts-posters"><i /><i /><i />{big && <><i /><i /><i /></>}</span>
        <span className="ts-text"><b>{t('Title')}</b><small>{t('A line of detail')}</small><span className="btn primary sm">{t('Play')}</span></span>
      </span>
    </span>
  )
}

const FRESH_MAKER: MakerInput = { name: 'My theme', scheme: 'dark', accent: '#2f6fed', tint: '#2f6fed', corners: 'soft' }

// Colours of your own: a few choices, and the rest follows. It shows as you choose, and is
// used once you say so.
function ColourMaker({ start, admin, inUse, onDevice, onServer }: { start: MakerInput; admin: boolean; inUse: boolean; onDevice: (i: MakerInput) => void; onServer: (i: MakerInput) => Promise<void> }) {
  const [i, setI] = useState(start)
  const set = (p: Partial<MakerInput>) => setI((x) => ({ ...x, ...p }))
  const made = makeTheme(i)
  const changed = JSON.stringify(i) !== JSON.stringify(start)
  return (
    <div className="theme-maker">
      <div className="form full">
        <Field label={t('Name')}><Input value={i.name} maxLength={40} onChange={(e) => set({ name: e.target.value })} /></Field>
        <div className="nav-custom-opt"><span>{t('Light or dark')}</span>
          <Segmented label={t('Light or dark')} value={i.scheme} onChange={(scheme) => set({ scheme })} options={[{ value: 'dark', label: t('Dark') }, { value: 'light', label: t('Light') }]} />
        </div>
        <div className="theme-maker-colours">
          <Field label={t('Accent')} hint={t('Buttons and highlights')}><Input className="theme-colour" type="color" value={i.accent} onChange={(e) => set({ accent: e.target.value })} /></Field>
          <Field label={t('Background tint')} hint={t('A hint of colour in the page')}><Input className="theme-colour" type="color" value={i.tint} onChange={(e) => set({ tint: e.target.value })} /></Field>
        </div>
        <div className="nav-custom-opt"><span>{t('Corners')}</span>
          <Segmented label={t('Corners')} value={i.corners} onChange={(corners) => set({ corners })} options={[{ value: 'square', label: t('Crisp') }, { value: 'soft', label: t('Soft') }, { value: 'round', label: t('Round') }]} />
        </div>
        <div className="panel-actions">
          <Button variant="primary" disabled={!i.name.trim() || (inUse && !changed)} onClick={() => onDevice(i)}>{inUse && !changed ? t('In use on this device') : t('Use on this device')}</Button>
          {admin && <Button disabled={!i.name.trim()} onClick={() => onServer(i)}>{t('Add for everyone')}</Button>}
          {changed && <Button variant="ghost" onClick={() => setI(start)}>{t('Undo changes')}</Button>}
        </div>
      </div>
      <div className="theme-maker-preview">
        <ThemeScene colors={themeColors(made)} radius={made.radius} big />
        {made.adjusted && <Notice>{t('Your accent was adjusted a little so the words on it stay readable.')}</Notice>}
      </div>
    </div>
  )
}

export default function AppearanceSettings() {
  const { user, brandName, serverTheme, setServerTheme } = useApp()
  const [naming, setNaming] = useState(false)
  const [themes, setThemes] = useState<ThemeMeta[]>([])
  const [mine, setMine] = useState(deviceTheme())
  // The theme the pointer or the focus is on (its card, or a button on it): the large preview
  // shows it before it's chosen.
  const [peek, setPeek] = useState<string | null>(null)
  const [custom, setCustom] = useUserPref<MakerInput | null>('customTheme', null)
  const fileRef = useRef<HTMLInputElement | null>(null)
  const load = () => api.get<{ themes: ThemeMeta[] }>('/themes').then((r) => setThemes(r.themes)).catch(() => {})
  useEffect(() => { load() }, [])

  const admin = !!user?.isAdmin
  const tuner = useModuleWeb().some((m) => m.module === 'wittytuner')
  // A profile's own colours, where the server keeps them (feature theme-personal).
  const fallback = currentThemeId(serverTheme)
  const active = currentLook()?.requiredTheme?.value || mine || fallback
  // An administrator can require a theme: it shows locked and nothing here changes it.
  const required = currentLook()?.requiredTheme
  // The server is asked again, so the scene and finish are this theme's, not the last one's.
  const useHere = (id: string) => { if (required) return; setDeviceTheme(id); setMine(id); applyTheme(id || serverTheme); void loadThemeOverrides() }
  const makeDefault = async (id: string) => {
    try { await api.put('/settings', { theme: id }); setServerTheme(id); toast(t('Everyone starts with this theme now'), { tone: 'ok' }) } catch (e) { toast((e as Error).message, { tone: 'danger' }) }
  }
  const upload = async (f: File, mineOnly = false) => {
    const headers: Record<string, string> = { 'Content-Type': 'application/zip' }
    const tok = getToken()
    if (tok) headers.Authorization = 'Bearer ' + tok
    const res = await fetch(`${serverBase()}/api/${mineOnly ? 'themes/mine' : 'themes'}?name=${encodeURIComponent(f.name)}`, { method: 'POST', headers, body: f, credentials: 'same-origin' })
    const data = await res.json().catch(() => ({}))
    if (!res.ok) { toast(data.error || t('That theme couldn’t be installed'), { tone: 'danger' }); return }
    toast(t('“{name}” is installed', { name: data.name }), { tone: 'ok' })
    load()
  }
  const remove = async (th: ThemeMeta) => {
    if (!await ask({ title: t('Remove “{name}”?', { name: th.name }), body: t('Its ZIP is deleted from the server’s themes folder.'), confirm: t('Remove theme'), danger: true })) return
    try { await api.del(`/themes/${th.id}`); if (mine === th.id) useHere(''); load() } catch (e) { toast((e as Error).message, { tone: 'danger' }) }
  }
  const madeForDevice = (i: MakerInput) => {
    setCustomThemeCss(themeCss(i))
    setCustom(i).catch(() => { /* it's still on this device */ })
    useHere(CUSTOM_THEME)
    toast(t('“{name}” is your theme on this device', { name: i.name }), { tone: 'ok' })
  }
  const madeForServer = async (i: MakerInput) => {
    const made = makeTheme(i)
    try {
      const meta = await api.post<ThemeMeta>('/themes/custom', { name: i.name, scheme: i.scheme, colors: made.vars, radius: made.radius })
      await load()
      useHere(meta.id)
      toast(t('“{name}” is on the server', { name: meta.name }), { tone: 'ok' })
    } catch (e) { toast((e as Error).message, { tone: 'danger' }) }
  }
  const customMade = custom && makeTheme(custom)
  const colorsOf = (id: string) => themes.find((t) => t.id === id)?.colors

  // What the large preview shows: the theme being looked at, or the one in use.
  const shown = peek ?? (mine === AUTO_THEME || mine === CUSTOM_THEME ? mine : active)
  const shownTheme = themes.find((t) => t.id === shown)
  const shownName = shown === AUTO_THEME ? t('Automatic') : shown === CUSTOM_THEME ? custom?.name || t('Your own') : shownTheme?.name || ''
  const peeking = peek !== null && peek !== (mine || active)
  const hover = (id: string) => ({ onMouseEnter: () => setPeek(id), onFocus: () => setPeek(id) })

  return (
    <>
      <Section id="theme" title={tk('Theme')} desc={required ? <><IconLock /> {lockText(required)}. {t('It can’t be changed here: an administrator changes it in')} <Link to="/settings/pages/layouts">{t('Pages & menu, Looks')}</Link>.</> : mine
        ? <>{t('This device has its own theme.')} <button type="button" className="linkish" onClick={() => useHere('')}>{t('Follow the server’s')}</button></>
        : t('This device follows the server’s theme. Choosing one here changes this device only.')}>
        <div className="theme-stage">
          {shown === AUTO_THEME
            ? <span className="theme-scene-pair big" aria-hidden="true"><ThemeScene colors={colorsOf('default')} radius={10} big /><ThemeScene colors={colorsOf('light')} radius={10} big /></span>
            : shown === CUSTOM_THEME && customMade
              ? <ThemeScene colors={themeColors(customMade)} radius={customMade.radius} big />
              : <ThemeScene colors={shownTheme?.colors} radius={shownTheme?.radius} preview={shownTheme?.preview} big />}
          {shownName && <p className="theme-stage-caption"><b>{shownName}</b> <span className="muted">{peeking ? t('Preview. Choose it to use it.') : required ? t('Required, so this is what this device wears') : t('In use on this device')}</span></p>}
        </div>
        <div className="theme-grid" role="radiogroup" aria-label={t('Themes')} onMouseLeave={() => setPeek(null)}
          onBlur={(e) => { if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setPeek(null) }}>
          <div className={'theme-card' + (mine === AUTO_THEME ? ' active' : '')} {...hover(AUTO_THEME)}>
            <button type="button" className="theme-pick" role="radio" aria-checked={mine === AUTO_THEME} onClick={() => useHere(AUTO_THEME)}>
              <span className="theme-scene-pair" aria-hidden="true">
                <ThemeScene colors={colorsOf('default')} radius={10} />
                <ThemeScene colors={colorsOf('light')} radius={10} />
              </span>
              <span className="theme-name">{t('Automatic')}</span>
              <span className="muted">{t('Light or dark, as this device is set.')}</span>
            </button>
          </div>
          {themes.map((th) => (
            <div key={th.id} className={'theme-card' + (th.id === active ? ' active' : '')} {...hover(th.id)}>
              <button type="button" className="theme-pick" role="radio" aria-checked={th.id === active} onClick={() => useHere(th.id)}>
                <ThemeScene colors={th.colors} radius={th.radius} preview={th.preview} />
                <span className="theme-name">{th.name}{th.id === fallback && <span className="pill">{t('default')}</span>}</span>
                <span className="muted">{th.description || (th.author ? t('by {name}', { name: th.author }) : '')}</span>
              </button>
              <div className="theme-actions">
                {admin && th.id !== fallback && <Button size="sm" variant="ghost" onClick={() => makeDefault(th.id)}>{t('Make default')}</Button>}
                {admin && !th.builtin && <Button size="sm" variant="danger" onClick={() => remove(th)}>{t('Remove')}</Button>}
                <a className="btn sm ghost square theme-dl" href={mediaUrl(`/api/themes/${th.id}/download`)} aria-label={t('Download the {name} theme', { name: th.name })} title={t('Download, as a starting point for your own')}><IconDownload /></a>
              </div>
            </div>
          ))}
          {custom && customMade && (
            <div className={'theme-card' + (mine === CUSTOM_THEME ? ' active' : '')} {...hover(CUSTOM_THEME)}>
              <button type="button" className="theme-pick" role="radio" aria-checked={mine === CUSTOM_THEME} onClick={() => { setCustomThemeCss(themeCss(custom)); useHere(CUSTOM_THEME) }}>
                <ThemeScene colors={themeColors(customMade)} radius={customMade.radius} />
                <span className="theme-name">{custom.name}</span>
                <span className="muted">{t('Made by you, for this device.')}</span>
              </button>
              <div className="theme-actions"><Button size="sm" variant="ghost" onClick={() => jumpTo('colours')}>{t('Change its colours')}</Button></div>
            </div>
          )}
        </div>
        <div className="panel-actions">
          <Button icon={<IconPlus />} onClick={() => jumpTo('colours')}>{t('Make your own')}</Button>
          <TvPart id="appearance.import">
            <input ref={fileRef} type="file" accept=".zip,application/zip" hidden aria-label={t('Theme ZIP')} onChange={(e) => { const f = e.target.files?.[0]; if (f) void upload(f, !admin); e.target.value = '' }} />
            <Button variant="ghost" disabled={!!required} onClick={() => fileRef.current?.click()}>{t('Import a theme…')}</Button>
          </TvPart>
          <Link className="small-note" to="/help/themes">{t('How themes work')}</Link>
        </div>
      </Section>
      <Section title={tk('Colours')} desc={t('Make a theme of your own from a few colours, and see it as you go. Every colour is checked as it’s made, so text stays easy to read. WittyTV, with live TV, has colours of its own, further down.')}>
        <TvPart id="appearance.colours">
          <ColourMaker key={custom ? 'mine' : 'fresh'} start={custom || { ...FRESH_MAKER, name: t('My theme') }} admin={admin} inUse={mine === CUSTOM_THEME} onDevice={madeForDevice} onServer={madeForServer} />
        </TvPart>
      </Section>
      <LayoutSection />
      <MotionSection />
      {/* WittyTV's look belongs to WittyTuner: hidden until it is installed, and asked for once after a fresh install. */}
      {tuner && <Suspense fallback={null}><WittyTvLookSection /><TvLookSettings /></Suspense>}
      {admin && <TvPart id="appearance.engine-colours"><Suspense fallback={null}><EngineColours /></Suspense></TvPart>}
      <TvPart id="appearance.personal-colours"><Suspense fallback={null}><PersonalColours /></Suspense></TvPart>
      <PlayerSection />
      {/* A profile's own choice. An administrator has it under Playback, a page the others don't get. */}
      {!admin && <AutoSkipSection />}
      {admin && (
        <Section id="name" title={tk('Name and logo')} desc={t('Shown in the corner, on the sign-in page and in the browser tab. The license notice in Settings, About always remains.')}>
          <div className="brand-now">
            <div className="brand"><BrandMark /><Brand name={brandName} /></div>
            <TvPart id="appearance.brand"><Button onClick={() => setNaming(true)}>{t('Edit name and logo…')}</Button></TvPart>
          </div>
          {naming && <BrandDialog onClose={() => setNaming(false)} />}
        </Section>
      )}
    </>
  )
}

// The experiences a server offers (docs/SDUI.md, "Experiences"): one for this profile on this device, kept by the
// server; "As the server sets it" follows the administrator's choice. An administrator can require one, and it then
// shows locked with who set it.
type ExperienceCard = { id: string; name: string; tagline?: string; theme?: string; preview?: { bg: string; surface: string; accent: string }; nav: Record<string, string>; wire?: WireMap }
const lockText = (r: { by?: string; scope: string }) => {
  const name = r.by || t('an administrator')
  return r.scope === 'everyone' ? t('Required by {name} for everyone', { name }) : r.scope === 'kids' ? t('Required by {name} for kids profiles', { name }) : t('Required by {name}', { name })
}

// The look on this device, in two pages: first the layout (each look's wireframe as a phone shows it), then its
// colours (the chosen layout large, in the theme being tried, and every theme drawn in it). "Use this" keeps both.
function ServerLookRows({ choice }: { choice: NonNullable<ReturnType<typeof useMenu>['experiences']> }) {
  const { serverTheme } = useApp()
  const [busy, setBusy] = useState('')
  const [cards, setCards] = useState<ExperienceCard[]>([])
  const [themes, setThemes] = useState<ThemeMeta[]>([])
  const [page, setPage] = useState<1 | 2>(1)
  const [layout, setLayout] = useState(choice.current)
  const [colour, setColour] = useState(deviceTheme() || serverTheme)
  const file = useRef<HTMLInputElement | null>(null)
  const device = useDevice()
  // Drawn as this device shows it: an upright phone, a tablet, a computer or a TV.
  const here = device.formFactor as keyof WireMap
  const loadThemes = () => api.get<{ themes: ThemeMeta[] }>('/themes').then((r) => setThemes(r.themes)).catch(() => {})
  useEffect(() => { api.get<{ experiences: ExperienceCard[] }>('/sdui/experiences').then((r) => setCards(r.experiences)).catch(() => {}) }, [])
  useEffect(() => { void loadThemes() }, [])
  useEffect(() => { setLayout(choice.current) }, [choice.current])
  const lookPath = () => choice.url.replace(/^\/api(\/v1)?/, '') + (choice.url.includes('?') ? '&' : '?') + query(device)
  const lockedLook = !!choice.required
  const lockedTheme = !!currentLook()?.requiredTheme
  const picked = cards.find((x) => x.id === layout)
  const useThis = async () => {
    setBusy('save')
    try {
      if (!lockedLook && layout !== choice.current) await api.put(lookPath(), { experience: layout })
      if (!lockedTheme) { setDeviceTheme(colour === serverTheme ? '' : colour); applyTheme(colour) }
      bump(); void loadThemeOverrides()
      announce(t('Look: {look}, colours: {colours}', { look: picked?.name || layout, colours: themes.find((x) => x.id === colour)?.name || colour }))
      setPage(1)
    } catch (e) { toast((e as Error).message, { tone: 'danger' }) } finally { setBusy('') }
  }
  const followServer = async () => {
    setBusy('server')
    try { await api.del(lookPath()); bump(); void loadThemeOverrides(); announce(t('Look: as the server sets it')) } catch (e) { toast((e as Error).message, { tone: 'danger' }) } finally { setBusy('') }
  }
  const importZip = async (f: File) => {
    const headers: Record<string, string> = { 'Content-Type': 'application/zip' }
    const tok = getToken()
    if (tok) headers.Authorization = 'Bearer ' + tok
    const res = await fetch(`${serverBase()}/api/themes/mine?name=${encodeURIComponent(f.name)}`, { method: 'POST', headers, body: f, credentials: 'same-origin' })
    const data = await res.json().catch(() => ({}))
    if (!res.ok) { toast(data.error || t('That theme couldn’t be installed'), { tone: 'danger' }); return }
    await loadThemes()
    if (data.id) setColour(data.id)
  }
  const current = choice.chosen || ''
  // A required look is the only one shown, and nothing can be pressed.
  const options = lockedLook ? [{ value: choice.required!.value, label: cards.find((c) => c.id === choice.required!.value)?.name || choice.required!.value }] : choice.options
  if (page === 2) {
    // Only the themes, as the layout step has only the layouts: each card is the chosen layout in that theme.
    return (
      <>
        <h3 className="look-step">{t('Choose colours')}</h3>
        <div className="layout-opts look-opts" role="radiogroup" aria-label={t('Colours')}>
          {themes.map((th) => (
            <button key={th.id} type="button" role="radio" aria-checked={th.id === colour} disabled={lockedTheme} className={'layout-opt' + (th.id === colour ? ' on' : '')} onClick={() => { setColour(th.id); applyTheme(th.id) }}>
              <LayoutThumb wire={picked?.wire} formFactor={here} colours={th.preview} />
              <b>{th.name}</b>
            </button>
          ))}
        </div>
        <div className="panel-actions">
          <input ref={file} type="file" accept=".zip,application/zip" hidden aria-label={t('Theme ZIP')} onChange={(e) => { const f = e.target.files?.[0]; if (f) void importZip(f); e.target.value = '' }} />
          <Button variant="ghost" disabled={lockedTheme} onClick={() => file.current?.click()}>{t('Import a theme…')}</Button>
          <Button variant="ghost" onClick={() => { applyTheme(deviceTheme() || serverTheme); setPage(1) }}>{t('Back')}</Button>
          <Button variant="primary" busy={busy === 'save'} onClick={() => void useThis()}>{t('Use this')}</Button>
        </div>
      </>
    )
  }
  return (
    <>
      <h3 className="look-step">{t('Choose a layout')}</h3>
      {lockedLook && <p className="small-note" role="status"><IconLock /> {lockText(choice.required!)}. {t('An administrator changes it in')} <Link to="/settings/pages/layouts">{t('Pages & menu, Looks')}</Link>.</p>}
      <div className="layout-opts look-opts" role="radiogroup" aria-label={t('Layout on this device')}>
        {options.map((o) => {
          const c = cards.find((x) => x.id === o.value)
          const on = layout === o.value
          return (
            <button key={o.value} type="button" role="radio" aria-checked={on} disabled={!!busy || lockedLook} className={'layout-opt' + (on ? ' on' : '')} onClick={() => setLayout(o.value)}>
              <LayoutThumb wire={c?.wire} formFactor={here} colours={c?.preview} />
              <b>{o.label}</b><span className="muted">{c?.tagline || ''}</span>
            </button>
          )
        })}
      </div>
      <div className="panel-actions">
        {lockedTheme
          ? <Button variant="primary" busy={busy === 'save'} disabled={lockedLook} onClick={() => void useThis()}>{t('Continue')}</Button>
          : <Button variant="primary" onClick={() => setPage(2)}>{t('Next')}</Button>}
      </div>
      {!lockedLook && (
        <Row label={t('As the server sets it')} desc={current ? t('This device has a look of its own. Go back to the one the server gives everyone.') : t('This device follows the server’s look.')}>
          <Button size="sm" variant="ghost" disabled={!current || !!busy} onClick={() => void followServer()}>{t('Use the server’s')}</Button>
        </Row>
      )}
    </>
  )
}

// Where the navigation sits on this device, and what's in it.
function LayoutSection() {
  const menu = useMenu()
  return (
    <Section title={tk('Look')} desc={<>{t('How the app looks and is laid out on this device: where the menu is, how pages are drawn, its finish and type. Choose a layout, then its colours. Kept for you on this device; your other devices keep their own.')} {t('Rearrange a page with')} <b>{t('Customise this page')}</b> {t('at its foot.')}</>}>
      {menu.experiences && <ServerLookRows choice={menu.experiences} />}
      <Row label={t('Edit layout')} desc={t('Move the menu, the server’s name, search, the Dock and the spotlight, or hide what you don’t use: for you on this device, or for everyone.')}><Button onClick={() => window.dispatchEvent(new Event(LAYOUT_EVENT))}>{t('Edit layout…')}</Button></Row>
      <TvPart id="appearance.layout"><NavCustomize /></TvPart>
      <DensityRow />
    </Section>
  )
}

// How closely things are spaced on this device.
function DensityRow() {
  const d = useDensity()
  const names: Record<Density, string> = { comfortable: t('Comfortable'), compact: t('Compact'), spacious: t('Spacious') }
  return (
    <Row label={t('Spacing')} desc={t('How closely things sit on this device. Compact fits more on the screen; spacious gives everything room. Touch screens keep their full-size buttons.')}>
      <Segmented label={t('Spacing')} value={d} onChange={(v) => setDensity(v as Density)} options={DENSITIES.map((v) => ({ value: v, label: names[v] }))} />
    </Row>
  )
}

// Moving posters, and this screen's distance from the sofa.
function MotionSection() {
  const [tilt, setTilt] = useUserPref('posterTilt', true)
  const [canvases, setCanvases] = useUserPref('canvases', true)
  const [keys, setKeys] = useKeyLegendShown()
  const [legal, setLegal] = useLegalNotesShown()
  const tv = useTvMode()
  const go = useNavigate()
  const blocked = tiltBlocked()
  return (
    <Section title={tk('Motion and big screens')}>
      <Row label={t('Moving posters')} desc={<>{t('Movie and show posters lean toward the pointer, or settle in as a remote reaches them.')} {blocked ? t('Off here: {reason}', { reason: tx(blocked) }) : t('Follows you to your other devices.')}</>}>
        <Switch label={t('Moving posters')} checked={tilt && !blocked} disabled={!!blocked} onChange={(on) => setTilt(on).catch(() => toast(t('Could not save that'), { tone: 'danger' }))} />
      </Row>
      <Row label={t('Moving backgrounds')} desc={t("A song, album or title that has a canvas plays it behind the page: a short, silent, looping video. Off shows the still artwork. It's also left out when this device is set to reduce motion or save data, and away from home when streams are limited. Follows you to your other devices.")}>
        <Switch label={t('Moving backgrounds')} checked={canvases} onChange={(on) => setCanvases(on).catch(() => toast(t('Could not save that'), { tone: 'danger' }))} />
      </Row>
      <Row label={t('Key legend')} desc={t('The keys for the keyboard or controller in use, along the bottom of the screen. Off hides them; the keys still work, and ? lists them. Follows you to your other devices.')}>
        <Switch label={t('Key legend')} checked={keys} onChange={(on) => setKeys(on).catch(() => toast(t('Could not save that'), { tone: 'danger' }))} />
      </Row>
      <Row label={t('Legal notices')} desc={t('The short notices at the foot of pages, about where media, listings and pictures come from. Off folds each to a small Legal notice button that opens them again; Settings, Legal always has them in full. Follows you to your other devices and apps.')}>
        <Switch label={t('Legal notices')} checked={legal} onChange={(on) => setLegal(on).catch(() => toast(t('Could not save that'), { tone: 'danger' }))} />
      </Row>
      <Row label={t('TV mode')} desc={t('Laid out and driven like the Apple TV and Android TV apps, with a remote or a controller, for a screen across the room. Only on this device.')}>
        <Switch label={t('TV mode')} checked={tv} onChange={(on) => { setTvMode(on); if (on) go('/') }} />
      </Row>
    </Section>
  )
}

// How videos look while they play: the player's own gear menu has the same, and can also keep
// choices for one disc or video, which then win over these.
function PlayerSection() {
  const [v, setV] = useState(globalView)
  const set = (p: Partial<ViewPrefs>) => { setGlobalView(p); setV((x) => ({ ...x, ...p })) }
  return (
    <Section title={tk('Player')} desc={t('How videos look while they play, on this device. A disc or video you’ve set differently from the player’s own menu keeps its own.')}>
      <Row label={t('Control bar')} desc={t('Detailed puts every button on the bar. Simple keeps the picture clear: play and the skips in the middle, and the rest (sound, subtitles, quality, speed, scenes) in one Options menu. Automatic is simple on a phone or tablet and detailed on a wider screen.')}>
        <Segmented label={t('Control bar')} value={v.controls} onChange={(controls) => set({ controls })}
          options={[{ value: 'auto', label: t('Automatic') }, { value: 'detailed', label: t('Detailed') }, { value: 'simple', label: t('Simple') }]} />
      </Row>
      <Row label={t('Seek bar')} desc={t('The timeline under the picture.')}><Switch label={t('Seek bar')} checked={v.seekBar} onChange={(seekBar) => set({ seekBar })} /></Row>
      <Row label={t('Chapter marks')} desc={t('Where chapters start, on the timeline.')}><Switch label={t('Chapter marks')} checked={v.chapterMarks} onChange={(chapterMarks) => set({ chapterMarks })} /></Row>
      <Row label={t('Hide the controls after')}>
        <Segmented label={t('Hide the controls after')} value={String(v.hideAfter)} onChange={(s) => set({ hideAfter: Number(s) })}
          options={[{ value: '2', label: t('{n} s', { n: num(2) }) }, { value: '3.5', label: t('{n} s', { n: num(3.5) }) }, { value: '6', label: t('{n} s', { n: num(6) }) }, { value: '0', label: t('Never') }]} />
      </Row>
      <Row label={t('Picture')} desc={t('Fit shows all of it, with black bars where the shapes differ. Fill zooms in to fill the screen.')}>
        <Segmented label={t('Picture')} value={v.picture} onChange={(picture) => set({ picture })} options={[{ value: 'fit', label: t('Fit') }, { value: 'fill', label: t('Fill screen') }]} />
      </Row>
      <Row label={t('Disc subtitle size')} desc={t('Subtitles drawn by DVDs and Blu-rays.')}>
        <Segmented label={t('Disc subtitle size')} value={String(v.subtitleSize)} onChange={(s) => set({ subtitleSize: Number(s) })}
          options={[{ value: '0.8', label: t('S') }, { value: '1', label: t('M') }, { value: '1.25', label: t('L') }, { value: '1.5', label: t('XL') }]} />
      </Row>
    </Section>
  )
}
