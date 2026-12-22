// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { Failed } from './api/http'
import { t, tn } from '../i18n'

/**
 * Why something failed, in the app's language. The server says it in English, so the codes people can meet have words
 * here; anything else is shown as the server said it.
 */
export function why(e: unknown): string {
  if (!(e instanceof Failed)) return t('Something went wrong')
  switch (e.code) {
    case 'unreachable': return t('Can’t reach your server.')
    case 'wrong_password': return t('That name or password isn’t right. Try again.')
    case 'too_many_tries': return tn('Too many tries. Wait {count} second and try again.', 'Too many tries. Wait {count} seconds and try again.', e.wait ?? 60)
    case 'signed_out': return t('You’ve been signed out. Sign in again.')
    default: return e.message || t('Something went wrong')
  }
}
