// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { Failed } from './api/http'
import { num, t, tn } from '../i18n'

/**
 * Why something failed, in the app's language. The server says it in English, so the codes people can meet have words
 * here; anything else is shown as the server said it.
 */
export function why(e: unknown): string {
  if (!(e instanceof Failed)) return t('Something went wrong')
  switch (e.code) {
    case 'unreachable': return t('Can’t reach your server.')
    case 'wrong_password': return t('That name or password isn’t right. Try again.')
    case 'too_many_tries': return t('Too many tries. Wait {n} seconds and try again.', { n: e.wait ?? 60 })
    case 'signed_out': return t('You’ve been signed out. Sign in again.')
    default: return e.message || t('Something went wrong')
  }
}

/** How large a file is, in words. */
export function fileSize(n: number): string {
  const short = (v: number, unit: string) => `${num(v, v < 10 ? { minimumFractionDigits: 1, maximumFractionDigits: 1 } : { maximumFractionDigits: unit === 'GB' ? 1 : 0 })} ${unit}`
  if (n >= 2 ** 30) return short(n / 2 ** 30, 'GB')
  if (n >= 2 ** 20) return short(n / 2 ** 20, 'MB')
  if (n >= 1024) return `${num(Math.round(n / 1024))} KB`
  return tn('{count} byte', '{count} bytes', n)
}
