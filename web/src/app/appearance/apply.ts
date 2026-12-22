// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Puts the theme the server resolved for this person and device on the page (GET /theme): every colour, the corners and
// the typefaces, as properties of <html>, which the content security policy allows. The frame mounts this once.

import { useEffect, useState } from 'react'
import { tokenVar } from '../../themeOverrides.ts'
import { installDensity } from '../../ui/density'
import { useDevice } from '../../sdui/useDevice'
import { getLook, getPlacements, getTheme } from '../api/client.generated'
import { useChanges } from '../events'
import { useSession } from '../session'
import { finishVars, lookData, paletteOf, paletteVars, type Look, type Palette } from './model.ts'

/** What this module reads of GET /theme (WittyScreens' Resolved). */
export type Resolved = {
  id: string
  scheme: string
  tokens: Palette
  modules?: Record<string, Palette>
  shape?: { radius?: number }
  type?: { display?: string[]; body?: string[]; mono?: string[] }
  finish?: { glass?: Record<string, unknown>; gloss?: unknown[] }
  variants?: Record<string, { tokens: Palette; shape?: { radius?: number } }>
}

const FAMILY = /^[\p{L}\p{N} _-]{1,60}$/u
const families = (f: string[] | undefined) => (f ?? []).filter((x) => FAMILY.test(x)).map((x) => (/^(serif|sans-serif|monospace|system-ui|ui-[a-z-]+)$/.test(x) ? x : `"${x}"`)).join(', ')

function put(t: Resolved, dark: boolean): () => void {
  const variant = t.scheme === 'auto' ? t.variants?.[dark ? 'dark' : 'light'] : undefined
  const scheme = t.scheme === 'auto' ? (dark ? 'dark' : 'light') : t.scheme === 'light' ? 'light' : 'dark'
  const vars = paletteVars(paletteOf(variant?.tokens ?? t.tokens), tokenVar)
  const radius = (variant?.shape ?? t.shape)?.radius
  if (typeof radius === 'number' && radius >= 0 && radius <= 100) vars['--radius'] = radius + 'px'
  const body = families(t.type?.body), mono = families(t.type?.mono)
  if (body) vars['--font'] = body + ', var(--font-intl), sans-serif'
  if (mono) vars['--font-mono'] = mono
  Object.assign(vars, finishVars(t.finish))
  vars['color-scheme'] = scheme
  const root = document.documentElement
  for (const [name, value] of Object.entries(vars)) root.style.setProperty(name, value)
  root.dataset.theme = t.id
  return () => { for (const name of Object.keys(vars)) root.style.removeProperty(name); delete root.dataset.theme }
}

// A small machine, or a person who asked for less to shine through: the look's effects are a level lower.
function calm(): boolean {
  const memory = (navigator as { deviceMemory?: number }).deviceMemory
  return (memory !== undefined && memory <= 2) || (navigator.hardwareConcurrency || 8) <= 2 || matchMedia('(prefers-reduced-transparency: reduce)').matches
}

// The look in force brings its type set, finish, focus and screen motion, and how round its corners are.
function wear(look: Look): () => void {
  const root = document.documentElement
  const { data, shape } = lookData(look, calm())
  Object.assign(root.dataset, data)
  if (shape !== undefined) root.style.setProperty('--shape-mult', String(shape))
  return () => { for (const k of Object.keys(data)) delete root.dataset[k]; root.style.removeProperty('--shape-mult') }
}

function useAppliedLook(formFactor: Parameters<typeof getPlacements>[1]['formFactor'], asked: number) {
  const { http, me } = useSession()
  const [look, setLook] = useState<Look | null>(null)
  useEffect(() => {
    if (!me) { setLook(null); return }
    let live = true
    // A look that can't be read leaves the plain finish, which is always readable.
    getPlacements(http, { formFactor }).then((r) => r.json())
      .then((p: { experience?: string; look?: string }) => { const id = p.experience ?? p.look; return id ? getLook(http, id).then((r) => r.json()) : null })
      .then((v: Look | null) => { if (live) setLook(v) }, () => undefined)
    return () => { live = false }
  }, [http, me, formFactor, asked])
  useEffect(() => (look ? wear(look) : undefined), [look])
}

export function useAppliedTheme(): Resolved | null {
  const { http, me } = useSession()
  const device = useDevice()
  const [theme, setTheme] = useState<Resolved | null>(null)
  const [asked, setAsked] = useState(0)
  useEffect(() => installDensity(), [])
  useChanges(['me', 'server'], () => setAsked((n) => n + 1))
  useAppliedLook(device.formFactor, asked)
  useEffect(() => {
    if (!me) { setTheme(null); return }
    let live = true
    // A theme that can't be read leaves the page as it was: the built-in colours are always readable.
    getTheme(http, { formFactor: device.formFactor }).then((r) => r.json()).then((v: Resolved) => { if (live) setTheme(v) }, () => undefined)
    return () => { live = false }
  }, [http, me, device.formFactor, asked])
  useEffect(() => {
    if (!theme) return
    const dark = matchMedia('(prefers-color-scheme: dark)')
    let undo = put(theme, dark.matches)
    const swap = () => { undo(); undo = put(theme, dark.matches) }
    dark.addEventListener('change', swap)
    return () => { dark.removeEventListener('change', swap); undo() }
  }, [theme])
  return theme
}
