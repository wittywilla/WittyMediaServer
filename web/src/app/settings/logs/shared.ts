// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Small things the log pages share.
import { useEffect, useState, type KeyboardEvent } from 'react'
import { date, t, tk, tn } from '../../../i18n'
import { BASE } from '../../api/http'

// Shown with tx().
export const LEVELS: { value: string; label: string }[] = [
  { value: 'off', label: tk('Off') },
  { value: 'error', label: tk('Errors only') },
  { value: 'warn', label: tk('Warnings and errors') },
  { value: 'info', label: tk('Normal') },
  { value: 'debug', label: tk('Everything') },
]

// The words for a level. Colour is only ever added to these. A copied line keeps the English.
export const LEVEL_WORDS: Record<string, string> = { debug: tk('Debug'), info: tk('Info'), warn: tk('Warning'), error: tk('Error'), crash: tk('Crash') }

export const when = (at: string) => date(at, { dateStyle: 'medium', timeStyle: 'short' })

export function age(at: string): string {
  const min = Math.round((Date.now() - new Date(at).getTime()) / 60000)
  if (min < 2) return t('just now')
  if (min < 90) return tn('{count} minute ago', '{count} minutes ago', min)
  const h = Math.round(min / 60)
  if (h < 36) return tn('{count} hour ago', '{count} hours ago', h)
  return tn('{count} day ago', '{count} days ago', Math.round(h / 24))
}

/** Where a download is. It is a plain link, so the sign-in cookie goes with it and nothing is held in the page. */
export const href = (path: string) => BASE + path

export function useVisible() {
  const [visible, setVisible] = useState(!document.hidden)
  useEffect(() => {
    const on = () => setVisible(!document.hidden)
    document.addEventListener('visibilitychange', on)
    return () => document.removeEventListener('visibilitychange', on)
  }, [])
  return visible
}

// A long text in a box: the arrows scroll it until they reach an end, and then move on, so a TV remote can read all
// of it and still get out.
export function scrollKeys(e: KeyboardEvent<HTMLElement>) {
  const el = e.currentTarget
  const step = Math.max(60, el.clientHeight * 0.6)
  if (e.key === 'ArrowDown' && el.scrollTop + el.clientHeight < el.scrollHeight - 1) { el.scrollTop += step; e.preventDefault() }
  else if (e.key === 'ArrowUp' && el.scrollTop > 0) { el.scrollTop -= step; e.preventDefault() }
}

// The clipboard API exists only on secure pages, and a server at home usually isn't one.
export async function copyText(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard) { await navigator.clipboard.writeText(text); return true }
  } catch { /* try the old way */ }
  const was = document.activeElement as HTMLElement | null
  const area = document.createElement('textarea')
  area.value = text
  area.setAttribute('readonly', '')
  area.style.position = 'fixed'
  area.style.opacity = '0'
  document.body.appendChild(area)
  area.select()
  let ok = false
  try { ok = document.execCommand('copy') } catch { /* not allowed */ }
  area.remove()
  was?.focus({ preventScroll: true })
  return ok
}
