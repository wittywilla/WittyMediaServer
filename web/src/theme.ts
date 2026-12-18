// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { api, serverBase } from './api'
import type { StyledPart } from './brandStyle.ts'
import { overrideDeclarations, safeColour, themeQuery, type ResolvedTheme, type SceneLayer } from './themeOverrides'
import { themeDeclarations } from './ui/themeMaker'

// Themes are ZIPs on the server (see docs/THEMES.md). The server default can
// be overridden per device; the choice lives in localStorage.

export type ThemeMeta = {
  id: string; name: string; description?: string; author?: string; version?: string; scheme: 'dark' | 'light'; builtin?: boolean
  preview: { bg?: string; surface?: string; text?: string; accent?: string }; size: number; modTime: number
  colors?: Record<string, string>; radius?: number
}

// Themes that used to ship, and today's look for each. The server knows these too.
const RETIRED: Record<string, string> = {
  dark: 'default', 'dark-purple': 'default', 'dark-pink': 'default', 'dark-blue': 'midnight', 'dark-red': 'cinema', 'dark-orange': 'cinema', 'dark-gold': 'cinema', 'dark-green': 'evergreen', 'dark-teal': 'evergreen',
  'light-blue': 'light', 'light-purple': 'light', 'light-pink': 'light', 'light-teal': 'light', 'light-red': 'paper', 'light-orange': 'paper', 'light-gold': 'paper', 'light-green': 'paper',
}
export const currentThemeId = (id: string) => RETIRED[id] || id

const KEY = 'wms.theme'
const CUSTOM_CSS = 'wms.customTheme'

// A look made in the theme maker just for this device: it's only colours, kept here
// as the stylesheet it became, so it applies before anything else has loaded.
export const CUSTOM_THEME = 'custom'
export const customThemeCss = () => { try { return localStorage.getItem(CUSTOM_CSS) || '' } catch { return '' } }
export const setCustomThemeCss = (css: string) => { try { localStorage.setItem(CUSTOM_CSS, css) } catch { /* it lasts until the page reloads */ } }
// It's set as properties on <html>, through the CSSOM: the server's content security policy
// (style-src 'self') refuses a <style> element made here, which left the page with no theme at all.
let customProps: string[] = []
function clearCustom() {
  const root = document.documentElement.style
  for (const p of customProps) root.removeProperty(p)
  customProps = []
}
function applyCustom(css: string) {
  document.querySelectorAll('link[data-wms-theme]').forEach((l) => l.remove())
  clearCustom()
  for (const [name, value] of themeDeclarations(css)) { document.documentElement.style.setProperty(name, value); customProps.push(name) }
  document.documentElement.dataset.theme = CUSTOM_THEME
}

export const deviceTheme = (): string => { try { return currentThemeId(localStorage.getItem(KEY) || '') } catch { return '' } }
export const setDeviceTheme = (id: string) => { try { id ? localStorage.setItem(KEY, id) : localStorage.removeItem(KEY) } catch { /* ignore */ } }

let wanted = ''

// What the server's theme engine says an administrator changed, and the module whose page
// is showing. Set as properties on <html>, like a custom theme and for the same reason
// (the content security policy), over whatever the theme's own sheet says.
let resolved: ResolvedTheme | null = null
let moduleNow = ''
let overrideProps: string[] = []
// The experience's finish on <html>, for design2.css to answer: which experience, its type set, its effects (glass,
// gloss, glow, texture, bevel: none, subtle or full) and its density, until this device chooses its own.
const EFFECTS = ['glass', 'gloss', 'glow', 'texture', 'bevel']
// What the theme's finish and the experience's shape set on <html>: the glass and gloss recipes, the shape multiple.
let lookProps: string[] = []
const GLOSS = ['hi', 'up', 'lo', 'glow', 'edge']
// Scene: the layers behind the page (docs/THEMES.md "A scene"); components/Scene.tsx draws them.
let scene: SceneLayer[] = []
const sceneListeners = new Set<() => void>()
export const sceneLayers = () => scene
export const subscribeScene = (l: () => void) => { sceneListeners.add(l); return () => { sceneListeners.delete(l) } }
function setScene(layers: SceneLayer[]) {
  if (layers.length === scene.length && JSON.stringify(layers) === JSON.stringify(scene)) return
  scene = layers
  sceneListeners.forEach((l) => l())
}
function applyLook(look: ResolvedTheme['look']) {
  const d = document.documentElement.dataset
  const root = document.documentElement.style
  for (const p of lookProps) root.removeProperty(p)
  lookProps = []
  const put = (name: string, value: string | number) => { root.setProperty(name, String(value)); lookProps.push(name) }
  if (!look) {
    delete d.experience; delete d.type; delete d.cardSet; delete d.focusStyle; delete d.screen; delete d.scene
    for (const e of EFFECTS) delete d['fx' + e[0].toUpperCase() + e.slice(1)]
    setScene([])
    return
  }
  d.experience = look.experience
  d.type = look.type || 'system'
  d.cardSet = look.shape?.cardSet || 'poster'
  d.focusStyle = look.motion?.focus as string || 'ring'
  d.screen = look.motion?.screen as string || 'fade'
  for (const e of EFFECTS) d['fx' + e[0].toUpperCase() + e.slice(1)] = look.effects?.[e] || 'none'
  const mult = look.shape?.radiusMultiple
  if (typeof mult === 'number' && mult >= 0 && mult <= 4) put('--shape-mult', mult)
  const g = look.finish?.glass
  if (g) for (const [k, v] of [['hi', g.hi], ['lo', g.lo], ['edge', g.edge], ['shadow', g.shadow]]) { const c = safeColour(v); if (c) put('--glass-' + k, c) }
  look.finish?.gloss?.slice(0, 5).forEach((c, i) => { const ok = safeColour(c); if (ok) put('--gloss-' + GLOSS[i], ok) })
  // A theme made on this device has no scene of its own, and the server's look is for another theme.
  const layers = d.theme === CUSTOM_THEME ? [] : look.scene?.layers || []
  if (layers.length) d.scene = ''; else delete d.scene
  setScene(layers)
  if (look.density && !localStorage.getItem('wms.density')) { if (look.density === 'comfortable') delete d.density; else d.density = look.density }
}
// A look being tried, as first run offers them: only its finish, type and density, on top of what is showing.
export function trialLook(look: ResolvedTheme['look']) { applyLook(look) }
// WittyPlay Online takes over the screen with its own palette (shell/PlayChrome.tsx): while it shows, no look is worn (no
// finish, type set, shape or scene on <html>), and putting it away puts the look back as it was.
let playMode = false
export function setPlayMode(on: boolean) { if (on !== playMode) { playMode = on; applyOverrides() } }
function applyOverrides() {
  applyLook(playMode ? undefined : resolved?.look)
  const root = document.documentElement.style
  for (const p of overrideProps) root.removeProperty(p)
  overrideProps = []
  // A look made on this device is the person's own, colour by colour: nothing is laid over it.
  if (document.documentElement.dataset.theme === CUSTOM_THEME) return
  // The global overrides were chosen for the server's theme. A device showing another gets
  // only the module colours, as the server does for an account with its own theme.
  const globalApplies = !!resolved && resolved.source === 'server' && !deviceTheme()
  for (const [name, value] of overrideDeclarations(resolved, moduleNow, globalApplies)) { root.setProperty(name, value); overrideProps.push(name) }
}
// The badge the server's name has for small spaces (docs/CLIENT-API.md): kept for BrandMark to draw.
const markListeners = new Set<() => void>()
export const brandMark = () => resolved?.brand?.mark
// The name as the server colours it, ready to draw: the signed-in account's from /theme, or /status's before that.
let statusParts: StyledPart[] | undefined
export const setStatusBrandParts = (p: StyledPart[] | undefined) => { statusParts = p; markListeners.forEach((l) => l()) }
export const servedBrandParts = (): StyledPart[] | undefined => (resolved?.brand?.parts?.length ? resolved.brand.parts : statusParts)
export const servedBrandWarnings = () => resolved?.brand?.warnings
export const subscribeMark = (l: () => void) => { markListeners.add(l); return () => { markListeners.delete(l) } }
// loadThemeOverrides asks the server for the signed-in account's resolved theme, puts its
// colours on the page and hands it back (null when the server couldn't be asked).
export async function loadThemeOverrides() {
  // For this device's own look: the server keeps the choice under the name the browser gave itself (sdui/device.ts).
  let device = ''
  try { device = localStorage.getItem('wms.sdui.device') || '' } catch { /* the form factor's */ }
  // And the theme this device chose, if it did: the server answers with that theme's scene and finish.
  // And what this device is: the look (its type, finish, shape) is the experience chosen for this kind of
  // screen. Without it the server answered with the computer's, so a phone took Retro's type from a desktop.
  const q = new URLSearchParams(themeQuery(device, deviceTheme(), !!lightDevice?.matches).slice(1))
  try {
    const { currentDevice } = await import('./sdui/useDevice')
    const d = currentDevice()
    q.set('formFactor', d.formFactor); q.set('platform', d.platform)
    if (d.deviceClass) q.set('deviceClass', d.deviceClass)
  } catch { /* the server's default for a browser */ }
  try { resolved = await api.get<ResolvedTheme>('/theme' + (q.toString() ? '?' + q.toString() : '')) } catch { resolved = null }
  applyOverrides()
  // No theme chosen on this device or required: the look brings its own default theme, always the same.
  const wears = resolved?.look?.theme
  if (wears && !deviceTheme() && document.documentElement.dataset.theme !== currentThemeId(wears)) applyTheme(wears)
  window.dispatchEvent(new Event('wms-tv-look'))
  markListeners.forEach((l) => l())
  return resolved
}
// The finished look the server sent: what is required of this profile shows locked in Settings.
export const currentLook = () => resolved?.look
export function clearThemeOverrides() { resolved = null; applyOverrides() }
// setThemeModule says which module's page is showing ("" for the server's own).
export function setThemeModule(id: string) { if (id !== moduleNow) { moduleNow = id; applyOverrides() } }

// 'auto' follows the device's light or dark setting, using the two built-in looks.
export const AUTO_THEME = 'auto'
const lightDevice = typeof window !== 'undefined' && window.matchMedia ? window.matchMedia('(prefers-color-scheme: light)') : null
const resolveTheme = (id: string) => (id === AUTO_THEME ? (lightDevice?.matches ? 'light' : 'default') : currentThemeId(id))

// applyTheme loads a theme's CSS after the built-in stylesheet. The new sheet
// is added next to the current one and replaces it only once it has loaded,
// so switching never flashes an unstyled page, and a sheet that failed to
// load is fetched again the next time the theme is picked (instead of the
// click silently doing nothing because the link already pointed at it).
export function applyTheme(wantedId: string, version = '') {
  // Following the device's light or dark: the scene follows too, when this device chose it.
  if (lightDevice) lightDevice.onchange = wantedId === AUTO_THEME ? () => { applyTheme(AUTO_THEME, version); if (deviceTheme() === AUTO_THEME) void loadThemeOverrides() } : null
  const id = resolveTheme(wantedId)
  if (id === CUSTOM_THEME && customThemeCss()) { wanted = ''; applyCustom(customThemeCss()); applyOverrides(); return }
  clearCustom()
  const href = `${serverBase()}/api/themes/${encodeURIComponent(id || 'default')}/theme.css${version ? '?v=' + version : ''}`
  wanted = href
  document.documentElement.dataset.theme = id || 'default'
  applyOverrides()
  const links = Array.from(document.querySelectorAll<HTMLLinkElement>('link[data-wms-theme]'))
  const cur = links.find((l) => l.getAttribute('href') === href)
  if (cur && (cur.sheet || cur.dataset.state === 'loading')) {
    if (cur.sheet) links.forEach((l) => { if (l !== cur) l.remove() })
    return
  }
  cur?.remove()
  const link = document.createElement('link')
  link.rel = 'stylesheet'
  link.dataset.wmsTheme = '1'
  link.dataset.state = 'loading'
  link.onload = () => {
    link.dataset.state = 'ok'
    if (wanted !== href) { link.remove(); return } // a newer pick won
    link.id = 'wms-theme'
    document.querySelectorAll<HTMLLinkElement>('link[data-wms-theme]').forEach((l) => { if (l !== link) l.remove() })
  }
  link.onerror = () => link.remove()
  link.href = href
  document.head.appendChild(link)
}

let brand = 'WittyMediaServer'
let page = ''

export function applyBrand(name: string) {
  brand = name || 'WittyMediaServer'
  applyPageTitle(page)
}

// applyPageTitle puts the page's own name before the server's in the window's title, so browser
// tabs, history and a screen reader's list of windows can tell the pages apart.
export function applyPageTitle(name: string) {
  page = name || own
  document.title = page && page !== brand ? `${page} · ${brand}` : brand
}

// ownPageTitle: a page that covers the app (the player, the reader) names the window after what it
// shows, the film or the book, whatever heading the page has. '' gives the title back.
let own = ''
export function ownPageTitle(name: string) {
  own = name
  applyPageTitle(name)
}
