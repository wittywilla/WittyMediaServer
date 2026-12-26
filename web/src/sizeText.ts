// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

import { num, t } from './i18n'
import { region } from './i18n/formats'

/** A file's size in the unit that fits it: a 700 KB book reads "700 KB", not "0.00 GB". Decimal units, as drives sell them. */
export function fileSizeText(bytes: number): string {
  // Or in 1024s, as the person chose.
  if (region().size === 'binary') {
    if (bytes >= 1024 ** 3) return t('{size} GiB', { size: num(bytes / 1024 ** 3, { minimumFractionDigits: 2, maximumFractionDigits: 2 }) })
    if (bytes >= 1024 ** 2) return t('{size} MiB', { size: num(bytes / 1024 ** 2, { maximumFractionDigits: bytes < 10 * 1024 ** 2 ? 1 : 0 }) })
    return t('{size} KiB', { size: num(Math.max(1, Math.round(bytes / 1024))) })
  }
  if (bytes >= 1e9) return t('{size} GB', { size: num(bytes / 1e9, { minimumFractionDigits: 2, maximumFractionDigits: 2 }) })
  if (bytes >= 1e6) return t('{size} MB', { size: num(bytes / 1e6, { maximumFractionDigits: bytes < 1e7 ? 1 : 0 }) })
  return t('{size} KB', { size: num(Math.max(1, Math.round(bytes / 1e3))) })
}

/** How much room a drive has: whole gigabytes, since nobody chooses a drive by its hundredths. */
export function driveSizeText(bytes: number): string {
  const binary = region().size === 'binary'
  const whole = bytes / (binary ? 1024 ** 3 : 1e9)
  if (whole < 1) return fileSizeText(bytes)
  return binary ? t('{size} GiB', { size: num(Math.round(whole)) }) : t('{size} GB', { size: num(Math.round(whole)) })
}
