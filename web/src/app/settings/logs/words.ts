// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { date, list, t, tn } from '../../../i18n'
import { spanOf } from './model'

/** How much is written, as a choice. */
export const amountName = (level: string): string => {
  switch (level) {
    case 'off': return t('Off')
    case 'error': return t('Errors only')
    case 'warn': return t('Warnings and errors')
    case 'info': return t('Normal')
    case 'debug': return t('Everything')
    default: return level
  }
}
export const AMOUNTS = ['off', 'error', 'warn', 'info', 'debug']

/** How serious one line is. */
export const levelName = (level: string): string => {
  switch (level) {
    case 'debug': return t('Detail')
    case 'info': return t('Info')
    case 'warn': return t('Warning')
    case 'error': return t('Error')
    case 'crash': return t('Crash')
    default: return level
  }
}

export const moment = (when: string): string => (when ? date(when, { dateStyle: 'medium', timeStyle: 'short' }) : '')

export function spanText(seconds: number): string {
  const { days, hours, minutes } = spanOf(seconds)
  const parts = [
    days > 0 && tn('{count} day', '{count} days', days),
    hours > 0 && tn('{count} hour', '{count} hours', hours),
    (minutes > 0 || seconds < 3600) && tn('{count} minute', '{count} minutes', minutes),
  ].filter((x): x is string => !!x)
  return list(parts)
}
